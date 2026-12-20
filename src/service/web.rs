//! Loopback HTTP facade. No browser credential appears in MCP output or request URLs.
use super::{Service, files};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fmt::Write as _,
    fs,
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    path::Path,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};
use tiny_http::{Header, Method, Request, Response, ResponseBox, Server};
use uuid::Uuid;

const MAX_BODY: usize = 256 * 1024;
const CONTROL: &str = ".lumathesis-web.json";

#[derive(Serialize, Deserialize)]
struct Instance {
    port: u16,
    pid: u32,
    key: String,
}

fn secret() -> String {
    Uuid::new_v4().simple().to_string()
}

fn open_browser(url: &str) -> Result<()> {
    #[cfg(target_os = "windows")]
    let mut cmd = Command::new("explorer.exe");
    #[cfg(target_os = "macos")]
    let mut cmd = Command::new("open");
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mut cmd = Command::new("xdg-open");
    let mut child = cmd
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

// A separate process-control credential only permits status, opening a browser and stopping.
// Even a modified profile cannot supply an arbitrary URL or HTTP header here.
fn contact(s: &Service, action: &str) -> Result<Value> {
    let file = s.profile.join(CONTROL);
    let off = json!({"running":false});
    if !file.try_exists()? {
        return Ok(off);
    }
    ensure!(!file.is_symlink(), "invalid web control file");
    let state: Instance = serde_json::from_reader(fs::File::open(&file)?.take(1024))?;
    ensure!(
        state.key.len() == 32 && state.key.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid web control key"
    );
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, state.port));
    let timeout = Duration::from_secs(2);
    let mut stream = match TcpStream::connect_timeout(&addr, timeout) {
        Ok(s) => s,
        Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => return Ok(off),
        Err(e) => return Err(e.into()),
    };
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    write!(
        stream,
        "POST /_control/{action} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        state.key
    )?;
    let mut reply = String::new();
    stream.take(4096).read_to_string(&mut reply)?;
    ensure!(
        reply.starts_with("HTTP/1.1 200 ") && reply.ends_with("\r\n\r\nlumathesis-web"),
        "profile Web process unavailable"
    );
    if action == "stop" {
        for _ in 0..100 {
            if !file.try_exists()? {
                return Ok(off);
            }
            thread::sleep(Duration::from_millis(30));
        }
        bail!("Web shutdown still in progress");
    }
    Ok(
        json!({"running":true,"host":addr.to_string(),"url":format!("http://{addr}/"),"pid":state.pid}),
    )
}

pub(super) fn control(s: &Service, stop: bool) -> Result<Value> {
    contact(s, if stop { "stop" } else { "status" })
}

pub(super) fn open_task(s: &Service, id: &str) -> Result<Value> {
    super::identifier(id)?;
    s.call("lumathesis_get_task", json!({"task_id":id}), false)?;
    start(s, false)?;
    let mut result = contact(s, &format!("open/{}", encode(id)))?;
    ensure!(result["running"] == true, "Web stopped during startup");
    result["task_id"] = json!(id);
    result["url"] = json!(format!(
        "{}?task_id={}",
        result["url"].as_str().context("missing URL")?,
        encode(id)
    ));
    Ok(result)
}

pub(super) fn start(s: &Service, open: bool) -> Result<Value> {
    let action = if open { "open" } else { "status" };
    if let Ok(v) = contact(s, action)
        && v["running"] == true
    {
        return Ok(v);
    }
    let mut cmd = Command::new(std::env::current_exe()?);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd
        .args(["web", "--profile-root"])
        .arg(&s.profile)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    for _ in 0..80 {
        thread::sleep(Duration::from_millis(50));
        if let Ok(v) = control(s, false)
            && v["running"] == true
        {
            thread::spawn(move || {
                let _ = child.wait();
            });
            return if open { contact(s, "open") } else { Ok(v) };
        }
        if let Some(status) = child.try_wait()? {
            bail!("Web startup failed ({status}). Run lumathesis web with the same profile.");
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    bail!("Web startup timed out")
}

struct Site<'a> {
    service: &'a Service,
    host: String,
    browser_auth: String,
    control_auth: String,
    url: String,
    stopping: AtomicBool,
}

pub(super) fn serve(s: &Service, port: u16, open: bool) -> Result<()> {
    fs::create_dir_all(&s.profile)?;
    let [current, previous] = super::web_lock_names();
    let lock_path = s.profile.join(current);
    ensure!(!lock_path.is_symlink(), "invalid web lock");
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock_path)?;
    if let Err(e) = fs2::FileExt::try_lock_exclusive(&lock) {
        if open && contact(s, "open")?["running"] == true {
            return Ok(());
        }
        return Err(e).context("Web profile busy; use --open to open the existing workbench");
    }
    // Older Web processes use a different control channel. Retain their
    // lock while serving an existing profile so two UIs cannot own it.
    let _prior_lock = if s.uses_previous_profile() {
        let path = s.profile.join(previous);
        ensure!(!path.is_symlink(), "invalid previous Web lock");
        let previous = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)?;
        fs2::FileExt::try_lock_exclusive(&previous)
            .context("close the previous Web workbench first")?;
        Some(previous)
    } else {
        None
    };
    let server = Server::http((Ipv4Addr::LOCALHOST, port)).map_err(|e| anyhow::anyhow!("{e}"))?;
    let addr = server
        .server_addr()
        .to_ip()
        .context("missing Web address")?;
    let instance = Instance {
        port: addr.port(),
        pid: std::process::id(),
        key: secret(),
    };
    let browser_key = secret();
    let site = Site {
        service: s,
        host: addr.to_string(),
        browser_auth: format!("Bearer {browser_key}"),
        control_auth: format!("Bearer {}", instance.key),
        url: format!("http://{addr}/#{browser_key}"),
        stopping: AtomicBool::new(false),
    };
    let state_path = s.profile.join(CONTROL);
    crate::save_json(&state_path, &instance)?;
    println!("{}", site.url);
    io::stdout().flush()?;
    if open && let Err(e) = open_browser(&site.url) {
        eprintln!("Open the printed URL manually ({e})");
    }
    // Keep large downloads from blocking task refresh and decision submissions.
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while !site.stopping.load(Ordering::Acquire) {
                    match server.recv_timeout(Duration::from_millis(150)) {
                        Ok(Some(mut req)) => {
                            let reply = site.handle(&mut req);
                            let _ = req.respond(reply);
                        }
                        Ok(None) => (),
                        Err(_) => {
                            site.stopping.store(true, Ordering::Release);
                        }
                    }
                }
            });
        }
    });
    fs::remove_file(state_path)?;
    Ok(())
}

fn header<'a>(req: &'a Request, name: &'static str) -> Option<&'a str> {
    let mut matches = req.headers().iter().filter(|h| h.field.equiv(name));
    let first = matches.next()?.value.as_str();
    if matches.next().is_some() {
        Some("")
    } else {
        Some(first)
    }
}

fn h(key: &str, value: &str) -> Header {
    Header::from_bytes(key, value).expect("ASCII response header")
}

fn bytes(mime: &str, body: impl Into<Vec<u8>>) -> ResponseBox {
    Response::from_data(body)
        .with_header(h("Content-Type", mime))
        .boxed()
}

fn data(v: Value) -> ResponseBox {
    bytes("application/json; charset=utf-8", v.to_string())
}

fn error(code: u16, kind: &str, message: &str) -> ResponseBox {
    data(json!({"error":{"code":kind,"message":message}})).with_status_code(code)
}

fn attachment(name: &str, file: fs::File) -> ResponseBox {
    let value = format!(
        "attachment; filename=\"download\"; filename*=UTF-8''{}",
        encode(name)
    );
    Response::from_file(file)
        .with_header(h("Content-Type", "application/octet-stream"))
        .with_header(h("Content-Disposition", &value))
        .boxed()
}

fn encode(name: &str) -> String {
    let mut out = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn decode(name: &str) -> Result<String> {
    let mut out = Vec::new();
    let mut bytes = name.bytes();
    while let Some(b) = bytes.next() {
        out.push(if b == b'%' {
            let a = bytes
                .next()
                .and_then(|v| (v as char).to_digit(16))
                .context("bad escape")?;
            let b = bytes
                .next()
                .and_then(|v| (v as char).to_digit(16))
                .context("bad escape")?;
            (a * 16 + b) as u8
        } else {
            b
        });
    }
    let decoded = String::from_utf8(out)?;
    ensure!(
        !decoded.chars().any(char::is_control),
        "invalid control character"
    );
    Ok(decoded)
}

impl Site<'_> {
    fn handle(&self, req: &mut Request) -> ResponseBox {
        let nonce = secret();
        let mut response = match self.route(req, &nonce) {
            Ok(reply) => reply,
            Err(e) => {
                let msg = e.to_string();
                let key = msg.to_ascii_lowercase();
                let (code, kind) = if key.starts_with("version_conflict")
                    || key.starts_with("stale")
                    || key == "version changed"
                {
                    (409, "version_conflict")
                } else if key.starts_with("idempotency_conflict") {
                    (409, "idempotency_conflict")
                } else if key.starts_with("forbidden") {
                    (403, "forbidden")
                } else if key.contains("conflict") || key.contains("already used") {
                    (409, "conflict")
                } else if key.starts_with("not_found") || key.contains("unknown task") {
                    (404, "not_found")
                } else {
                    (400, "validation_failed")
                };
                error(code, kind, &msg)
            }
        };
        let csp = format!(
            "default-src 'none'; script-src 'nonce-{nonce}'; style-src 'nonce-{nonce}'; img-src blob:; frame-src blob:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"
        );
        for (name, value) in [
            ("Cache-Control", "no-store"),
            ("X-Content-Type-Options", "nosniff"),
            ("Referrer-Policy", "no-referrer"),
            ("Cross-Origin-Resource-Policy", "same-origin"),
            ("Content-Security-Policy", &csp),
        ] {
            response.add_header(h(name, value));
        }
        response
    }

    fn route(&self, req: &mut Request, nonce: &str) -> Result<ResponseBox> {
        let deny = || Ok(error(403, "forbidden", "invalid host, origin or session"));
        let origin = format!("http://{}", self.host);
        if header(req, "Host") != Some(self.host.as_str())
            || header(req, "Origin").is_some_and(|v| v != origin)
        {
            return deny();
        }
        let (path, query) = req.url().split_once('?').unwrap_or((req.url(), ""));
        if req.method() == &Method::Get && path == "/" {
            return Ok(bytes(
                "text/html; charset=utf-8",
                include_str!("board.html").replace("__NONCE__", nonce),
            ));
        }
        let auth = header(req, "Authorization");
        if let Some(action) = path.strip_prefix("/_control/") {
            if req.method() != &Method::Post
                || auth != Some(self.control_auth.as_str())
                || header(req, "Origin").is_some()
            {
                return deny();
            }
            match action {
                "status" => (),
                "stop" => self.stopping.store(true, Ordering::Release),
                "open" => open_browser(&self.url)?,
                _ if action.starts_with("open/") => {
                    let id = decode(&action[5..])?;
                    super::identifier(&id)?;
                    open_browser(
                        &self
                            .url
                            .replace("/#", &format!("/?task_id={}#", encode(&id))),
                    )?;
                }
                _ => return deny(),
            }
            return Ok(bytes("text/plain", "lumathesis-web"));
        }
        if auth != Some(self.browser_auth.as_str()) {
            return deny();
        }
        let Some(name) = path.strip_prefix("/api/v1/") else {
            return Ok(error(404, "not_found", "unknown route"));
        };
        let parts = name.split('/').map(decode).collect::<Result<Vec<_>>>()?;
        let parts = parts.iter().map(String::as_str).collect::<Vec<_>>();
        match req.method() {
            Method::Get => self.get(req, &parts, query),
            Method::Post => {
                if header(req, "Origin") != Some(origin.as_str()) {
                    return deny();
                }
                if !header(req, "Content-Type").is_some_and(|t| {
                    t.split(';')
                        .next()
                        .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"))
                }) {
                    return Ok(error(
                        415,
                        "unsupported_media_type",
                        "expected application/json",
                    ));
                }
                let too_large = || Ok(error(413, "too_large", "request exceeds 256 KiB"));
                if req.body_length().is_some_and(|n| n > MAX_BODY) {
                    return too_large();
                }
                let mut bytes = Vec::new();
                req.as_reader()
                    .take((MAX_BODY + 1) as u64)
                    .read_to_end(&mut bytes)?;
                if bytes.len() > MAX_BODY {
                    return too_large();
                }
                self.post(&parts, serde_json::from_slice(&bytes)?)
            }
            _ => Ok(error(405, "method_not_allowed", "use GET or POST")),
        }
    }

    fn post(&self, parts: &[&str], mut body: Value) -> Result<ResponseBox> {
        let req = body.as_object().context("expected JSON object")?;
        for key in [
            "actor",
            "principal",
            "session",
            "principal_id",
            "session_id",
            "reviewer_id",
            "writer_id",
            "authority",
        ] {
            ensure!(
                !req.contains_key(key),
                "identity and external permissions are runtime-owned"
            );
        }
        ensure!(
            req.get("external_action_authorized")
                .is_none_or(|v| v == false),
            "forbidden: external actions"
        );
        let (task, route) = match parts {
            ["tasks"] => (None, &[][..]),
            ["tasks", id, tail @ ..] if !id.is_empty() && !tail.is_empty() => (Some(*id), tail),
            _ => return Ok(error(404, "not_found", "unknown route")),
        };
        if let Some(id) = task {
            ensure!(
                !req.contains_key("task_id") || body["task_id"] == id,
                "path and task_id differ"
            );
            body["task_id"] = json!(id);
        }
        if let Some(id) = task {
            match route {
                ["agent", action @ ("start" | "cancel" | "reply")] => {
                    return Ok(data(super::agent::api(self.service, id, action, &body)?)
                        .with_status_code(202));
                }
                ["commands"] => {
                    if body.get("envelope").is_none() {
                        body = json!({"task_id":id,"envelope":body});
                    }
                    let result = super::kernel::command(self.service, &body)?;
                    return Ok(data(json!({"status":"COMMITTED","result":result})));
                }
                _ => {}
            }
        }
        if route == ["recovery"] {
            return Ok(data(self.service.call(
                "lumathesis_recover_operation",
                body,
                true,
            )?));
        }
        if let ["runner", action @ ..] = route
            && action != ["revision-request"]
        {
            let op = match action {
                ["bootstrap"] => "bootstrap",
                ["materials"] => "materials",
                ["resume"] => "resume",
                ["figure-candidates"] => "figure_candidates",
                ["final-mappings"] => "final_mappings",
                ["issues", issue, kind] => {
                    ensure!(
                        body.get("issue_id").is_none_or(|v| v == *issue),
                        "path and issue_id differ"
                    );
                    body["issue_id"] = json!(issue);
                    match *kind {
                        "answer" => "answer_issue",
                        "academic-answer" => "academic_answer",
                        "contribution-confirmation" => "confirm_contribution",
                        _ => return Ok(error(404, "not_found", "unknown issue operation")),
                    }
                }
                _ => return Ok(error(404, "not_found", "unknown runner operation")),
            };
            let result = self.service.call(
                &format!("lumathesis_runner_{op}"),
                json!({"request":body}),
                true,
            )?;
            return Ok(data(json!({"status":"COMMITTED","result":result})));
        }
        if route == ["feedback"] && body.get("payload").is_none() {
            // Upstream's file picker submits a flat text object. File paths never come from the client.
            let id = task.context("missing task")?;
            let scope = match body["scope"].as_str().unwrap_or("all") {
                "user_uploaded_feedback" | "manuscript_and_figures" => "all",
                v => v,
            };
            let version = match body.get("expected_version") {
                Some(v) => v.clone(),
                None => self
                    .service
                    .call("lumathesis_get_task", json!({"task_id":id}), true)?["task_version"]
                    .clone(),
            };
            body = json!({"task_id":id,"schema_version":"1.1",
                "command_id":body.get("command_id").cloned().unwrap_or_else(||json!(format!("web-{}",secret()))),
                "expected_version":version, "payload":{"scope":scope,"feedback":body["feedback"]}});
        }
        if route.is_empty() && body.get("payload").is_none() && body.get("title").is_some() {
            let command = body
                .get("command_id")
                .cloned()
                .unwrap_or_else(|| json!(format!("web-{}", Uuid::new_v4())));
            let mut payload = json!({"mode":"open","title":body["title"]});
            if let Some(desc) = body.get("description") {
                payload["description"] = desc.clone();
            }
            body["command_id"] = command;
            body["payload"] = payload;
            body["expected_version"] = json!(0);
        }
        let name = match route {
            [] => "open_task",
            ["materials"] => "authorize_materials",
            ["configuration"] => "save_configuration",
            ["delegation"] => "local_grant",
            ["delegation", "revoke"] => "revoke_grant",
            ["milestones"] => "commit_milestone",
            ["evidence-links"] => "bind_evidence",
            ["artifacts"] => "publish_artifact",
            ["decisions"] => "request_decision",
            ["decisions", id, "resolution"] => {
                ensure!(
                    body["payload"]["decision_id"] == *id,
                    "path and decision_id differ"
                );
                "resolve_decision"
            }
            ["reviews"] => "submit_review",
            ["findings", id, "resolution"] => {
                ensure!(
                    body["payload"]["finding_id"] == *id,
                    "path and finding_id differ"
                );
                "resolve_finding"
            }
            ["feedback"] | ["runner", "revision-request"] => "request_revision",
            ["delivery"] => "prepare_delivery",
            ["check-delivery"] => "check_delivery",
            _ => return Ok(error(404, "not_found", "unknown route")),
        };
        let v = self
            .service
            .call(&format!("lumathesis_{name}"), json!({"request":body}), true)?;
        if name == "check_delivery" || v.get("projection").is_some() {
            return Ok(data(v));
        }
        Ok(data(
            json!({"task_id":v["task_id"],"task_version":v["task_version"],
            "command_id":body["command_id"],"status":"COMMITTED","projection":v}),
        ))
    }

    fn get(&self, req: &Request, parts: &[&str], query: &str) -> Result<ResponseBox> {
        let s = self.service;
        let (id, tail) = match parts {
            ["tasks"] => return Ok(data(s.call("lumathesis_list_tasks", json!({}), true)?)),
            ["session"] => {
                return Ok(data(
                    json!({"status":"PASS","product":{"name":"LumaThesis","build_id":env!("CARGO_PKG_VERSION")},"security":{"loopback":true,"origin_required_for_writes":true,"cache":"no-store"}}),
                ));
            }
            ["capabilities"] => {
                return Ok(data(json!({
                    "contract":"lumathesis.capabilities","protocol_version":"1.0","schema_versions":["1.0","1.1"],
                    "commands":["OpenTask","AuthorizeMaterials","SaveConfiguration","CommitMilestone","BindEvidence","RequestDecision","ResolveDecision","PublishArtifact","SubmitReview","ResolveFinding","RequestRevision","PrepareDelivery"],
                    "resources":["tasks","agent","agent/history","commands","delegation","local-package","figure-references","events","artifacts","decisions","materials","configuration","figure-files","host-handoff","readiness","runner","delivery/manifest","skill-files"],
                    "event_types": ["task.opened","task.resumed","materials.authorized","configuration.saved","milestone.committed","evidence.bound","decision.requested","decision.resolved","artifact.published","review.submitted","finding.resolved","revision.requested","delivery.ready","runner.inventory","runner.resumed","runner.configured","runner.contribution_bound","runner.candidate_registered","runner.mapping_registered","runner.stage_recorded"],
                    "features":{"sse_resume":true,"persistent_decisions":true,"external_actions":false}
                })));
            }
            ["tasks", id, tail @ ..] if !id.is_empty() => (*id, tail),
            _ => return Ok(error(404, "not_found", "unknown route")),
        };
        match tail {
            ["agent"] | ["agent", "status"] => {
                return Ok(data(super::agent::api(s, id, "status", &json!({}))?));
            }
            ["agent", "history"] => {
                return Ok(data(super::agent::api(s, id, "history", &json!({}))?));
            }
            ["artifacts", aid, "download" | "content"] => {
                let (name, file) = s.download(id, aid)?;
                return Ok(attachment(&name, file));
            }
            ["events"] | ["events", "stream"] => {
                return self.events(req, id, query, tail.len() == 2);
            }
            ["runner"] => {
                return Ok(data(s.call(
                    "lumathesis_get_runner_snapshot",
                    json!({"task_id":id}),
                    true,
                )?));
            }
            _ => (),
        }
        let task = s.call("lumathesis_get_task", json!({"task_id":id}), true)?;
        let mut result = json!({"task_id":id,"task_version":task["task_version"]});
        match tail {
            [] => return Ok(data(task)),
            ["configuration"] => {
                result["schema_version"] = json!("1.1");
                result["configuration"] = task["configuration"].clone();
                let source = match task["configuration_origin"].as_str() {
                    Some("web_user") => "web_user",
                    Some("agent") => "agent_proposal",
                    _ => "legacy_unknown",
                };
                result["configuration_source"] = json!(source);
                result["configuration_user_confirmed"] = json!(source == "web_user");
                result["configuration_stale"] = json!(task["configuration_stale"] == true);
            }
            ["materials"] => {
                result["schema_version"] = json!("1.1");
                result["material_grants"] = task["material_grants"].clone();
                if task["inventory"].is_array() {
                    result["material_inventory"] = json!({"snapshot_sha256":task["material_snapshot_sha256"],"entries":task["inventory"]});
                } else {
                    result["material_inventory"] = Value::Null;
                }
            }
            ["delivery", "manifest"] => {
                result["delivery"] = task["delivery"].clone();
                result["artifacts"] = task["artifacts"].clone();
                result["readiness"] = task["readiness"].clone();
            }
            ["skill-files"] => {
                result["stage"] = task["stage"].clone();
                result["files"] =
                    json!(WORKFLOW.iter().map(|name|json!({
                    "name":name,"kind":"json",
                    "content_url":format!("/api/v1/tasks/{}/skill-files/{name}",encode(id))
                })).collect::<Vec<_>>());
            }
            ["skill-files", name] => {
                let Some(index) = WORKFLOW.iter().position(|v| v == name) else {
                    return Ok(error(404, "not_found", "unknown workflow file"));
                };
                result["schema_version"] = json!("1.1");
                // Render in memory from one snapshot. A URL never opens user supplied workflow files.
                let fields: &[&str] = match index {
                    0 => &[
                        "title",
                        "stage",
                        "status",
                        "updated_at",
                        "issues",
                        "milestones",
                    ],
                    1 => &["configuration", "configuration_origin"],
                    2 => &["material_grants", "inventory", "material_snapshot_sha256"],
                    3 | 4 => &[],
                    5 => &["reviews", "findings", "feedback"],
                    _ => &["delivery", "artifacts", "readiness"],
                };
                for key in fields {
                    result[*key] = task[*key].clone();
                }
                match index {
                    1 => {
                        result["source"] = task["configuration_origin"].clone();
                        result["user_confirmed"] =
                            json!(task["configuration_origin"] == "web_user");
                    }
                    2 => result["grants"] = task["material_grants"].clone(),
                    3 | 4 => {
                        let decisions = super::rows(&task, "decisions")
                            .iter()
                            .filter(|d| match index {
                                3 => matches!(
                                    d["decision_type"].as_str(),
                                    Some("motivation" | "contribution")
                                ),
                                _ => d["decision_type"] == "figure",
                            })
                            .collect::<Vec<_>>();
                        result["status"] = json!(if decisions.is_empty() {
                            "pending"
                        } else if decisions.iter().any(|d| d["status"] == "pending") {
                            "awaiting_user"
                        } else {
                            "resolved"
                        });
                        result["decisions"] = json!(decisions);
                        if index == 4 {
                            result["candidate_files"] = json!(
                                super::rows(&task, "artifacts")
                                    .iter()
                                    .filter(|a| a["artifact_type"] == "figure")
                                    .collect::<Vec<_>>()
                            );
                        }
                    }
                    6 => result["manifest"] = task["delivery"].clone(),
                    _ => (),
                }
            }
            [
                "decisions" | "artifacts" | "readiness" | "findings" | "milestones" | "reviews"
                | "feedback",
            ] => {
                result[tail[0]] = task[tail[0]].clone();
            }
            ["local-package"] => {
                let mut args = std::collections::HashMap::new();
                for pair in query.split('&') {
                    let (key, value) = pair
                        .split_once('=')
                        .context("expected revision and build ID")?;
                    ensure!(
                        matches!(
                            key,
                            "expected_revision" | "expected_build_id" | "package_revision"
                        ) && args.insert(key, value).is_none(),
                        "invalid package request"
                    );
                }
                let rev = args
                    .get("expected_revision")
                    .context("missing expected_revision")?
                    .parse::<u64>()?;
                let build = args
                    .get("expected_build_id")
                    .context("missing expected_build_id")?;
                let delivery = &task["delivery"];
                ensure!(
                    task["revision"] == rev
                        && *build == env!("CARGO_PKG_VERSION")
                        && delivery["local_download_ready"] == true
                        && args.get("package_revision").is_none_or(|r| r
                            .parse::<u64>()
                            .is_ok_and(|v| delivery["task_version"] == v)),
                    "version changed"
                );
                let a = files::artifact(&task, &delivery["package_artifact_id"])?;
                let zip = files::verified(&s.db()?, &task, a)?;
                return Ok(bytes("application/zip", zip)
                    .with_header(h(
                        "Content-Disposition",
                        "attachment; filename=\"LumaThesis.zip\"",
                    ))
                    .with_header(h("X-Content-SHA256", super::field(a, "sha256")?)));
            }
            ["figure-references", rid, "content"] => {
                let root = Path::new(super::field(&task, "workspace_root")?);
                let list = figures(root, id);
                let info = super::rows(&list, "reference_documents")
                    .iter()
                    .find(|v| v["reference_id"] == *rid)
                    .context("not_found: unknown reference")?;
                let f = files::open(root, super::field(info, "relative_path")?)?;
                return Ok(attachment(super::field(info, "filename")?, f));
            }
            ["host-handoff"] => {
                if let Some(v) = param(query, "expected_revision") {
                    ensure!(task["task_version"] == v.parse::<u64>()?, "version changed");
                }
                if let Some(build) = param(query, "expected_build_id") {
                    ensure!(build == env!("CARGO_PKG_VERSION"), "version changed");
                }
                result["mode"] = json!("current_host");
                result["revision"] = task["task_version"].clone();
                result["stage"] = task["stage"].clone();
                result["workspace_root"] = task["workspace_root"].clone();
                result["web_path"] = json!(format!("/?task_id={}", encode(id)));
                return Ok(data(json!({"status":"PASS","handoff":result})));
            }
            ["figure-files", rest @ ..] => {
                let root = Path::new(
                    task["workspace_root"]
                        .as_str()
                        .context("missing workspace")?,
                );
                if rest.is_empty() {
                    return Ok(data(figures(root, id)));
                }
                let rel = rest.join("/");
                figure_mime(&rel).context("unsupported figure")?;
                let file = files::open(root, &rel)?;
                return Ok(attachment(rel.rsplit('/').next().unwrap_or("figure"), file));
            }
            _ => return Ok(error(404, "not_found", "unknown route")),
        }
        Ok(data(result))
    }

    fn events(&self, req: &Request, id: &str, query: &str, stream: bool) -> Result<ResponseBox> {
        let after = param(query, "after_sequence")
            .unwrap_or("0")
            .parse::<u64>()?;
        let cursor = header(req, "Last-Event-ID");
        let mut page = self.service.call(
            "lumathesis_list_task_events",
            json!({"task_id":id,
            "after_sequence":if cursor.is_some(){0}else{after}}),
            true,
        )?;
        let events = page["events"].as_array_mut().context("missing events")?;
        for event in events.iter_mut() {
            if event["event_id"].as_str().is_none() {
                event["event_id"] = json!(format!("{id}-{}", event["sequence"]));
            }
        }
        if let Some(cursor) = cursor {
            let index = events
                .iter()
                .position(|e| e["event_id"] == cursor)
                .context("Last-Event-ID not in this task")?;
            events.drain(..=index);
        }
        if stream || header(req, "Accept").is_some_and(|a| a.contains("text/event-stream")) {
            let mut out = String::new();
            for event in events {
                let event_id = event["event_id"].as_str().context("invalid event id")?;
                ensure!(!event_id.contains(['\r', '\n']), "invalid event id");
                write!(out, "id: {event_id}\nevent: task-event\ndata: {event}\n\n")?;
            }
            out.push_str("event: snapshot-end\ndata: {}\n\n");
            Ok(bytes("text/event-stream; charset=utf-8", out))
        } else {
            Ok(data(page))
        }
    }
}

const WORKFLOW: [&str; 7] = [
    "00_task_state.json",
    "01_configuration.json",
    "02_materials.json",
    "03_motivation_choice.json",
    "04_figure_choice.json",
    "05_review_feedback.json",
    "06_delivery_manifest.json",
];

fn param<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    query
        .split('&')
        .filter_map(|v| v.split_once('='))
        .find_map(|(k, v)| (k == key).then_some(v))
}

const FIGURE_DIRS: [&str; 3] = [
    "paper/figures",
    "paper/figure-candidates",
    "paper/references",
];

fn figure_mime(rel: &str) -> Option<&'static str> {
    let dir = FIGURE_DIRS
        .iter()
        .position(|d| rel.strip_prefix(d).is_some_and(|p| p.starts_with('/')))?;
    if rel
        .split('/')
        .any(|p| p.starts_with('.') || p.is_empty() || p.contains(['\\', ':']))
    {
        return None;
    }
    let ext = rel.rsplit_once('.')?.1.to_ascii_lowercase();
    match ext.as_str() {
        "pdf" => Some("application/pdf"),
        _ if dir == 2 => None,
        "svg" => Some("image/svg+xml"),
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "tif" | "tiff" => Some("image/tiff"),
        _ => None,
    }
}

fn figures(root: &Path, id: &str) -> Value {
    let mut candidates = Vec::new();
    let mut references = Vec::new();
    let mut truncated = false;
    for dir in FIGURE_DIRS {
        let base = root.join(dir);
        if root.join("paper").is_symlink()
            || base.is_symlink()
            || !base.canonicalize().is_ok_and(|p| p.starts_with(root))
        {
            continue;
        }
        for item in walkdir::WalkDir::new(base)
            .follow_root_links(false)
            .max_depth(16)
            .sort_by_file_name()
            .into_iter()
            .flatten()
            .filter(|e| e.file_type().is_file())
        {
            if candidates.len() + references.len() >= 512 {
                truncated = true;
                break;
            }
            let Ok(path) = item.path().strip_prefix(root) else {
                continue;
            };
            let Some(path) = path.to_str() else {
                continue;
            };
            let rel = path.replace(std::path::MAIN_SEPARATOR, "/");
            let Some(mime) = figure_mime(&rel) else {
                continue;
            };
            let Ok(meta) = files::open(root, &rel).and_then(|f| Ok(f.metadata()?)) else {
                continue;
            };
            let row = json!({"relative_path":rel,"filename":item.file_name().to_string_lossy(),
                "media_type":mime,"size_bytes":meta.len(),
                "content_url":format!("/api/v1/tasks/{}/figure-files/{}",encode(id),encode(&rel))});
            if dir == "paper/references" {
                let mut row = row;
                let rid = format!("ref-{}", &super::hash(&rel)[..24]);
                row["reference_id"] = json!(rid);
                row["reference_url"] = json!(format!(
                    "/api/v1/tasks/{}/figure-references/{rid}/content",
                    encode(id)
                ));
                references.push(row);
            } else {
                candidates.push(row);
            }
        }
    }
    json!({"task_id":id,"files":candidates,"reference_documents":references,"truncated":truncated})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn figure_allowlist() {
        assert_eq!(figure_mime("paper/figures/组 1/a.PNG"), Some("image/png"));
        assert_eq!(
            figure_mime("paper/references/a.Pdf"),
            Some("application/pdf")
        );
        for path in [
            "paper2/figures/img.jpg",
            "paper/references/a.jpg",
            "paper/figures/../test.png",
            "paper/figures/x.svg:stream.png",
            "paper/figure-candidates/s.html",
        ] {
            assert!(figure_mime(path).is_none());
        }
    }
    #[test]
    fn file_name_escaping() {
        let name = "中文/10%\r\n#.svg";
        let encoded = encode(name);
        assert!(!encoded.contains(['\r', '\n', '/', '#']));
        assert!(decode(&encoded).is_err());
        assert_eq!(decode(&encode("中文 #.png")).unwrap(), "中文 #.png");
        assert!(decode("%0x").is_err());
    }
}
