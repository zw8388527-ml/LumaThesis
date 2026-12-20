//! Profile-scoped service. Snapshot, artifact bytes and idempotency records share one transaction.
mod agent;
pub(crate) mod files;
mod host;
mod kernel;
mod legacy_api;
pub(crate) use legacy_api::{read_runtime_pdf, render_runtime, verify_frozen};
mod migration;
pub(crate) use migration::profile_database;
mod production;
mod protocol;
mod runner;
mod web;
use anyhow::{Context, Result, bail, ensure};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use uuid::Uuid;

#[derive(clap::Args)]
pub struct Profile {
    /// Independent local storage shared by Web and MCP.
    #[arg(long, aliases = ["user-data-root","output-dir"])]
    profile_root: PathBuf,
    /// Only for a separately launched independent reviewer.
    #[arg(long, alias = "trusted-reviewer-id")]
    reviewer_id: Option<String>,
    /// Directory allowed to contain legacy 1.0 jobs.
    #[arg(long)]
    legacy_root: Option<PathBuf>,
}

#[derive(clap::Subcommand)]
pub enum Commands {
    #[command(flatten)]
    Migration(migration::Commands),
    /// Serve newline-delimited MCP JSON-RPC on stdin and stdout.
    Mcp(Profile),
    /// Configure and run durable research jobs, including separate reviews.
    Agent(Box<agent::Agent>),
    /// Discover tools, read methods, wait, inspect a task or invoke a single tool.
    Host(Box<host::Host>),
    /// Start the multi-task Web workbench and REST API on loopback.
    Web {
        #[command(flatten)]
        profile: Profile,
        #[arg(long, default_value_t = 0)]
        port: u16,
        #[arg(long,conflicts_with_all=["status","stop"])]
        open: bool,
        #[arg(long, conflicts_with = "stop")]
        status: bool,
        #[arg(long)]
        stop: bool,
    },
}
impl Commands {
    pub fn run(self) -> Result<bool> {
        match self {
            Self::Migration(a) => a.run()?,
            Self::Agent(a) => a.run()?,
            Self::Mcp(p) => protocol::stdio(&Service::new(p)?)?,
            Self::Host(h) => h.run()?,
            Self::Web {
                profile,
                port,
                open,
                status,
                stop,
            } => {
                let s = Service::new(profile)?;
                if status || stop {
                    println!("{}", web::control(&s, stop)?);
                } else {
                    web::serve(&s, port, open)?;
                }
            }
        }
        Ok(true)
    }
}

pub(crate) fn web_lock_names() -> [String; 2] {
    [
        ".lumathesis-web.lock".to_owned(),
        format!(".{}-web.lock", crate::compat::V11),
    ]
}

struct Service {
    profile: PathBuf,
    database: PathBuf,
    reviewer: Option<String>,
    legacy_root: Option<PathBuf>,
}

fn field<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .with_context(|| format!("missing or empty {key}"))
}
fn identifier(id: &str) -> Result<&str> {
    ensure!(
        id.len() <= 128
            && id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b)),
        "invalid identifier"
    );
    Ok(id)
}
fn rows<'a>(t: &'a Value, k: &str) -> &'a [Value] {
    t[k].as_array().map(Vec::as_slice).unwrap_or_default()
}
fn records<'a>(t: &'a mut Value, k: &str) -> Result<&'a mut Vec<Value>> {
    t[k].as_array_mut()
        .with_context(|| format!("invalid collection {k}"))
}
fn hash(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn stamp() -> String {
    Utc::now().to_rfc3339()
}
fn uuid() -> String {
    Uuid::new_v4().to_string()
}

fn task(db: &Connection, id: &str) -> Result<Value> {
    let data: String = db
        .query_row("SELECT data FROM tasks WHERE id=?1", [id], |r| r.get(0))
        .optional()?
        .context("not_found: unknown task")?;
    let mut t = serde_json::from_str(&data)?;
    migration::normalize_task(&mut t);
    Ok(t)
}
fn merge(object: &mut Value, patch: &Value) {
    if let (Some(dst), Some(src)) = (object.as_object_mut(), patch.as_object()) {
        for (k, v) in src {
            merge(dst.entry(k.clone()).or_insert(Value::Null), v);
        }
    } else {
        *object = patch.clone();
    }
}
fn reject_identity(args: &Value) -> Result<()> {
    for k in [
        "actor",
        "principal",
        "principal_id",
        "session",
        "session_id",
        "authority",
        "writer_id",
        "user_data_root",
        "profile_root",
    ] {
        ensure!(args.get(k).is_none(), "forbidden: {k} is fixed by the host");
    }
    ensure!(
        args.get("external_action_authorized")
            .is_none_or(|v| v == false),
        "forbidden: external actions"
    );
    Ok(())
}
impl Service {
    fn new(p: Profile) -> Result<Self> {
        if let Some(ref id) = p.reviewer_id {
            identifier(id)?;
        }
        fs::create_dir_all(&p.profile_root)?;
        let profile = p.profile_root.canonicalize()?;
        let database = profile_database(&profile)?;
        let s = Self {
            profile,
            database,
            reviewer: p.reviewer_id,
            legacy_root: p.legacy_root.map(fs::canonicalize).transpose()?,
        };
        let db = s.open_database(!s.database.try_exists()?)?;
        if s.uses_previous_profile() {
            // Never turn an unrelated old file into a new, empty workspace.
            migration::require_profile_schema(&db)?;
        }
        db.execute_batch("CREATE TABLE IF NOT EXISTS tasks(id TEXT PRIMARY KEY, data TEXT NOT NULL, updated TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS commands(task TEXT, id TEXT, digest TEXT NOT NULL, version INTEGER NOT NULL, PRIMARY KEY(task,id));
        CREATE TABLE IF NOT EXISTS objects(task TEXT, hash TEXT, bytes BLOB NOT NULL, PRIMARY KEY(task,hash));")?;
        agent::init(&db)?;
        Ok(s)
    }
    fn uses_previous_profile(&self) -> bool {
        self.database != self.profile.join("lumathesis.sqlite3")
    }
    fn db(&self) -> Result<Connection> {
        self.open_database(false)
    }
    fn open_database(&self, create: bool) -> Result<Connection> {
        use rusqlite::OpenFlags;
        ensure!(
            self.database == profile_database(&self.profile)?,
            "profile database changed, restart the service"
        );
        let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW;
        if create && !self.uses_previous_profile() {
            flags |= OpenFlags::SQLITE_OPEN_CREATE;
        }
        let db = Connection::open_with_flags(&self.database, flags)?;
        db.execute_batch("PRAGMA trusted_schema=OFF")?;
        db.busy_timeout(Duration::from_secs(10))?;
        Ok(db)
    }
    fn workspace(&self, id: &str) -> Result<PathBuf> {
        // IDs can contain colons or reserved device names. They are never filesystem paths.
        let mut root = self.profile.clone();
        for part in ["workspaces", &hash(id)] {
            root.push(part);
            files::directory(&root)?;
        }
        files::directory(&root.join("paper"))?;
        Ok(root)
    }
    fn download(&self, task_id: &str, artifact_id: &str) -> Result<(String, fs::File)> {
        let db = self.db()?;
        let t = task(&db, task_id)?;
        let a = rows(&t, "artifacts")
            .iter()
            .find(|a| a["artifact_id"] == artifact_id)
            .context("not_found: unknown artifact")?;
        let data = files::verified(&db, &t, a)?;
        let mut file = tempfile::tempfile()?;
        file.write_all(&data)?;
        file.rewind()?;
        Ok((field(a, "file_name")?.to_owned(), file))
    }
    fn invoke(&self, name: &str, args: Value) -> Result<Value> {
        ensure!(
            protocol::enabled(name, self.reviewer.is_some()),
            "unknown tool or forbidden: {name}"
        );
        self.call(name, args, false)
    }
    fn call(&self, name: &str, args: Value, web: bool) -> Result<Value> {
        ensure!(args.is_object(), "object expected");
        if let Some(old) = name.strip_prefix("lumathesis5_") {
            // Treat legacy transport hints as metadata, never as session credentials.
            let mut args = args;
            if let Some(root) = args.get("user_data_root") {
                ensure!(
                    Path::new(root.as_str().context("invalid user_data_root")?).canonicalize()?
                        == self.profile,
                    "forbidden: profile_root is fixed by the host"
                );
                args.as_object_mut().unwrap().remove("user_data_root");
            }
            if old.starts_with("runner_")
                && let Some(a) = args.get("actor")
            {
                identifier(field(a, "actor_id")?)?;
                field(a, "surface")?;
                args.as_object_mut().unwrap().remove("actor");
            }
            reject_identity(&args)?;
            return self.compat(old, args);
        }
        reject_identity(&args)?;
        let op = name.strip_prefix("lumathesis_").context("unknown tool")?;
        let mut imported;
        let mut req = args.get("request").unwrap_or(&args);
        if op == "import_legacy_task" && req.get("payload").is_none() {
            imported = req.clone();
            imported["expected_version"] = json!(0);
            imported["payload"] = req.clone();
            req = &imported;
        }
        ensure!(req.is_object(), "invalid request");
        reject_identity(req)?;
        if op == "list_tasks" {
            let db = self.db()?;
            let mut statement = db.prepare("SELECT data FROM tasks ORDER BY updated DESC")?;
            let mut tasks = Vec::new();
            for r in statement.query_map([], |r| r.get::<_, String>(0))? {
                let t: Value = serde_json::from_str(&r?)?;
                if args.get("status").is_none_or(|v| v == &t["status"]) {
                    tasks.push(json!({"task_id":t["task_id"],"title":t["title"],"description":t["description"],"status":t["status"],"stage":t["stage"],"task_version":t["task_version"],"revision":t["revision"],"updated_at":t["updated_at"]}));
                }
            }
            return Ok(json!({"tasks":tasks}));
        }
        let command = req
            .get("command_id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let generated = format!("task-{}", &hash(command)[..24]);
        let id = identifier(
            if matches!(op, "open_task" | "import_legacy_task") && req.get("task_id").is_none() {
                req["payload"]["requested_task_id"]
                    .as_str()
                    .unwrap_or(&generated)
            } else {
                field(req, "task_id")?
            },
        )?;
        let mut db = self.db()?;
        match op {
            "rank_figures" | "audit_journal" | "check_journal_layout" => {
                let t = task(&db, id)?;
                let mut report = production::inspect(&self.workspace(id)?, op, req)?;
                report["task_id"] = json!(id);
                report["task_version"] = t["task_version"].clone();
                return Ok(report);
            }
            "get_task" => return task(&db, id),
            "get_runner_snapshot" => {
                return Ok(json!({"task_id":id,"snapshot":runner::snapshot(&task(&db,id)?)}));
            }
            "list_task_events" => {
                let after = match req.get("after_sequence") {
                    Some(n) => n.as_u64().context("invalid after_sequence")?,
                    None => 0,
                };
                let t = task(&db, id)?;
                return Ok(
                    json!({"task_id":id,"events":rows(&t,"events").iter().filter(|e|e["sequence"].as_u64().unwrap_or(0)>after).collect::<Vec<_>>() }),
                );
            }
            "wait_for_task_change" => {
                let after = req["after_version"]
                    .as_u64()
                    .context("invalid after_version")?;
                let seconds = match req.get("timeout_seconds") {
                    Some(n) => n.as_f64().context("invalid timeout")?,
                    None => 30.,
                };
                ensure!(
                    (1.0..=50.0).contains(&seconds),
                    "timeout_seconds must be 1..50"
                );
                let end = Instant::now() + Duration::from_secs_f64(seconds);
                loop {
                    let t = task(&db, id)?;
                    let v = t["task_version"].as_u64().context("invalid version")?;
                    ensure!(after <= v, "version_conflict: current version {v}");
                    if v > after {
                        return Ok(json!({"changed":true,"task_id":id,"task_version":v,"task":t}));
                    }
                    if Instant::now() >= end {
                        return Ok(json!({"changed":false,"task_id":id,"task_version":v}));
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
            "check_delivery" => return files::check(&db, &task(&db, id)?, req),
            "recover_operation" => {
                let t = task(&db, id)?;
                ensure!(
                    req["expected_version"] == t["task_version"],
                    "version_conflict"
                );
                let key = field(req, "operation_id")?;
                let event=rows(&t,"events").iter().find(|v|v["operation_id"]==key||v["command_id"]==key).context("not_found: no committed operation, replay the original command with the same command_id")?;
                return Ok(json!({"status":"committed","event":event,"task":t}));
            }
            "resolve_decision" | "request_revision" | "local_grant" | "revoke_grant" => {
                ensure!(web, "forbidden: Web user only")
            }
            "submit_review" => ensure!(
                self.reviewer.is_some()
                    && req["payload"]["reviewer_id"].as_str() == self.reviewer.as_deref(),
                "forbidden: start a separate process with the matching --reviewer-id"
            ),
            _ => {}
        }
        identifier(command)?;
        ensure!(
            req.get("schema_version")
                .is_none_or(|v| v == "1.1" || v == "1.0"),
            "unsupported schema_version"
        );
        let expected = req
            .get("expected_version")
            .or_else(|| req.get("expected_revision"))
            .and_then(Value::as_u64)
            .context("missing expected_version")?;
        ensure!(
            op != "import_legacy_task" || expected == 0,
            "legacy imports require a new task"
        );
        let fingerprint = hash(serde_json::to_vec(&(name, web, req))?);
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some(job) = req.get("scheduler_job") {
            let live:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM agent_jobs WHERE task=?1 AND id=?2 AND state='committing' AND cancel=0)",
                params![id,job.as_str().context("invalid scheduler job")?],|r|r.get(0))?;
            ensure!(live, "cancelled or expired submission");
        }
        let prev: Option<(String, u64)> = tx
            .query_row(
                "SELECT digest,version FROM commands WHERE task=?1 AND id=?2",
                params![id, command],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((digest, version)) = prev {
            ensure!(
                digest == fingerprint || migration::matches_prior_command(&digest, op, web, req)?,
                "idempotency_conflict: command_id already used"
            );
            let mut t = task(&tx, id)?;
            t["replayed"] = json!(true);
            t["committed_version"] = json!(version);
            return Ok(t);
        }
        let new = matches!(op, "open_task" | "import_legacy_task") && expected == 0;
        let mut t = if new {
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM tasks WHERE id=?1)",
                [id],
                |r| r.get(0),
            )?;
            ensure!(!exists, "version_conflict: task already exists");
            let root = self.workspace(id)?;
            json!({"task_id":id,"title":id,"workspace_root":root,"task_version":0,"revision":0,"status":"active","stage":"intake","created_at":stamp(),
                "configuration":{},"material_grants":[],"artifacts":[],"decisions":[],"milestones":[],"evidence_links":[],"reviews":[],"findings":[],"events":[],"feedback":[],"delivery":null,"delivery_history":[],"issues":[],"external_action_authorized":false})
        } else {
            task(&tx, id)?
        };
        ensure!(
            t["task_version"] == expected,
            "version_conflict: current version {}",
            t["task_version"]
        );
        let version = expected.checked_add(1).context("version overflow")?;
        let payload = req.get("payload").unwrap_or(req);
        reject_identity(payload)?;
        protocol::validate(op, payload)?;
        let event = self.apply(&tx, &mut t, op, req, payload, web)?;
        if matches!(
            op,
            "save_configuration" | "authorize_materials" | "runner_materials"
        ) {
            kernel::revoke(&mut t)?;
            t["contribution_decision"] = Value::Null;
            for d in records(&mut t, "decisions")? {
                if d["status"] == "pending" && d["source_stage"] == "awaiting_contribution" {
                    d["status"] = json!("superseded");
                }
            }
            for review in records(&mut t, "reviews")? {
                review["stale"] = json!(true);
            }
            if !t["runner_stage"].is_null() && op != "runner_materials" {
                if op == "authorize_materials" {
                    runner::capture_inventory(&mut t)?;
                }
                let stage = if t["configuration_origin"] == "web_user" {
                    "awaiting_research"
                } else {
                    "awaiting_configuration"
                };
                runner::issue(&mut t, stage);
            }
        }
        let now = stamp();
        t["updated_at"] = json!(now);
        t["task_version"] = json!(version);
        t["revision"] = json!(version);
        if op != "prepare_delivery"
            && !matches!(op, "open_task" | "runner_resume" | "rename" | "set_status")
            && !t["delivery"].is_null()
            && t["delivery"]["task_version"] != version
        {
            let previous = t["delivery"].take();
            records(&mut t, "delivery_history")?.push(previous);
            if t["runner_stage"] == "target_package_ready" {
                runner::issue(&mut t, "awaiting_canonical");
            }
            t["status"] = json!("active");
        }
        if !matches!(op, "prepare_delivery" | "rename" | "set_status") && t["delivery"].is_null() {
            t["status"] = json!(if rows(&t, "decisions")
                .iter()
                .any(|d| d["status"] == "pending")
            {
                "awaiting_user"
            } else if rows(&t, "findings").iter().any(|f| f["status"] == "open") {
                "revision_required"
            } else {
                "active"
            });
        }
        t["readiness"] = json!({"local_download_ready":t["delivery"]["local_download_ready"]==true,"submission_ready":false,"external_action_authorized":false});
        let surface = if web {
            "web"
        } else if op == "submit_review"
            || (op == "runner_answer_host_materialized_stage" && req["review"].is_object())
        {
            "reviewer"
        } else {
            "agent"
        };
        records(&mut t,"events")?.push(json!({"sequence":version,"event_id":uuid(),"event_type":event,"task_id":id,"task_version":version,"command_id":command,"operation_id":command,"created_at":now,"surface":surface}));
        tx.execute("INSERT INTO tasks VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET data=excluded.data,updated=excluded.updated",params![id,t.to_string(),now])?;
        tx.execute(
            "INSERT INTO commands VALUES(?1,?2,?3,?4)",
            params![id, command, fingerprint, version],
        )?;
        tx.commit()?;
        Ok(t)
    }

    fn apply(
        &self,
        db: &Connection,
        t: &mut Value,
        op: &str,
        req: &Value,
        p: &Value,
        web: bool,
    ) -> Result<&'static str> {
        let event = match op {
            "layout_journal" => {
                ensure!(t["status"] != "archived", "archived task");
                let root = self.workspace(field(t, "task_id")?)?;
                t["last_journal_layout"] = production::layout(&root, p)?;
                "journal.formatted"
            }
            "generate_figures" => {
                ensure!(t["status"] != "archived", "archived task");
                let root = self.workspace(field(t, "task_id")?)?;
                t["last_figure_job"] = production::generate(&root, p)?;
                "figures.generated"
            }
            "rename" => {
                t["title"] = json!(field(p, "title")?.trim());
                "task.renamed"
            }
            "set_status" => {
                ensure!(
                    matches!(
                        p["status"].as_str(),
                        Some("active" | "created" | "blocked" | "archived")
                    ),
                    "unsupported task status"
                );
                t["status"] = p["status"].clone();
                "task.status_changed"
            }
            "local_grant" => {
                kernel::revoke(t)?;
                kernel::bind_grant(t, p)?;
                "delegation.granted"
            }
            "revoke_grant" => {
                kernel::revoke(t)?;
                "delegation.revoked"
            }
            "open_task" => {
                let creating = t["task_version"] == 0;
                ensure!(
                    (p["mode"] == "open") == creating,
                    "open requires a new task, resume requires an existing one"
                );
                if creating {
                    for key in ["title", "description"] {
                        if let Some(v) = p.get(key) {
                            t[key] = v.clone();
                        }
                    }
                    if let Some(roots) = req.get("materials_roots") {
                        self.roots(t, roots)?;
                    }
                    "task.opened"
                } else {
                    "task.resumed"
                }
            }
            "import_legacy_task" => {
                let path = Path::new(field(p, "job_path")?);
                ensure!(
                    path.is_absolute()
                        && path.is_file()
                        && !path.is_symlink()
                        && path.metadata()?.len() < 8_388_608,
                    "expected a local integration-job JSON"
                );
                let mut job = crate::load(path)?;
                crate::compat::job_metadata(&mut job);
                runner::validate(include_str!("service/integration-job.schema.json"), &job)?;
                ensure!(
                    job.is_object()
                        && (job["job_id"].is_string()
                            || job["task_id"].is_string()
                            || job["contract"] == "lumathesis.integration-job"),
                    "invalid legacy job"
                );
                t["legacy_job_sha256"] = json!(crate::sha(path)?);
                t["title"] = p
                    .get("title")
                    .or(job.get("title"))
                    .unwrap_or(&t["task_id"])
                    .clone();
                if job["configuration"].is_object() {
                    t["configuration"] = job["configuration"].clone();
                }
                // Preserve an inert snapshot. No authority or old delivery state is inherited.
                t["legacy_job"] = job;
                "task.imported"
            }
            "save_configuration" => {
                let patch = p.get("patch").unwrap_or(p);
                ensure!(
                    patch.is_object() && patch.as_object().is_some_and(|v| !v.is_empty()),
                    "empty configuration"
                );
                reject_identity(patch)?;
                merge(&mut t["configuration"], patch);
                t["configuration_origin"] = json!(if web { "web_user" } else { "agent" });
                t["external_processing_consent"] =
                    json!(web && patch["privacy"]["allow_external_processing"] == true);
                t["configuration_stale"] = json!(false);
                t["configuration_user_confirmed"] = json!(web);
                if web && t["runner_stage"] == "awaiting_configuration" {
                    runner::issue(t, "awaiting_research");
                }
                "configuration.saved"
            }
            "authorize_materials" => {
                files::grants(&self.profile, t, p)?;
                "materials.authorized"
            }
            "commit_milestone" => {
                for a in rows(p, "artifact_ids") {
                    files::artifact(t, a)?;
                }
                let mut m = p.clone();
                m["milestone_id"] = json!(format!("milestone-{}", uuid()));
                records(t, "milestones")?.push(m);
                t["stage"] = p["stage"].clone();
                "milestone.committed"
            }
            "bind_evidence" => {
                ensure!(
                    !rows(t, "evidence_links").contains(p),
                    "duplicate evidence link"
                );
                records(t, "evidence_links")?.push(p.clone());
                t["stage"] = json!("evidence");
                "evidence.bound"
            }
            "request_decision" => {
                ensure!(
                    p["task_version"] == t["task_version"]
                        && p["requested_by_command_id"] == req["command_id"],
                    "version_conflict: decision request mismatch"
                );
                ensure!(
                    !rows(t, "decisions")
                        .iter()
                        .any(|d| d["decision_id"] == p["decision_id"]),
                    "duplicate decision"
                );
                let mut seen = std::collections::HashSet::new();
                let mut frozen = json!({});
                let mut freeze = |value: &Value| -> Result<()> {
                    let path = value.as_str().context("invalid figure file")?;
                    ensure!(
                        [
                            "paper/figures/",
                            "paper/figure-candidates/",
                            "paper/references/"
                        ]
                        .iter()
                        .any(|prefix| path.starts_with(prefix)),
                        "invalid figure path"
                    );
                    let data = files::read(t, &json!({"relative_path":path}))?;
                    files::media(&data, "figure")?;
                    frozen[path] = json!(hash(data));
                    Ok(())
                };
                let mut reference = std::collections::HashSet::new();
                for category in ["reference_files", "comparison_files", "current_files"] {
                    for file in rows(&p["figure"], category) {
                        if category == "current_files" {
                            ensure!(!reference.contains(file), "reference cannot be current");
                        } else {
                            reference.insert(file);
                        }
                        freeze(file)?;
                    }
                }
                for opt in rows(p, "allowed_decisions") {
                    let key = field(opt, "option_id")?;
                    ensure!(seen.insert(key), "duplicate option");
                    let known = match key {
                        "keep" | "adopt" | "reject" | "revise" => Some(key),
                        "request-changes" | "request_changes" | "modify" => Some("revise"),
                        _ => None,
                    };
                    let action = opt["action"].as_str().or(known);
                    if p["decision_type"] == "figure" {
                        ensure!(
                            action.is_some() && (known.is_none() || action == known),
                            "ambiguous figure action"
                        );
                    }
                    for file in rows(opt, "files") {
                        ensure!(
                            !matches!(action, Some("keep" | "adopt"))
                                || (!reference.contains(file)
                                    && !file
                                        .as_str()
                                        .unwrap_or_default()
                                        .starts_with("paper/references/")),
                            "cannot adopt a reference file"
                        );
                        freeze(file)?;
                    }
                }
                let mut d = p.clone();
                d["file_hashes"] = frozen;
                d["status"] = json!("pending");
                check_expiry(&d)?;
                // Only a fresh question for the same scope can supersede an unusable pending one.
                let obsolete = rows(t, "decisions")
                    .iter()
                    .enumerate()
                    .filter_map(|(i, old)| {
                        (old["status"] == "pending"
                            && old["decision_type"] == d["decision_type"]
                            && old["scope_refs"] == d["scope_refs"]
                            && (check_expiry(old).is_err() || !decision_files_match(t, old)))
                        .then_some(i)
                    })
                    .collect::<Vec<_>>();
                for i in obsolete {
                    t["decisions"][i]["status"] = json!("superseded");
                    t["decisions"][i]["superseded_by"] = d["decision_id"].clone();
                }
                records(t, "decisions")?.push(d);
                "decision.requested"
            }
            "resolve_decision" | "apply_delegation" => {
                let pos = rows(t, "decisions")
                    .iter()
                    .position(|v| v["decision_id"] == p["decision_id"] && v["status"] == "pending")
                    .context("not_found: pending decision")?;
                let d = &t["decisions"][pos];
                check_expiry(d)?;
                ensure!(
                    rows(d, "allowed_decisions")
                        .iter()
                        .any(|v| v["option_id"] == p["option_id"]),
                    "invalid option"
                );
                ensure!(decision_files_match(t, d), "figure changed since request");
                let delegated = op == "apply_delegation";
                if delegated {
                    ensure!(p["grant_id"] == t["local_grant"]["grant_id"], "wrong grant");
                    let selected = rows(d, "allowed_decisions")
                        .iter()
                        .find(|v| v["option_id"] == p["option_id"])
                        .context("invalid option")?;
                    let class = match field(d, "decision_type")? {
                        "contribution" => "contribution_selection",
                        "motivation" => "motivation_selection",
                        "target_boundary" => "non_author_local_target_adaptation",
                        "figure" => match selected
                            .get("action")
                            .unwrap_or(&selected["option_id"])
                            .as_str()
                        {
                            Some("keep" | "adopt" | "revise") => "figure_keep_or_transform",
                            Some("reject") => "figure_omit",
                            _ => bail!("unsupported figure intent"),
                        },
                        _ => bail!("forbidden: user-only decision"),
                    };
                    kernel::check_grant(t, class)?;
                    field(p, "reason")?;
                }
                let d = &mut t["decisions"][pos];
                d["resolution"] = json!({"decision_id":p["decision_id"],"option_id":p["option_id"],"reason":p["reason"]});
                d["resolution"]["confirmed_at"] = json!(stamp());
                if delegated {
                    d["resolution"]["origin"] = json!("delegated_local_test");
                    d["resolution"]["grant_id"] = p["grant_id"].clone();
                } else {
                    d["resolution"]["origin"] = json!("web_user");
                }
                d["status"] = json!("resolved");
                if d["decision_type"] == "contribution" {
                    t["contribution_decision"] = d.clone();
                }
                "decision.resolved"
            }
            "publish_artifact" => {
                files::publish(db, t, p)?;
                "artifact.published"
            }
            "submit_review" => {
                ensure!(
                    !rows(t, "reviews")
                        .iter()
                        .any(|r| r["review_id"] == p["review_id"]),
                    "duplicate review"
                );
                let mut review = p.clone();
                let mut hashes = json!({});
                for id in rows(p, "reviewed_artifact_ids") {
                    let a = files::artifact(t, id)?;
                    files::verified(db, t, a)?;
                    hashes[field(a, "artifact_id")?] = a["sha256"].clone();
                }
                ensure!(
                    p.get("reviewed_hashes").is_none_or(|v| v == &hashes),
                    "reviewed hashes mismatch"
                );
                review["reviewed_hashes"] = hashes;
                if let Some(id) = p.get("report_artifact_id") {
                    let a = files::artifact(t, id)?;
                    files::verified(db, t, a)?;
                    review["report_sha256"] = a["sha256"].clone();
                }
                for f in rows(p, "findings") {
                    ensure!(
                        !rows(t, "findings")
                            .iter()
                            .any(|a| a["finding_id"] == f["finding_id"]),
                        "duplicate finding"
                    );
                    let mut finding = f.clone();
                    finding["review_id"] = p["review_id"].clone();
                    finding["status"] = json!("open");
                    records(t, "findings")?.push(finding);
                }
                records(t, "reviews")?.push(review);
                t["stage"] = json!("review");
                "review.submitted"
            }
            "resolve_finding" => {
                ensure!(
                    p["revision_id"].as_str() == Some(&t["task_version"].to_string()),
                    "version_conflict: stale resolution"
                );
                for id in rows(p, "resolution_artifact_ids") {
                    files::verified(db, t, files::artifact(t, id)?)?;
                }
                let f = records(t, "findings")?
                    .iter_mut()
                    .find(|f| f["finding_id"] == p["finding_id"] && f["status"] == "open")
                    .context("not_found: open finding")?;
                f["status"] = json!("resolved");
                f["resolution"] = p.clone();
                "finding.resolved"
            }
            "prepare_delivery" => {
                files::prepare(db, t, p)?;
                "delivery.ready"
            }
            "request_revision" => {
                if let Some(path) = p.get("feedback_file") {
                    files::read(t, &json!({"relative_path":path}))?;
                }
                if t["inventory"].is_null() {
                    runner::capture_inventory(t)?;
                }
                kernel::revoke(t)?;
                let mut entry = p.clone();
                entry["origin"] = json!("web_user");
                entry["created_at"] = json!(stamp());
                records(t, "feedback")?.push(entry);
                for r in records(t, "reviews")? {
                    r["stale"] = json!(true);
                }
                for a in records(t, "artifacts")? {
                    if a["artifact_type"] == "delivery_package" {
                        a["stale"] = json!(true);
                    }
                }
                runner::issue(
                    t,
                    match p["scope"].as_str() {
                        Some("manuscript") => "awaiting_canonical",
                        Some("figures") => "awaiting_figure_intent",
                        Some("figure_mapping") => "awaiting_claim_graph",
                        _ => "awaiting_research",
                    },
                );
                "revision.requested"
            }
            other if other.starts_with("runner_") => return self.advance(db, t, other, req),
            _ => bail!("unknown operation: {op}"),
        };
        Ok(event)
    }
}
fn check_expiry(decision: &Value) -> Result<()> {
    if let Some(exp) = decision["expires_at"].as_str() {
        ensure!(
            chrono::DateTime::parse_from_rfc3339(exp)? > Utc::now(),
            "decision expired"
        );
    }
    Ok(())
}

fn decision_files_match(t: &Value, d: &Value) -> bool {
    d["file_hashes"].as_object().is_none_or(|map| {
        map.iter().all(|(p, h)| {
            files::read(t, &json!({"relative_path":p})).is_ok_and(|bytes| hash(bytes) == *h)
        })
    })
}
