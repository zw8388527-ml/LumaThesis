//! Synthetic archives model kernel 1.2 and P1 event records independently.
//! Kernel revisions and event sequence numbers are deliberately distinct.
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;
fn digest(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data))
}
const PDF: &[u8] = b"%PDF-1.7\narchived manuscript\n%%EOF";
const NOW: &str = "2026-10-25T10:00:00Z";
fn historical(suffix: &str) -> String {
    ["paper", "spine", suffix].concat()
}
struct Fixture {
    kernel: Connection,
    domain: Connection,
    old: PathBuf,
    new: PathBuf,
    kpath: PathBuf,
    dpath: PathBuf,
    _dir: TempDir,
}
impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old");
        let new = dir.path().join("new");
        let kpath = old.join("data/tasks/registry/product-kernel.sqlite3");
        let dpath = old.join("data/domain-events.sqlite3");
        fs::create_dir_all(kpath.parent().unwrap()).unwrap();
        let kernel = Connection::open(&kpath).unwrap();
        kernel
            .execute_batch(include_str!("migration_kernel.sql"))
            .unwrap();
        kernel
            .execute(
                "INSERT INTO schema_meta(singleton,product_id) VALUES (1, ?1)",
                [historical("5")],
            )
            .unwrap();
        let domain = Connection::open(&dpath).unwrap();
        domain
            .execute_batch(include_str!("migration_domain.sql"))
            .unwrap();
        Self {
            old,
            new,
            kernel,
            domain,
            kpath,
            dpath,
            _dir: dir,
        }
    }
    fn run_root(&self, id: &str) -> PathBuf {
        self.old
            .join("data/tasks/tasks")
            .join(id)
            .join("runs/run-a")
    }
    fn seed(&self, id: &str) {
        let ws = format!(r"C:\old-profile\data\tasks\tasks\{id}");
        let run = format!(r"{ws}\runs\run-a");
        let destination = self.run_root(id).join("public-artifacts/manuscript.pdf");
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::write(&destination, PDF).unwrap();
        let original = format!(r"{run}\public-artifacts\manuscript.pdf");
        let hash = digest(PDF);
        let receipt = json!({"contract":historical("5.artifact-receipt"),"schema_version":"1.0","receipt_id":format!("pub-{id}"),
            "artifact_id":"pdf-a","artifact_type":"paper.pdf","path":original,"sha256":hash,"size_bytes":PDF.len(),
            "subject":{"task_id":id,"revision_id":"0","input_hashes":{"authorized-source":hash}},
            "authority":{"kind":"host_materialized","producer_id":historical("-public-import")},
            "metadata":{"product_build_id":"demo","filename":"论文.pdf","media_type":"application/pdf"}});
        let state =
            json!({"runner":{"resume_token":"TEST-PRIVATE"},"configuration":{"workflow":"audit"}});
        self.kernel
            .execute(
                "INSERT INTO tasks(task_id,title,description,workspace_root,run_root,material_grants_json,
                    product_manifest_json,state_json,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?,?)",
                params![
                    id,
                    "论文",
                    "已有任务",
                    ws,
                    run,
                    r#"[{"grant_id":"TEST-PRIVATE"}]"#,
                    r#"{"build_id":"demo"}"#,
                    state.to_string(),
                    NOW,
                    NOW
                ],
            )
            .unwrap();
        self.kernel
            .execute(
                "INSERT INTO events VALUES(?,1,0,'task.created',?,'{}',?)",
                params![id, format!("create-{id}"), NOW],
            )
            .unwrap();
        self.kernel
            .execute(
                "INSERT INTO artifacts VALUES(?,?,0,'pdf-a','paper.pdf',?,?,?,?)",
                params![
                    format!("pub-{id}"),
                    id,
                    original,
                    hash,
                    receipt.to_string(),
                    NOW
                ],
            )
            .unwrap();
        let configuration = json!({"workflow":"rewrite_existing","formats":["pdf"],"api_key":"TEST-PRIVATE",
            "privacy":{"secret":"TEST-PRIVATE","allow_external_processing":true},
            "network_policy":{"allow_network":true,"allow_external_upload":true},
            "budget":{"token_limit":2000}});
        let milestone = json!({"milestone_id":"m1","stage":"draft","artifact_ids":["pdf-a"],"summary":"Initial draft"});
        let decision = json!({"decision_id":"d1","decision_type":"contribution","status":"resolved","prompt":"Pick a claim","allowed_decisions":["a","b"],"option_id":"a","reason":"Evidence","confirmed_at":NOW});
        let output = json!({"artifact_id":"pdf-a","artifact_type":"pdf","stage":"draft","sha256":hash,
            "media_type":"application/pdf","producer_id":historical("-public-import")});
        let review = json!({"review_id":"review-1","reviewer_id":"r","decision":"accept","reviewed_hashes":{"pdf-a":hash},"reviewed_artifact_ids":["pdf-a"],"finding_ids":[],"token":"TEST-PRIVATE"});
        let delivery = json!({"package_artifact_id":"pkg-1","local_download_ready":true,"external_action_authorized":true,"submission_ready":true});
        let events = [
            ("task.opened", json!({"mode":"open"})),
            (
                "configuration.saved",
                json!({"configuration":configuration,"material_grants":[{"uri":"TEST-PRIVATE"}]}),
            ),
            ("decision.required", decision.clone()),
            (
                "decision.resolved",
                json!({"decision_id":"d1","option_id":"a","confirmed_at":NOW}),
            ),
            ("milestone.committed", milestone.clone()),
            ("artifact.published", output.clone()),
            ("review.submitted", review.clone()),
            ("delivery.ready", delivery.clone()),
        ];
        let projection = json!({"task_id":id,"task_version":events.len(),"configuration":configuration,"stage":"delivery","status":"delivery_ready",
            "decisions":[decision],"reviews":[review],"milestones":[milestone],"artifacts":[output],"delivery":delivery,
            "findings":[],"materials":[],"evidence_links":[],"configuration_user_confirmed":true});
        for (i, (name, payload)) in events.into_iter().enumerate() {
            let n = i + 1;
            let cmd = format!("{id}-cmd-{n}");
            let event_id = format!("evt-{id}-{n}");
            let e = json!({"contract":historical(".domain-event"),"schema_version":"1.1","event_id":event_id,"sequence":n,"task_version":n,"task_id":id,"event_type":name,"payload":payload,"actor":{"actor_id":"r","surface":"business","session_id":"TEST-PRIVATE"},"occurred_at":NOW,"command_id":cmd,"external_action_authorized":false});
            self.domain
                .execute(
                    "INSERT INTO domain_events VALUES(?,?,?,?,?)",
                    params![event_id, id, n, n, e.to_string()],
                )
                .unwrap();
            self.domain
                .execute("INSERT INTO domain_commands VALUES(?,?)", params![cmd, id])
                .unwrap();
        }
        self.domain
            .execute(
                "INSERT INTO task_projections VALUES(?,8,?)",
                params![id, projection.to_string()],
            )
            .unwrap();
    }
    fn migrate(&self, extra: &[&str], success: bool) -> Value {
        let out = Command::new(env!("CARGO_BIN_EXE_lumathesis"))
            .arg("migrate")
            .arg("--source-root")
            .arg(&self.old)
            .arg("--profile-root")
            .arg(&self.new)
            .args(extra)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            out.status.code(),
            Some(if success { 0 } else { 2 }),
            "{stderr} {}",
            String::from_utf8_lossy(&out.stdout)
        );
        if !success {
            return json!(stderr);
        }
        serde_json::from_slice(&out.stdout).unwrap()
    }
    fn target(&self) -> Connection {
        Connection::open(self.new.join("lumathesis.sqlite3")).unwrap()
    }
    fn invoke(&self, name: &str, arguments: &Value) -> std::process::Output {
        Command::new(env!("CARGO_BIN_EXE_lumathesis"))
            .args(["host", "--profile-root"])
            .arg(&self.new)
            .args([name, "--arguments", &arguments.to_string()])
            .output()
            .unwrap()
    }
    fn task(&self, id: &str) -> Value {
        let out = self.invoke("lumathesis_get_task", &json!({"task_id":id}));
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }
    fn source_hashes(&self) -> Vec<String> {
        [
            &self.kpath,
            &self.dpath,
            &self.kpath.with_file_name("product-kernel.sqlite3-wal"),
        ]
        .iter()
        .map(|p| digest(fs::read(p).unwrap()))
        .collect()
    }
}
#[test]
fn wal_preview_apply_replay_and_conflict() {
    let f = Fixture::new();
    f.seed("alpha");
    let before = f.source_hashes();
    let preview = f.migrate(&[], true);
    assert!(!f.new.exists());
    assert_eq!(preview["would_import"], 1);
    assert_eq!(preview["tasks"][0]["verified_outputs"], 1);
    assert_eq!(f.source_hashes(), before);
    let applied = f.migrate(&["--apply"], true);
    assert_eq!(applied["imported"], 1);
    let dir = Path::new(applied["backup"].as_str().unwrap());
    let manifest: Value =
        serde_json::from_slice(&fs::read(dir.join("manifest.json")).unwrap()).unwrap();
    for name in ["product-kernel.sqlite3", "domain-events.sqlite3"] {
        assert_eq!(
            digest(fs::read(dir.join(name)).unwrap()),
            manifest["database_sha256"][name]
        );
    }
    let old = Connection::open(dir.join("product-kernel.sqlite3")).unwrap();
    assert_eq!(
        old.query_row("SELECT count(*) FROM tasks", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    let task = f.task("alpha");
    assert_eq!(task["migration"]["source"], "legacy_sqlite");
    assert_eq!(
        task["artifacts"][0]["producer_id"],
        "lumathesis-public-import"
    );
    assert!(!task.to_string().contains(&historical("")));
    assert_eq!(task["task_version"], 9);
    assert_eq!(task["artifacts"][0]["file_name"], "论文.pdf");
    assert_eq!(task["configuration"]["workflow"], "rewrite_existing");
    assert_eq!(
        task["configuration"]["privacy"]["allow_external_processing"],
        false
    );
    assert_eq!(
        task["configuration"]["network_policy"]["allow_external_upload"],
        false
    );
    assert_eq!(
        task["configuration"]["network_policy"]["allow_network"],
        false
    );
    assert_eq!(task["configuration"]["budget"]["token_limit"], 2000);
    assert_eq!(task["configuration_user_confirmed"], false);
    assert_eq!(task["external_action_authorized"], false);
    assert_eq!(task["material_grants"], json!([]));
    assert_eq!(task["reviews"][0]["stale"], true);
    assert_eq!(task["decisions"][0]["resolution"]["option_id"], "a");
    assert_eq!(task["milestones"][0]["milestone_id"], "m1");
    assert_eq!(task["delivery"], Value::Null);
    assert_eq!(task["delivery_history"][0]["submission_ready"], false);
    assert_eq!(task["events"][7]["sequence"], 8);
    assert!(!task.to_string().contains("TEST-PRIVATE"));
    let bytes: Vec<u8> = f
        .target()
        .query_row("SELECT bytes FROM objects WHERE task='alpha'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(bytes, PDF);
    let replay = f.migrate(&["--apply"], true);
    assert_eq!(replay["unchanged"], 1);
    assert_eq!(replay["backup"], Value::Null);
    assert_eq!(f.source_hashes(), before);
    f.target()
        .execute(
            "UPDATE tasks SET data=json_set(data,'$.task_version',10)",
            [],
        )
        .unwrap();
    assert!(
        f.migrate(&["--apply"], false)
            .as_str()
            .unwrap()
            .contains("version_conflict")
    );
}
#[test]
fn unknown_identifiers_do_not_gain_legacy_access() {
    let f = Fixture::new();
    f.seed("alpha");
    for product in [
        historical("5").to_uppercase(),
        historical("50"),
        "third-party5".to_owned(),
    ] {
        f.kernel
            .execute("UPDATE schema_meta SET product_id=?1", [product])
            .unwrap();
        assert!(
            f.migrate(&["--apply"], false)
                .as_str()
                .unwrap()
                .contains("schema")
        );
    }
    f.kernel
        .execute("UPDATE schema_meta SET product_id=?1", [historical("5")])
        .unwrap();
    f.domain.execute(
        "UPDATE domain_events SET event_json=json_set(event_json,'$.contract',?1) WHERE sequence=1",
        [historical("5.domain-event")],
    ).unwrap();
    assert!(
        f.migrate(&["--apply"], false)
            .as_str()
            .unwrap()
            .contains("domain event")
    );
    f.domain.execute(
        "UPDATE domain_events SET event_json=json_set(event_json,'$.contract',?1) WHERE sequence=1",
        [historical(".domain-event")],
    ).unwrap();
    f.kernel
        .execute(
            "UPDATE artifacts SET receipt_json=json_set(receipt_json,'$.contract',?1)",
            [historical("5.artifact-receipt.extra")],
        )
        .unwrap();
    assert!(
        f.migrate(&["--apply"], false)
            .as_str()
            .unwrap()
            .contains("identity mismatch")
    );
    assert!(!f.new.exists());
}

#[test]
fn prior_profile_displays_current_metadata_and_preserves_source_fingerprint() {
    let f = Fixture::new();
    f.seed("alpha");
    let user_title = format!("A study of {}", historical("5"));
    f.kernel
        .execute("UPDATE tasks SET title=?1", [&user_title])
        .unwrap();
    f.migrate(&["--apply"], true);

    // Reconstruct the old destination record and its original import receipt.
    let db = f.target();
    let mut t = f.task("alpha");
    t["migration"]["source"] = json!(historical("5"));
    t["artifacts"][0]["producer_id"] = json!(historical("-public-import"));
    let old_file = ["paper", "spine", "config.json"].join("_");
    t["legacy_job"] = json!({
        "contract":historical(".integration-job"),
        "paper":{"required_artifacts":[old_file, "paper.tex"]},
        "manuscript":{"source_file":old_file}
    });
    t["legacy_job_sha256"] = json!(digest(t["legacy_job"].to_string()));
    t["local_grant"] = json!({"contract":historical("5.local-delegation-grant"), "revoked":true});
    t["configuration"]["interaction"] = json!({"grant":t["local_grant"]});
    t["stage_answers"]["awaiting_research"] = json!({
        "contract":historical("5.academic-stage-answer"),
        "payload":{"contract":historical("5.runtime-research-bundle"),"summary":user_title}
    });
    let frozen = json!({"contract":historical("5.local-delegation-grant")});
    t["base_inputs"]["source:example"] = frozen.clone();
    let snapshot = t.to_string();
    db.execute("UPDATE tasks SET data=?1", [&snapshot]).unwrap();
    assert_eq!(
        db.execute(
            "UPDATE commands SET digest=?1 WHERE id LIKE 'migration-%'",
            [digest(&snapshot)]
        )
        .unwrap(),
        1
    );
    let current = f.task("alpha");
    assert_eq!(current["migration"]["source"], "legacy_sqlite");
    assert_eq!(
        current["legacy_job"]["contract"],
        "lumathesis.integration-job"
    );
    assert_eq!(
        current["legacy_job"]["paper"]["required_artifacts"],
        json!(["lumathesis_config.json", "paper.tex"])
    );
    assert_eq!(current["legacy_job"]["manuscript"]["source_file"], old_file);
    assert_eq!(current["legacy_job_sha256"], t["legacy_job_sha256"]);
    assert_eq!(
        current["artifacts"][0]["producer_id"],
        "lumathesis-public-import"
    );
    assert_eq!(
        current["local_grant"]["contract"],
        "lumathesis5.local-delegation-grant"
    );
    assert_eq!(current["local_grant"]["revoked"], true);
    assert_eq!(
        current["configuration"]["interaction"]["grant"],
        current["local_grant"]
    );
    assert_eq!(
        current["stage_answers"]["awaiting_research"]["payload"]["contract"],
        "lumathesis5.runtime-research-bundle"
    );
    assert_eq!(
        current["stage_answers"]["awaiting_research"]["payload"]["summary"],
        user_title
    );
    assert_eq!(current["title"], user_title);
    assert_eq!(current["base_inputs"]["source:example"], frozen);
    assert_eq!(f.migrate(&["--apply"], true)["unchanged"], 1);
    assert_eq!(
        db.query_row("SELECT data FROM tasks", [], |r| r.get::<_, String>(0))
            .unwrap(),
        snapshot
    );
}

#[test]
fn earlier_command_digest_replays_only_the_original_request_and_surface() {
    let f = Fixture::new();
    f.seed("alpha");
    f.migrate(&["--apply"], true);
    let request = json!({"task_id":"alpha","command_id":"save-configuration","expected_version":8,
        "payload":{"interaction":{"grant":{"contract":historical("5.local-delegation-grant")}}}});
    let original_digest = |web: bool| {
        digest(serde_json::to_vec(&(historical("_save_configuration"), web, &request)).unwrap())
    };
    let db = f.target();
    db.execute(
        "INSERT INTO commands(task,id,digest,version) VALUES ('alpha','save-configuration',?1,9)",
        [original_digest(false)],
    )
    .unwrap();
    let mut current_request = request.clone();
    current_request["payload"]["interaction"]["grant"]["contract"] =
        json!("lumathesis5.local-delegation-grant");
    let call = |req: &Value| f.invoke("lumathesis_save_configuration", &json!({"request":req}));
    for req in [&request, &current_request] {
        let out = call(req);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let t: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(t["replayed"], true);
        assert_eq!(t["committed_version"], 9);
    }
    let mut edited = current_request.clone();
    edited["payload"]["workflow"] = json!("changed");
    assert!(String::from_utf8_lossy(&call(&edited).stderr).contains("idempotency_conflict"));
    db.execute(
        "UPDATE commands SET digest=?1 WHERE id='save-configuration'",
        [original_digest(true)],
    )
    .unwrap();
    assert!(
        String::from_utf8_lossy(&call(&current_request).stderr).contains("idempotency_conflict")
    );
    assert_eq!(f.task("alpha")["task_version"], 9);
}

#[test]
fn selected_batches_take_target_snapshot_and_do_not_overwrite() {
    let f = Fixture::new();
    f.seed("alpha");
    f.seed("beta");
    f.migrate(&["--apply", "--task-id", "alpha"], true);
    let both = f.migrate(&["--apply"], true);
    assert_eq!(both["imported"], 1);
    assert_eq!(both["unchanged"], 1);
    let before = Connection::open(
        Path::new(both["backup"].as_str().unwrap()).join("lumathesis-before.sqlite3"),
    )
    .unwrap();
    assert_eq!(
        before
            .query_row("SELECT id FROM tasks", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "alpha"
    );
    f.kernel
        .execute("UPDATE tasks SET title='changed' WHERE task_id='alpha'", [])
        .unwrap();
    assert!(
        f.migrate(&["--apply"], false)
            .as_str()
            .unwrap()
            .contains("version_conflict")
    );
    assert_eq!(f.task("alpha")["title"], "论文");
}
#[test]
fn corrupted_artifact_aborts_all_or_is_explicitly_skipped() {
    let f = Fixture::new();
    f.seed("alpha");
    f.seed("beta");
    fs::write(
        f.run_root("beta").join("public-artifacts/manuscript.pdf"),
        b"%PDF-changed",
    )
    .unwrap();
    assert!(
        f.migrate(&["--apply"], false)
            .as_str()
            .unwrap()
            .contains("hash or size")
    );
    assert!(!f.new.exists());
    let imported = f.migrate(&["--apply", "--skip-unverified"], true);
    assert_eq!(imported["tasks"][1]["skipped"], json!(["pdf-a"]));
    assert_eq!(f.task("beta")["artifacts"], json!([]));
}
#[test]
fn deleted_cache_replays_events_without_reinstating_authority() {
    let f = Fixture::new();
    f.seed("alpha");
    f.domain
        .execute("DELETE FROM task_projections", [])
        .unwrap();
    f.migrate(&["--apply"], true);
    let t = f.task("alpha");
    assert_eq!(t["migration"]["projection_rebuilt"], true);
    assert_eq!(t["decisions"][0]["legacy_status"], "resolved");
    assert_eq!(t["artifacts"][0]["stale"], true);
}
#[test]
fn future_schema_invalid_sequence_and_projection_conflict() {
    let f = Fixture::new();
    f.seed("alpha");
    f.kernel
        .execute("UPDATE schema_meta SET writer_version='99'", [])
        .unwrap();
    assert!(f.migrate(&[], false).as_str().unwrap().contains("schema"));
    f.kernel
        .execute("UPDATE schema_meta SET writer_version='1.2'", [])
        .unwrap();
    f.domain
        .execute("UPDATE task_projections SET task_version=7", [])
        .unwrap();
    assert!(
        f.migrate(&["--apply"], false)
            .as_str()
            .unwrap()
            .contains("projection")
    );
    f.domain
        .execute("DELETE FROM domain_events WHERE sequence=3", [])
        .unwrap();
    assert!(
        f.migrate(&[], false)
            .as_str()
            .unwrap()
            .contains("event or sequence")
    );
    assert!(!f.new.exists());
}
#[test]
fn receipt_path_escape_and_forged_subject_are_blocked() {
    let f = Fixture::new();
    f.seed("alpha");
    f.kernel
        .execute(
            "UPDATE artifacts SET receipt_json=json_set(receipt_json,'$.subject.task_id','bob')",
            [],
        )
        .unwrap();
    assert!(
        f.migrate(&[], false)
            .as_str()
            .unwrap()
            .contains("identity mismatch")
    );
    f.kernel.execute("UPDATE artifacts SET path='../read.pdf',receipt_json=json_set(receipt_json,'$.path','../read.pdf','$.subject.task_id','alpha')",[]).unwrap();
    fs::write(f.run_root("alpha").parent().unwrap().join("read.pdf"), PDF).unwrap();
    assert!(
        f.migrate(&[], false)
            .as_str()
            .unwrap()
            .contains("unsafe path")
    );
}

#[test]
fn kernel_only_runner_uses_two_independent_hash_checks() {
    let f = Fixture::new();
    f.seed("task-123");
    f.domain
        .execute_batch(
            "DELETE FROM domain_commands; DELETE FROM domain_events; DELETE FROM task_projections;",
        )
        .unwrap();
    let run = f.run_root("task-123");
    fs::write(run.join("old.pdf"), PDF).unwrap();
    let pointer = |name: &str, v: Value| {
        let encoded = serde_json::to_vec(&v).unwrap();
        fs::write(run.join(name), &encoded).unwrap();
        json!({"path":name,"size_bytes":encoded.len(),"sha256":digest(&encoded)})
    };
    let descriptor = pointer(
        "output.json",
        json!({"contract":historical("5.local-file-byte-evidence"),"path":"old.pdf","sha256":digest(PDF),"size_bytes":PDF.len(),"media_type":"application/pdf"}),
    );
    let config = pointer(
        "contract.json",
        json!({"configuration":{"workflow":"build_from_materials","deliverables":["latex","word"]}}),
    );
    let decision = pointer(
        "decision.json",
        json!({"accepted":true,"confirmed_at":NOW,"decisions":["C1"],"session_id":"TEST-PRIVATE"}),
    );
    let state = json!({"runner":{"run_contract":config,"academic_base_artifacts":{"manuscript_pdf":descriptor},"academic_artifacts":{"contribution_boundary_decision":decision}}});
    f.kernel
        .execute("UPDATE tasks SET state_json=?", [state.to_string()])
        .unwrap();
    let result = f.migrate(&["--apply"], true);
    assert_eq!(result["tasks"][0]["verified_outputs"], 2);
    let t = f.task("task-123");
    assert_eq!(t["task_version"], 2);
    assert_eq!(t["configuration"]["formats"], json!(["tex", "docx"]));
    assert_eq!(t["decisions"][0]["historical"], true);
    assert_eq!(t["artifacts"][1]["artifact_id"], "legacy:manuscript_pdf");
    assert_eq!(t["artifacts"][1]["stale"], true);
    assert_eq!(t["events"][0]["command_id"], "create-task-123");
    assert!(!t.to_string().contains("TEST-PRIVATE"));
    fs::write(run.join("output.json"), b"{}").unwrap();
    assert!(
        f.migrate(&[], false)
            .as_str()
            .unwrap()
            .contains("hash or size")
    );
}

#[test]
fn pending_operations_are_archived_and_older_artifacts_remain_historical() {
    let f = Fixture::new();
    f.seed("alpha");
    f.domain.execute("INSERT INTO operation_intents VALUES('retry',?,?)",params![
        json!({"task_id":"alpha","command_id":"retry","command_type":"PrepareDelivery","session_id":"TEST-PRIVATE"}).to_string(),
        json!({"status":"failed","credentials":"TEST-PRIVATE"}).to_string()]).unwrap();
    f.kernel.execute_batch("UPDATE tasks SET revision=1; INSERT INTO events VALUES('alpha',2,1,'task.renamed','rename','{}','2026-10-25T12:00:00Z');").unwrap();
    f.migrate(&["--apply"], true);
    let t = f.task("alpha");
    assert_eq!(t["migration"]["pending_operations"][0]["replayed"], false);
    assert_eq!(
        t["migration"]["pending_operations"][0]["legacy_status"],
        "failed"
    );
    assert_eq!(t["artifacts"][0]["stale"], true);
    assert!(!t.to_string().contains("TEST-PRIVATE"));
}

#[test]
fn failed_second_insert_rolls_back_first_task_commands_and_bytes() {
    let f = Fixture::new();
    f.seed("alpha");
    f.seed("beta");
    fs::create_dir_all(&f.new).unwrap();
    f.target().execute_batch("CREATE TABLE tasks(id TEXT PRIMARY KEY,data TEXT NOT NULL,updated TEXT NOT NULL);
        CREATE TABLE commands(task TEXT,id TEXT,digest TEXT,version INTEGER,PRIMARY KEY(task,id));
        CREATE TABLE objects(task TEXT,hash TEXT,bytes BLOB,PRIMARY KEY(task,hash));
        CREATE TRIGGER fail_beta BEFORE INSERT ON tasks WHEN NEW.id='beta' BEGIN SELECT RAISE(ABORT,'test rollback');END;").unwrap();
    assert!(
        f.migrate(&["--apply"], false)
            .as_str()
            .unwrap()
            .contains("test rollback")
    );
    let db = f.target();
    for table in ["tasks", "objects", "commands"] {
        assert_eq!(
            db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                .get::<_, usize>(0))
                .unwrap(),
            0
        );
    }
}

fn v11(suffix: &str) -> String {
    ["quill", "trace", suffix].concat()
}

#[test]
fn previous_profile_preserves_tasks_old_receipts_and_pre_migration_backups() {
    let f = Fixture::new();
    f.seed("alpha");
    f.seed("beta");
    f.migrate(&["--apply", "--task-id", "alpha"], true);
    let current = f.new.join("lumathesis.sqlite3");
    let previous = f.new.join(v11(".sqlite3"));
    let title = format!("{} research notes", v11(""));
    let frozen = json!({"contract":v11("5.local-delegation-grant")});
    let mut old = f.task("alpha");
    old["title"] = json!(title);
    old["base_inputs"] = frozen.clone();
    old["artifacts"][0]["producer_id"] = json!(v11("-public-import"));
    old["legacy_job"] = json!({
        "contract":v11(".integration-job"),
        "paper":{"required_artifacts":[v11("_config.json")]},
        "manuscript":{"source_file":v11("_config.json")}
    });
    old["stage_answers"]["awaiting_research"] = json!({
        "contract":v11("5.academic-stage-answer"),
        "payload":{"contract":v11("5.runtime-research-bundle"),"summary":title}
    });
    let source = old.to_string();
    let id = "save-v11";
    let prior = json!({"task_id":"alpha","command_id":id,"expected_version":8,
        "payload":{"interaction":{"grant":frozen}}});
    let fingerprint =
        digest(serde_json::to_vec(&(v11("_save_configuration"), false, &prior)).unwrap());
    {
        let db = f.target();
        db.execute("UPDATE tasks SET data=?1", [&source]).unwrap();
        db.execute(
            "UPDATE commands SET digest=?1 WHERE id LIKE 'migration-%'",
            [digest(&source)],
        )
        .unwrap();
        db.execute(
            "INSERT INTO commands(task,id,digest,version) VALUES ('alpha',?1,?2,9)",
            params![id, fingerprint],
        )
        .unwrap();
        let report =
            json!({"review":{"contract":v11("5.web-agent-independent-review"),"summary":title}});
        db.execute(
            "INSERT INTO agent_jobs(id,task,state,created,heartbeat,job) VALUES ('old','alpha','completed','2026-01-01',0,?1)",
            [report.to_string()]
        ).unwrap();
    }
    fs::rename(&current, &previous).unwrap();
    let read = f.task("alpha");
    assert_eq!(read["title"], title);
    assert_eq!(
        read["artifacts"][0]["producer_id"],
        "lumathesis-public-import"
    );
    assert_eq!(read["legacy_job"]["contract"], "lumathesis.integration-job");
    assert_eq!(
        read["legacy_job"]["paper"]["required_artifacts"][0],
        "lumathesis_config.json"
    );
    assert_eq!(
        read["legacy_job"]["manuscript"]["source_file"],
        v11("_config.json")
    );
    assert_eq!(
        read["stage_answers"]["awaiting_research"]["payload"]["summary"],
        title
    );
    assert_eq!(
        read["stage_answers"]["awaiting_research"]["payload"]["contract"],
        "lumathesis5.runtime-research-bundle"
    );
    assert_eq!(read["base_inputs"], frozen);

    let out = Command::new(env!("CARGO_BIN_EXE_lumathesis"))
        .args(["agent", "--profile-root"])
        .arg(&f.new)
        .args(["history", "alpha"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let history: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        history["jobs"][0]["review"]["contract"],
        "lumathesis5.web-agent-independent-review"
    );
    assert_eq!(history["jobs"][0]["review"]["summary"], title);

    let call = |r: &Value| f.invoke("lumathesis_save_configuration", &json!({"request":r}));
    let mut translated = prior.clone();
    translated["payload"]["interaction"]["grant"]["contract"] =
        json!("lumathesis5.local-delegation-grant");
    for req in [&prior, &translated] {
        let out = call(req);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(reply["replayed"], true);
        assert_eq!(reply["committed_version"], 9);
    }
    translated["payload"]["workflow"] = json!("different");
    assert!(String::from_utf8_lossy(&call(&translated).stderr).contains("idempotency_conflict"));

    let preview = f.migrate(&[], true);
    assert_eq!(preview["unchanged"], 1);
    assert_eq!(preview["would_import"], 1);
    let merged = f.migrate(&["--apply"], true);
    assert_eq!(merged["imported"], 1);
    let backup = Path::new(merged["backup"].as_str().unwrap()).join("lumathesis-before.sqlite3");
    assert!(backup.is_file());
    let db = Connection::open(backup).unwrap();
    assert_eq!(
        db.query_row("SELECT data FROM tasks WHERE id='alpha'", [], |r| r
            .get::<_, String>(0))
            .unwrap(),
        source
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM tasks", [], |r| r.get::<_, usize>(0))
            .unwrap(),
        1
    );
    assert_eq!(f.task("beta")["title"], "论文");
    assert!(previous.is_file());
    assert!(!current.exists());
}

#[test]
fn ambiguous_or_incomplete_profiles_do_not_shadow_prior_tasks() {
    let f = Fixture::new();
    f.seed("alpha");
    f.migrate(&["--apply"], true);
    let current = f.new.join("lumathesis.sqlite3");
    let previous = f.new.join(v11(".sqlite3"));
    fs::rename(&current, &previous).unwrap();
    let before = digest(fs::read(&previous).unwrap());
    fs::write(&current, []).unwrap();
    let list = || f.invoke("lumathesis_list_tasks", &json!({}));
    assert!(String::from_utf8_lossy(&list().stderr).contains("ambiguous profile"));
    assert!(
        f.migrate(&["--apply"], false)
            .as_str()
            .unwrap()
            .contains("ambiguous profile")
    );
    assert_eq!(digest(fs::read(&previous).unwrap()), before);
    assert_eq!(fs::metadata(&current).unwrap().len(), 0);
    fs::remove_file(&current).unwrap();
    assert!(list().status.success());
    fs::remove_file(&previous).unwrap();
    let wal = f.new.join(v11(".sqlite3-wal"));
    fs::write(&wal, b"unrecovered").unwrap();
    assert!(String::from_utf8_lossy(&list().stderr).contains("orphaned SQLite"));
    assert_eq!(fs::read(&wal).unwrap(), b"unrecovered");
    assert!(!current.exists());
    fs::remove_file(wal).unwrap();
    Connection::open(&previous)
        .unwrap()
        .execute("CREATE TABLE unrelated (i INTEGER)", [])
        .unwrap();
    assert!(String::from_utf8_lossy(&list().stderr).contains("unsupported database"));
    assert!(!current.exists());
    #[cfg(unix)]
    {
        fs::remove_file(&previous).unwrap();
        std::os::unix::fs::symlink(f.new.join("absent"), &previous).unwrap();
        assert!(!list().status.success());
        assert!(!current.exists());
    }
}
