//! File-based 1.0 integration jobs are deliberately separate from imported Product Kernel jobs.
mod manuscript;
pub(crate) use manuscript::{read_runtime_pdf, render_runtime, verify_frozen};
mod publication;
mod workflow;

use super::{Service, field, files, hash, identifier, records, rows, runner, stamp, uuid, web};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};

const HOSTS: [&str; 4] = ["codex", "claude-code", "dsh", "standalone-skill"];
const METHODS: &[(&str, &str, &str)] = &[
    (
        "status",
        "",
        "Read one legacy 1.0 integration job and host guidance.",
    ),
    (
        "save_configuration",
        "configuration",
        "Validate and save local configuration before handoff.",
    ),
    (
        "advance",
        "",
        "Resume the same job, verify handoff files and advance to the next gate.",
    ),
    (
        "record_decision",
        "decision",
        "Validate a complete figure decision and request approval in Web.",
    ),
    (
        "record_signal",
        "signal",
        "Persist a host signal. Human confirmations require Web approval.",
    ),
    (
        "publication_cycle",
        "request",
        "Check or render local target, rebuttal, or transfer artifacts.",
    ),
    (
        "manuscript_status",
        "",
        "Inspect editable sections, product hashes, and stale receipts.",
    ),
    (
        "save_manuscript_revision",
        "revision",
        "Save TeX sections against base_source_sha256, backing up existing products.",
    ),
    (
        "restore_manuscript_revision",
        "request",
        "Restore a verified pre-revision backup by revision_id.",
    ),
    (
        "confirm_manuscript_revision",
        "confirmation",
        "Require fresh receipts and explicit Web approval for the exact revision hashes.",
    ),
    (
        "answer_user_input",
        "resolution",
        "Resolve an outstanding issue with its resume token and Web approval.",
    ),
    (
        "open_workspace",
        "",
        "Open this legacy job's local decision workspace.",
    ),
];

pub(super) fn handles(op: &str) -> bool {
    METHODS.iter().any(|(name, _, _)| *name == op)
}
pub(super) fn tools() -> Vec<Value> {
    METHODS.iter().map(|&(op,key,desc)|{
        let mut props=json!({"job_path":{"type":"string","minLength":1,"description":"Path under the configured legacy root to a 1.0 integration job."}});
        let mut required=vec!["job_path"];
        if op=="status" {props["host"]=json!({"type":"string","enum":HOSTS});}
        let read=matches!(op,"status"|"manuscript_status");
        if !read && op!="open_workspace" {
            props["expected_version"]=json!({"type":"integer","minimum":0,"description":"Optional optimistic lock against state.task_version"});
        }
        if !key.is_empty(){
            props[key]=json!({"type":"object"});
            required.push(key);
        }
        json!({"name":format!("lumathesis5_{op}"),"description":desc,
            "inputSchema":{"type":"object","additionalProperties":false,"properties":props,"required":required},
            "annotations":{"readOnlyHint":read,"destructiveHint":matches!(op,"save_manuscript_revision"|"restore_manuscript_revision"),"openWorldHint":false}})
    }).collect()
}

pub(super) fn call(s: &Service, op: &str, args: Value) -> Result<Value> {
    let &(_, key, _) = METHODS
        .iter()
        .find(|m| m.0 == op)
        .context("unknown legacy method")?;
    let p = &args[key];
    if !key.is_empty() {
        ensure!(p.is_object(), "{key} object required");
    }
    let j = Job::load(s, field(&args, "job_path")?)?;
    let _guard = j.lock()?;
    let mut t = j.state()?;
    let before = t.clone();
    let host = args
        .get("host")
        .or(j.job.get("host"))
        .map(|v| v.as_str().context("invalid host"))
        .transpose()?
        .unwrap_or("codex");
    ensure!(HOSTS.contains(&host), "unsupported host");
    if let Some(n) = args.get("expected_version") {
        ensure!(
            n.as_u64() == t["task_version"].as_u64(),
            "version_conflict: reload job status"
        );
    }
    match op {
        "status" => return j.snapshot(&t, host),
        "manuscript_status" => return Ok(j.manuscript(&t)),
        "open_workspace" => {
            let task = j.web_task(s)?;
            let mut status = web::open_task(s, field(&task, "task_id")?)?;
            status["job_path"] = json!(j.path);
            status["address"] = status["url"].clone();
            status["status"] = json!("READY");
            return Ok(status);
        }
        "save_configuration" => j.configuration(&mut t, p)?,
        "advance" => j.advance(&mut t)?,
        "record_decision" | "record_signal" | "answer_user_input" => {
            if let Some(prompt) = j.workflow_input(s, &mut t, op, p)? {
                return Ok(prompt);
            }
        }
        "save_manuscript_revision" | "restore_manuscript_revision" => j.revise(&mut t, op, p)?,
        "confirm_manuscript_revision" => {
            if let Some(prompt) = j.confirm(s, &mut t, p)? {
                return Ok(prompt);
            }
        }
        "publication_cycle" => {
            if let Some(prompt) = j.publish(s, &mut t, p)? {
                return Ok(prompt);
            }
        }
        _ => bail!("unsupported legacy action"),
    }
    if before != t {
        j.commit(&mut t)?;
    }
    match op {
        "save_configuration" => Ok(json!({"status":"OK","state":t,"configuration":j.settings()?})),
        "save_manuscript_revision"
        | "restore_manuscript_revision"
        | "confirm_manuscript_revision" => j.snapshot(&t, host),
        _ => Ok(t),
    }
}

struct Job {
    path: PathBuf,
    state_path: PathBuf,
    root: PathBuf,
    out: PathBuf,
    figures: PathBuf,
    final_dir: PathBuf,
    job: Value,
    digest: String,
}

fn clean(rel: &Path) -> Result<()> {
    ensure!(
        !rel.as_os_str().is_empty()
            && rel.components().all(|part| match part {
                Component::Normal(v) => v.to_str().is_some_and(|s| !s.starts_with('.')
                    && !s.ends_with([' ', '.'])
                    && !s.contains([':', '\\'])
                    && !s.chars().any(char::is_control)),
                _ => false,
            }),
        "unsafe legacy path: {}",
        rel.display()
    );
    Ok(())
}

fn scoped(root: &Path, name: impl AsRef<Path>) -> Result<PathBuf> {
    let path = name.as_ref();
    let rel = if path.is_absolute() {
        let relative = path.strip_prefix(root);
        // Windows canonicalize returns a verbatim root. Older jobs use normal
        // drive or UNC paths, including output folders that don't exist yet.
        #[cfg(windows)]
        let relative = relative.or_else(|error| {
            let Some(suffix) = root.to_str().and_then(|s| s.strip_prefix(r"\\?\")) else {
                return Err(error);
            };
            if let Some(unc) = suffix.strip_prefix(r"UNC\") {
                path.strip_prefix(format!(r"\\{unc}"))
            } else if suffix.as_bytes().get(1) == Some(&b':') {
                path.strip_prefix(suffix)
            } else {
                Err(error)
            }
        });
        relative.context("path outside project")?
    } else {
        path
    };
    clean(rel)?;
    let mut p = root.to_path_buf();
    for c in rel.components() {
        p.push(c);
        ensure!(!p.is_symlink(), "linked path rejected");
        if p.try_exists()? {
            ensure!(p.canonicalize()?.starts_with(root), "outside project");
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                ensure!(
                    p.symlink_metadata()?.file_attributes() & 0x400 == 0,
                    "reparse point"
                );
            }
        }
    }
    Ok(p)
}
fn json_file(root: &Path, path: &Path) -> Result<Value> {
    let bytes = read(root, path, 8 * 1024 * 1024)?;
    Ok(serde_json::from_slice(
        bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes),
    )?)
}
fn file(root: &Path, path: &Path) -> Result<fs::File> {
    let rel = path.strip_prefix(root)?;
    clean(rel)?;
    files::open(
        root,
        &rel.to_str()
            .context("invalid filename")?
            .replace(std::path::MAIN_SEPARATOR, "/"),
    )
}
fn read(root: &Path, path: &Path, max: u64) -> Result<Vec<u8>> {
    let f = file(root, path)?;
    let n = f.metadata()?.len();
    ensure!(n <= max, "legacy file too large");
    let mut buf = Vec::new();
    f.take(max + 1).read_to_end(&mut buf)?;
    ensure!(buf.len() as u64 == n, "file changed while reading");
    Ok(buf)
}
fn event(t: &mut Value, name: &str, detail: Value) -> Result<()> {
    records(t, "events")?
        .push(json!({"type":name,"event_type":name,"payload":detail,"at":stamp()}));
    Ok(())
}
fn effective(t: &Value) -> &str {
    if t["stage"] == "blocked" {
        t["blocked_from"].as_str().unwrap_or("initialized")
    } else {
        t["stage"].as_str().unwrap_or("")
    }
}
fn canonical(t: &Value) -> bool {
    matches!(
        effective(t),
        "canonical_paper_ready"
            | "target_profile_ready"
            | "rebuttal_validated"
            | "rebuttal_materials_ready"
            | "destination_rebuild_ready"
            | "awaiting_external_authorization"
    )
}

impl Job {
    fn load(s: &Service, raw: &str) -> Result<Self> {
        let default = s.profile.join("legacy");
        let scope = s.legacy_root.as_ref().unwrap_or(&default);
        ensure!(
            scope.is_dir() && !scope.is_symlink(),
            "set --legacy-root to a trusted job directory or create profile/legacy"
        );
        let scope = scope.canonicalize()?;
        let supplied = Path::new(raw);
        let path = if supplied.is_absolute() {
            ensure!(!supplied.is_symlink(), "linked job rejected");
            scoped(&scope, supplied.canonicalize()?)?
        } else {
            scoped(&scope, supplied)?
        };
        ensure!(
            path.extension().and_then(|v| v.to_str()) == Some("json"),
            "expected job JSON"
        );
        let mut job = json_file(&scope, &path)?;
        let digest = hash(serde_json::to_vec(&job)?);
        crate::compat::job_metadata(&mut job);
        runner::validate(include_str!("integration-job.schema.json"), &job)?;
        ensure!(
            job["schema_version"] == "1.0" && job.get("core_root").is_none(),
            "use task_id for Product Kernel projections"
        );
        let root = path
            .parent()
            .context("missing job directory")?
            .join(field(&job, "project_root")?)
            .canonicalize()?;
        ensure!(
            root.is_dir() && root.starts_with(&scope) && path.starts_with(&root),
            "job and project_root must be under --legacy-root"
        );
        ensure!(
            !s.profile.starts_with(&root)
                && (!root.starts_with(&s.profile) || root.starts_with(default)),
            "legacy files must be separate from the profile database"
        );
        let out = scoped(&root, field(&job["paper"], "output_dir")?)?;
        let figures = scoped(&root, field(&job["figure"], "job_dir")?)?;
        let final_dir = match job["assembly"]["final_paper_dir"].as_str() {
            Some(p) => scoped(&root, p)?,
            None => out.join("final_paper"),
        };
        let state_path = path.with_file_name("integration_state.json");
        ensure!(state_path != path, "invalid job name");
        Ok(Self {
            path,
            state_path,
            root,
            out,
            figures,
            final_dir,
            job,
            digest,
        })
    }
    fn lock(&self) -> Result<fs::File> {
        let path = scoped(&self.root, self.state_path.with_extension("lock"))?;
        if path.exists() {
            file(&self.root, &path)?;
        }
        let lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        fs2::FileExt::lock_exclusive(&lock)?;
        Ok(lock)
    }
    fn json(&self, path: &Path) -> Result<Value> {
        json_file(&self.root, path)
    }
    fn optional(&self, path: &Path) -> Result<Value> {
        if !path.try_exists()? {
            return Ok(Value::Null);
        }
        self.json(path)
    }
    fn sha(&self, p: &Path) -> Result<Value> {
        if !p.try_exists()? {
            return Ok(Value::Null);
        }
        let mut f = file(&self.root, p)?;
        let mut digest = sha2::Sha256::default();
        std::io::copy(&mut f, &mut digest)?;
        use sha2::Digest;
        Ok(json!(format!("{:x}", digest.finalize())))
    }
    fn directory(&self, dir: &Path) -> Result<()> {
        if dir == self.root {
            return Ok(());
        }
        let path = scoped(&self.root, dir)?;
        let mut d = self.root.clone();
        for c in path.strip_prefix(&self.root)?.components() {
            d.push(c);
            files::directory(&d)?;
        }
        Ok(())
    }
    fn write(&self, dest: &Path, bytes: impl AsRef<[u8]>) -> Result<()> {
        let p = scoped(&self.root, dest)?;
        ensure!(p != self.path, "refusing to replace integration job");
        if p.exists() {
            file(&self.root, &p)?;
        }
        self.directory(p.parent().context("missing directory")?)?;
        crate::save(&p, bytes)
    }
    fn save(&self, p: &Path, v: &Value) -> Result<()> {
        self.write(p, serde_json::to_string_pretty(v)? + "\n")
    }
    fn state(&self) -> Result<Value> {
        let mut t = self.optional(&self.state_path)?;
        if t.is_null() {
            t = json!({"schema_version":"1.3","job_id":self.job["job_id"],"stage":"initialized","next_action":"Prepare the paper handoff.","task_version":0,
            "context":{},"events":[],"issues":[],"signals":[]});
        }
        ensure!(
            t["job_id"] == self.job["job_id"] && t["stage"].is_string(),
            "integration_state.json does not match the job"
        );
        let previous_hash = format!("{}_job_hash", crate::compat::V11);
        for key in ["lumathesis_job_hash", previous_hash.as_str()] {
            ensure!(
                t.get(key).is_none_or(|v| v == &self.digest),
                "job changed since last mutation"
            );
        }
        // Verify both bindings before normalizing. This is an in-memory view;
        // status calls never rewrite existing source or state files.
        if let Some(old) = t.as_object_mut().and_then(|m| m.remove(&previous_hash)) {
            t["lumathesis_job_hash"] = old;
        }
        super::migration::normalize_protocol(&mut t);
        for k in ["signals", "events", "issues"] {
            if t.get(k).is_none() {
                t[k] = json!([]);
            }
            ensure!(t[k].is_array(), "invalid state list");
        }
        for event in t["events"].as_array_mut().unwrap() {
            for key in ["type", "event_type"] {
                for kind in [
                    "lumathesis.configuration.saved",
                    "lumathesis.final_audit_confirmed",
                    "lumathesis5.needs_user_input",
                ] {
                    if crate::compat::marker(&event[key], kind) {
                        event[key] = json!(kind);
                        break;
                    }
                }
            }
        }
        if t["context"].is_null() {
            t["context"] = json!({});
        }
        ensure!(t["context"].is_object(), "invalid context");
        ensure!(
            t["context"]["publication_cycle"].is_null()
                || t["context"]["publication_cycle"].is_object(),
            "invalid publication state"
        );
        if t.get("task_version").is_none() {
            t["task_version"] = json!(0);
        }
        ensure!(
            t["task_version"].as_u64().is_some_and(|n| n < u64::MAX),
            "invalid version"
        );
        if t["stage"] == "complete" {
            t["stage"] = json!("awaiting_paper_integration");
        }
        Ok(t)
    }
    fn commit(&self, t: &mut Value) -> Result<()> {
        t["schema_version"] = json!("1.3");
        t["task_version"] = json!(
            t["task_version"]
                .as_u64()
                .and_then(|n| n.checked_add(1))
                .context("invalid version")?
        );
        t["updated_at"] = json!(stamp());
        t["lumathesis_job_hash"] = json!(self.digest);
        self.save(&self.state_path, t)
    }
    fn web_task(&self, s: &Service) -> Result<Value> {
        let name = format!(
            "legacy-{}",
            &hash(format!("{}:{}", self.path.display(), self.digest))[..24]
        );
        s.call("lumathesis_open_task",json!({"request":{"task_id":name,"command_id":"legacy-initial","expected_version":0,
            "payload":{"mode":"open","title":format!("旧版任务 · {}",field(&self.job,"job_id")?),
            "description":"此任务收集旧版文件操作的确认。核对请求内容与文件后选择，返回宿主原样重试该操作。"}}}),false)
    }
    /// Never accept source=user as proof. Bind one explicit Web choice to the exact job and inputs.
    fn approval(
        &self,
        s: &Service,
        t: &Value,
        op: &str,
        p: &Value,
        assets: &Value,
    ) -> Result<Option<Value>> {
        let task = self.web_task(s)?;
        let task_id = field(&task, "task_id")?;
        let fingerprint = hash(serde_json::to_vec(&(&self.digest, t, op, p, assets))?);
        let id = format!("legacy-{fingerprint}");
        let mut view = p.clone();
        if let Some(obj) = view.as_object_mut() {
            obj.remove("resume_token");
        }
        let message = format!(
            "请核对旧版任务 {} 的 {} 请求。确认仅同意本机执行此项操作。内容为 {}。关联文件信息为 {}。",
            field(&self.job, "job_id")?,
            op,
            view,
            assets
        );
        ensure!(message.len() <= 65_536, "approval payload too large");
        let options = json!([{"option_id":"approve","label":"已核对，同意本次操作"},{"option_id":"reject","label":"不同意"}]);
        if let Some(d) = rows(&task, "decisions")
            .iter()
            .find(|d| d["decision_id"] == id)
        {
            ensure!(
                d["prompt"] == message
                    && d["allowed_decisions"] == options
                    && d["requested_by_command_id"] == id,
                "approval request mismatch"
            );
            if d["status"] == "resolved" {
                ensure!(
                    d["resolution"]["origin"] == "web_user"
                        && d["resolution"]["option_id"] == "approve",
                    "user declined this operation"
                );
                return Ok(None);
            }
        } else {
            let version = &task["task_version"];
            s.call("lumathesis_request_decision",json!({"request":{"task_id":task_id,"command_id":id,"expected_version":version,
                "payload":{"decision_id":id,"decision_type":"author_fact","task_version":version,"prompt":message,"allowed_decisions":options,
                "scope_refs":[task_id],"requested_by_command_id":id,"expires_at":null}}}),false)?;
        }
        Ok(Some(
            json!({"status":"needs_user_input","task_id":task_id,"decision_id":id,"job_id":self.job["job_id"],"next_action":"Open the same profile in Web, inspect the decision, then replay this exact request."}),
        ))
    }
}
