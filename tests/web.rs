//! Exercise the real CLI, HTTP listener and shared profile without an external client or browser.
mod support;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpStream,
    path::Path,
    process::{Child, Command, Stdio},
    time::Duration,
};
use tempfile::TempDir;

const BIN: &str = env!("CARGO_BIN_EXE_lumathesis");
struct Board {
    process: Child,
    profile: TempDir,
    address: String,
    token: String,
}
impl Drop for Board {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

struct Reply {
    status: u16,
    headers: String,
    body: String,
}
impl Reply {
    fn json(&self) -> Value {
        assert_eq!(self.status, 200, "{}", self.body);
        serde_json::from_str(&self.body).unwrap()
    }
}
impl Board {
    fn new() -> Self {
        let profile = tempfile::tempdir().unwrap();
        let mut process = Command::new(BIN)
            .args(["web", "--profile-root"])
            .arg(profile.path())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(process.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let (host, token) = line
            .trim()
            .strip_prefix("http://")
            .expect("local Web server must bind loopback")
            .split_once("/#")
            .unwrap();
        assert!(host.starts_with("127.0.0.1:"));
        assert_eq!(token.len(), 32);
        Self {
            process,
            profile,
            address: host.into(),
            token: token.into(),
        }
    }
    fn cli(&self, flag: &str) -> Value {
        let out = Command::new(BIN)
            .args(["web", "--profile-root"])
            .arg(self.profile.path())
            .arg(flag)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(!text.contains(&self.token));
        serde_json::from_str(&text).unwrap()
    }
    fn http(&self, method: &str, route: &str, extra: &str, body: &str, auth: bool) -> Reply {
        let mut socket = TcpStream::connect(&self.address).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let bearer = if auth {
            format!("Authorization: Bearer {}\r\n", self.token)
        } else {
            String::new()
        };
        write!(socket,"{method} {route} HTTP/1.1\r\nHost: {}\r\n{bearer}{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",self.address,body.len()).unwrap();
        let (head, body) = support::response(socket).unwrap();
        let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
        Reply {
            status,
            headers: head.to_ascii_lowercase(),
            body,
        }
    }
    fn get(&self, route: &str) -> Reply {
        self.http("GET", &format!("/api/v1{route}"), "", "", true)
    }
    fn post(&self, route: &str, v: Value) -> Reply {
        self.http(
            "POST",
            &format!("/api/v1{route}"),
            &format!(
                "Content-Type: application/json\r\nOrigin: http://{}\r\n",
                self.address
            ),
            &v.to_string(),
            true,
        )
    }
    fn create(&self) -> Value {
        self.post("/tasks",json!({"command_id":"open-1","expected_version":0,"task_id":"demo","payload":{"mode":"open","title":"试验笔记"}})).json()
    }
}

#[test]
fn session_and_lifecycle() {
    let mut b = Board::new();
    let page = b.http("GET", "/", "", "", false);
    assert_eq!(page.status, 200);
    assert!(
        page.headers
            .contains("content-security-policy: default-src 'none'")
    );
    assert!(page.headers.contains("cache-control: no-store"));
    assert!(page.body.contains("自动研究"));
    assert!(!page.body.contains(&b.token));
    assert!(!page.body.contains("__NONCE__"));
    assert_eq!(b.http("GET", "/api/v1/tasks", "", "", false).status, 403);
    assert_eq!(
        b.http(
            "POST",
            "/api/v1/tasks",
            "Content-Type: application/json\r\n",
            "{}",
            true
        )
        .status,
        403
    );
    assert_eq!(
        b.http(
            "POST",
            "/api/v1/tasks",
            "Origin: https://example.invalid\r\nContent-Type: application/json\r\n",
            "{}",
            true
        )
        .status,
        403
    );
    assert_eq!(b.http("POST", "/_control/stop", "", "", true).status, 403);
    assert_eq!(b.post("/tasks", json!({"principal_id":"user"})).status, 400);
    assert_eq!(
        b.post("/tasks", json!({"oversize":"x".repeat(257*1024)}))
            .status,
        413
    );
    assert_eq!(b.get("/tasks").json()["tasks"], json!([]));
    assert_eq!(
        b.get("/capabilities").json()["features"]["sse_resume"],
        true
    );
    let status = b.cli("--status");
    assert_eq!(status["host"], b.address);
    assert_eq!(status["running"], true);
    assert_eq!(b.cli("--stop")["running"], false);
    assert!(b.process.wait().unwrap().success());
    assert_eq!(b.cli("--status")["running"], false);
}

#[test]
fn writes_decisions_replay_feedback_and_event_cursor() {
    let b = Board::new();
    let created = b.create();
    assert_eq!(created["task_version"], 1);
    assert_eq!(b.create()["task_version"], 1);
    assert_eq!(b.get("/tasks").json()["tasks"].as_array().unwrap().len(), 1);
    let cfg = json!({"command_id":"config-1","expected_version":1,"payload":{"research_mode":"materials_only","output_language":"zh","formats":["pdf","docx"]}});
    let configured = b.post("/tasks/demo/configuration", cfg.clone()).json();
    assert_eq!(configured["task_version"], 2);
    assert_eq!(
        b.get("/tasks/demo/configuration").json()["configuration"]["output_language"],
        "zh"
    );
    assert_eq!(
        b.post("/tasks/demo/configuration", cfg).json()["task_version"],
        2
    );
    assert_eq!(
        b.post(
            "/tasks/demo/configuration",
            json!({"command_id":"config-2","expected_version":1,"payload":{"scene":"report"}})
        )
        .status,
        409
    );
    let choice = json!({"command_id":"ask-1","expected_version":2,"payload":{"decision_id":"intent-1","task_version":2,
        "decision_type":"motivation","prompt":"研究动机？","allowed_decisions":[{"option_id":"a","label":"检验假设"}],
        "scope_refs":["scope-1"],"requested_by_command_id":"ask-1","expires_at":null}});
    assert_eq!(
        b.post("/tasks/demo/decisions", choice).json()["task_version"],
        3
    );
    let answer = json!({"expected_version":3,"command_id":"confirm-1","payload":{"decision_id":"intent-1","option_id":"a","reason":"已核对研究范围","confirmed_at":"2026-12-17T01:00:00Z"}});
    assert_eq!(
        b.post("/tasks/demo/decisions/other/resolution", answer.clone())
            .status,
        400
    );
    let resolved = b
        .post("/tasks/demo/decisions/intent-1/resolution", answer)
        .json();
    assert_eq!(
        resolved["projection"]["decisions"][0]["resolution"]["origin"],
        "web_user"
    );
    let revised=b.post("/tasks/demo/feedback",json!({"command_id":"feedback-1","expected_version":4,"scope":"manuscript","feedback":"补充研究限制。","filename":"notes.md"})).json();
    assert_eq!(
        revised["projection"]["feedback"][0]["feedback"],
        "补充研究限制。"
    );
    let events = b.get("/tasks/demo/events?after_sequence=3").json()["events"].clone();
    assert_eq!(events.as_array().unwrap().len(), 2);
    let stream = b.http(
        "GET",
        "/api/v1/tasks/demo/events",
        &format!(
            "Accept: text/event-stream\r\nLast-Event-ID: {}\r\n",
            events[0]["event_id"].as_str().unwrap()
        ),
        "",
        true,
    );
    assert!(stream.headers.contains("content-type: text/event-stream"));
    assert_eq!(stream.body.matches("event: task-event").count(), 1);
    assert!(stream.body.contains("revision.requested"));
    assert!(stream.body.ends_with("event: snapshot-end\ndata: {}\n\n"));
    assert_eq!(
        b.http(
            "GET",
            "/api/v1/tasks/demo/events",
            "Last-Event-ID: fake\r\n",
            "",
            true
        )
        .status,
        400
    );
    let host = Command::new(BIN)
        .args(["host", "--profile-root"])
        .arg(b.profile.path())
        .args([
            "lumathesis_get_task",
            "--arguments",
            r#"{"task_id":"demo"}"#,
        ])
        .output()
        .unwrap();
    assert!(
        host.status.success(),
        "{}",
        String::from_utf8_lossy(&host.stderr)
    );
    let snapshot: Value = serde_json::from_slice(&host.stdout).unwrap();
    assert_eq!(snapshot["task_version"], 5);
    assert_eq!(snapshot["decisions"][0]["status"], "resolved");
    let list = b.get("/tasks/demo/skill-files").json();
    assert_eq!(list["files"].as_array().unwrap().len(), 7);
    for f in list["files"].as_array().unwrap() {
        let v = b
            .http("GET", f["content_url"].as_str().unwrap(), "", "", true)
            .json();
        assert_eq!(v["task_id"], "demo");
        assert_eq!(v["task_version"], 5);
    }
    assert_eq!(
        b.get("/tasks/demo/skill-files/03_motivation_choice.json")
            .json()["decisions"][0]["resolution"]["option_id"],
        "a"
    );
    assert_eq!(b.get("/tasks/demo/skill-files/private.json").status, 404);
}

#[test]
fn runner_snapshot_and_user_configuration() {
    let b = Board::new();
    b.create();
    let boot = b
        .post(
            "/tasks/demo/runner/bootstrap",
            json!({"command_id":"boot","expected_revision":1}),
        )
        .json();
    assert_eq!(boot["status"], "COMMITTED");
    let current = || b.get("/tasks/demo/runner").json()["snapshot"].clone();
    assert_eq!(current()["stage"], "awaiting_configuration");
    let result=b.post("/tasks/demo/configuration",json!({"command_id":"configure","expected_version":2,
       "payload":{"research_mode":"materials_only","formats":["tex"],"scene":"journal","output_language":"zh"}})).json();
    assert_eq!(result["task_version"], 3);
    assert_eq!(current()["stage"], "awaiting_research");
    assert_eq!(
        b.get("/tasks/demo/configuration").json()["configuration_user_confirmed"],
        true
    );
}

#[test]
fn candidate_files_are_scoped_and_published_bytes_are_immutable() {
    let b = Board::new();
    let result = b.create();
    let root = Path::new(result["projection"]["workspace_root"].as_str().unwrap());
    let figures = root.join("paper/figures");
    fs::create_dir_all(&figures).unwrap();
    fs::write(figures.join("a b.svg"), "<svg/>").unwrap();
    fs::write(figures.join("notes.txt"), "private").unwrap();
    fs::write(root.join("paper/secret.svg"), "<svg>hidden</svg>").unwrap();
    fs::hard_link(root.join("paper/secret.svg"), figures.join("invalid.svg")).unwrap();
    let found = b.get("/tasks/demo/figure-files").json();
    assert_eq!(found["files"].as_array().unwrap().len(), 1);
    assert_eq!(found["files"][0]["filename"], "a b.svg");
    let url = found["files"][0]["content_url"].as_str().unwrap();
    assert_eq!(b.http("GET", url, "", "", true).body, "<svg/>");
    for path in [
        "paper%2Ffigures%2Fnotes.txt",
        "paper%2Ffigures%2F..%2Fsecret.svg",
        "paper%2Ffigures%2Finvalid.svg",
    ] {
        assert_ne!(
            b.get(&format!("/tasks/demo/figure-files/{path}")).status,
            200
        );
    }
    let text = "\\section{Results}\n内容\n";
    fs::write(root.join("paper/example.tex"), text).unwrap();
    let saved=b.post("/tasks/demo/artifacts",json!({"command_id":"tex-1","expected_version":1,"payload":{
        "artifact_id":"tex","artifact_type":"tex","stage":"draft","source":{"relative_path":"paper/example.tex"}
    }})).json();
    assert_eq!(saved["task_version"], 2);
    fs::write(root.join("paper/example.tex"), "other").unwrap();
    let download = b.get("/tasks/demo/artifacts/tex/download");
    assert!(
        download
            .headers
            .contains("content-disposition: attachment;")
    );
    assert_eq!(download.body, text);
}

#[test]
fn legacy_routes_enforce_versions_and_bind_consent() {
    let b = Board::new();
    let created = b
        .post(
            "/tasks",
            json!({"task_id":"retro","title":"Local job","command_id":"create"}),
        )
        .json();
    assert_eq!(created["task_version"], 1);
    let env = json!({"task_id":"retro","command_type":"task.rename","command_id":"rename","expected_revision":1,"payload":{"title":"Test"}});
    let renamed = b.post("/tasks/retro/commands", env.clone()).json();
    assert_eq!(renamed["status"], "COMMITTED");
    assert_eq!(renamed["result"]["task"]["title"], "Test");
    assert_eq!(
        b.post("/tasks/retro/commands", json!({"envelope":env}))
            .json()["result"]["replayed"],
        true
    );
    assert_eq!(
        b.get("/tasks/retro/agent").json()["agent"]["status"],
        "idle"
    );
    assert_eq!(
        b.post("/tasks/retro/agent/start", json!({"program":"ignored"}))
            .status,
        400
    );
    b.post(
        "/tasks/retro/runner/bootstrap",
        json!({"command_id":"boot","expected_revision":2}),
    )
    .json();
    let grant = b
        .post(
            "/tasks/retro/delegation",
            json!({"command_id":"grant","expected_version":3,"payload":{
        "minutes":20,"explicit_user_grant":true,"decision_classes":["contribution_selection"]}}),
        )
        .json();
    assert!(grant["projection"]["local_grant"]["grant_id"].is_string());
    let revoked = b
        .post(
            "/tasks/retro/delegation/revoke",
            json!({"command_id":"revoke","expected_version":4,"payload":{}}),
        )
        .json();
    assert!(revoked["projection"]["local_grant"].is_null());
    assert_eq!(
        b.get("/tasks/retro/local-package?expected_revision=5&expected_build_id=wrong")
            .status,
        409
    );
    assert_eq!(
        b.get("/tasks/retro/local-package?expected_revision=5&expected_revision=5")
            .status,
        400
    );
    let cfg=b.post("/tasks/retro/configuration",json!({"command_id":"cfg","expected_version":5,"payload":{"privacy":{"allow_external_processing":true}}})).json();
    assert_eq!(cfg["projection"]["external_processing_consent"], true);
    let patch = b
        .post(
            "/tasks/retro/configuration",
            json!({"command_id":"patch","expected_version":6,"payload":{"scene":"journal"}}),
        )
        .json();
    assert_eq!(patch["projection"]["external_processing_consent"], false);
}

#[test]
fn decodes_utf8_split_across_http_chunks() {
    let http=b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1\r\n\xe5\r\n2\r\n\x9b\xbe\r\n0\r\n\r\n";
    assert_eq!(support::response(&http[..]).unwrap().1, "图");
}
