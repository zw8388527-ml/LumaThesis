//! Legacy job calls use the same dispatcher and profile as MCP.
mod support;
use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};
use tempfile::TempDir;

const BIN: &str = env!("CARGO_BIN_EXE_lumathesis");
struct Fixture {
    _root: TempDir,
    profile: PathBuf,
    project: PathBuf,
}
fn report() -> Value {
    json!({"is_complete":true,"readiness":{"scientific_content_ready":true,"visual_ready":true,
        "citation_verified":true,"metadata_ready":true,"artifact_portable":true}})
}
impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let test = Self {
            profile: root.path().join("profile"),
            project: root.path().join("job"),
            _root: root,
        };
        test.write("integration_job.json",json!({"job_id":"legacy-one","schema_version":"1.0","project_root":".",
            "paper":{"output_dir":"out","required_artifacts":["lumathesis_config.json"]},
            "manuscript":{"require_pdf":false,"require_word":false,
                "receipt_groups":{"profile":["profile.md"],"visual":["visual.md"],"length":["length.md"],"five_dimension":["five.md"]}},
            "figure":{"job_dir":"figure"}}));
        test
    }
    fn write(&self, name: &str, v: Value) {
        let path = self.project.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, v.to_string()).unwrap();
    }
    fn canonical(&self) {
        self.write("integration_state.json",json!({"job_id":"legacy-one","schema_version":"1.3","stage":"canonical_paper_ready","context":{}}));
        self.write("out/progress.json", report());
        fs::create_dir_all(self.project.join("out/final_paper")).unwrap();
        fs::write(self.project.join("out/final_paper/main.tex"),
            "\\documentclass{article}\n\\begin{document}\nFront\n\\section*{Intro}\nOriginal\n\\end{document}\n").unwrap();
        for file in ["profile", "visual", "length", "five"] {
            fs::write(self.project.join(format!("{file}.md")), "Checked").unwrap();
        }
    }
    fn run(&self, op: &str, mut args: Value) -> Result<Value, String> {
        if args.get("job_path").is_none() {
            args["job_path"] = json!("integration_job.json");
        }
        let out = Command::new(BIN)
            .args(["host", "--profile-root"])
            .arg(&self.profile)
            .arg("--legacy-root")
            .arg(&self.project)
            .arg(format!("lumathesis5_{op}"))
            .arg("--arguments")
            .arg(args.to_string())
            .output()
            .unwrap();
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).into());
        }
        Ok(serde_json::from_slice(&out.stdout).unwrap())
    }
    fn call(&self, op: &str, args: Value) -> Value {
        self.run(op, args).unwrap()
    }
}
#[test]
fn configuration_handoff_and_scoped_paths() {
    let t = Fixture::new();
    let start = t.call("status", json!({"host":"claude-code"}));
    assert_eq!(start["host_next"]["host"], "claude-code");
    assert_eq!(start["state"]["task_version"], 0);
    assert!(
        t.run("status", json!({"job_path":"../integration_job.json"}))
            .is_err()
    );
    assert!(
        t.run(
            "save_configuration",
            json!({"configuration":{"workflow":"wrong"}})
        )
        .is_err()
    );
    let saved=t.call("save_configuration",json!({"expected_version":0,"configuration":{
        "workflow":"rewrite_existing","scene":"journal","target_name":" Example ","humanize_tier":"heavy"}}));
    assert_eq!(saved["configuration"]["values"]["target_name"], "Example");
    assert_eq!(
        saved["configuration"]["values"]["author_voice_restoration"],
        "strict"
    );
    assert!(t.run("advance", json!({"expected_version":0})).is_err());
    let state = t.call("advance", json!({"expected_version":1}));
    assert_eq!(state["stage"], "blocked");
    t.write("out/figure_requests.json",json!({"schema_version":"1.0","paper_id":"p","figures":[{
        "figure_id":"F1","figure_kind":"schematic","claim":"Example for the chart","caption":"Figure one",
        "decision":"keep","current_figure":"a.svg"}]}));
    fs::write(t.project.join("a.svg"), "<svg/>").unwrap();
    let signal = json!({"signal":{"schema_version":"1.0","job_id":"legacy-one","signal_type":"continue","source":"codex"}});
    let state = t.call("record_signal", signal);
    assert_eq!(state["stage"], "awaiting_paper_integration", "{state}");
    assert_eq!(
        fs::read_to_string(t.project.join("out/final_paper/figures/F1.svg")).unwrap(),
        "<svg/>"
    );
    t.write("out/progress.json", report());
    assert_eq!(
        t.call("advance", json!({}))["stage"],
        "canonical_paper_ready"
    );
}
#[test]
fn preserve_backups_compare_hashes_and_restore() {
    let t = Fixture::new();
    t.canonical();
    let current = t.call("manuscript_status", json!({}));
    assert_eq!(current["sections"][0]["starred"], true);
    assert_eq!(current["can_confirm"], true);
    let raw = json!({"revision":{"base_source_sha256":current["hashes"]["source_sha256"],"sections":[{"section_id":"s","title":"Title","body":"Changed"}]}});
    let result = t.call("save_manuscript_revision", raw.clone());
    let m = &result["manuscript"];
    assert_eq!(m["sections"][0]["body"], "Changed");
    assert_eq!(m["can_confirm"], false);
    assert!(t.run("save_manuscript_revision", raw).is_err());
    let id = m["revision"]["revision_id"].as_str().unwrap();
    let restored = t.call(
        "restore_manuscript_revision",
        json!({"request":{"revision_id":id}}),
    );
    assert_eq!(restored["manuscript"]["hashes"], current["hashes"]);
    let backup = t
        .project
        .join("out/manuscript_revisions")
        .join(id)
        .join("before/out/final_paper/main.tex");
    fs::write(backup, "altered").unwrap();
    assert!(
        t.run(
            "restore_manuscript_revision",
            json!({"request":{"revision_id":id}})
        )
        .is_err()
    );
    assert!(
        t.run(
            "restore_manuscript_revision",
            json!({"request":{"revision_id":"../../other"}})
        )
        .is_err()
    );
}
#[test]
fn agent_cannot_claim_a_user_decision() {
    let t = Fixture::new();
    t.canonical();
    let m = t.call("manuscript_status", json!({}));
    let req = json!({"confirmation":{"source":"user","revision_id":m["revision"]["revision_id"],"hashes":m["hashes"]}});
    let pending = t.call("confirm_manuscript_revision", req.clone());
    assert_eq!(pending["status"], "needs_user_input");
    assert_eq!(t.call("confirm_manuscript_revision", req), pending);
    assert_eq!(
        t.call("manuscript_status", json!({}))["confirmed_current"],
        false
    );
    fs::write(t.project.join("out/final_paper/main.tex"), "changed").unwrap();
    assert_eq!(t.call("manuscript_status", json!({}))["available"], false);
}
#[test]
fn product_job_and_forged_issue_fail_closed() {
    let t = Fixture::new();
    t.write("integration_state.json",json!({"job_id":"legacy-one","schema_version":"1.3","stage":"blocked","blocked_from":"initialized",
      "issues":[{"issue_id":"resolve","status":"open","resume":{"token":"bound-token"},"allowed_actions":["answer"]}]}));
    let mut args = json!({"resolution":{"issue_id":"resolve","resume_token":"wrong","action":"answer","answer":"test"}});
    assert!(t.run("answer_user_input", args.clone()).is_err());
    args["resolution"]["resume_token"] = json!("bound-token");
    assert_eq!(
        t.call("answer_user_input", args)["status"],
        "needs_user_input"
    );
    t.write(
        "integration_job.json",
        json!({"job_id":"other","schema_version":"1.1","core_root":"core",
        "project_root":".","paper":{"output_dir":"out"},"figure":{"job_dir":"job"}}),
    );
    assert!(t.run("status", json!({})).is_err());
}

#[test]
fn web_approval_binds_the_exact_revision() {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpStream,
        process::Stdio,
        time::Duration,
    };
    let t = Fixture::new();
    t.canonical();
    let status = t.call("manuscript_status", json!({}));
    let request = json!({"confirmation":{"revision_id":status["revision"]["revision_id"],"hashes":status["hashes"]}});
    let pending = t.call("confirm_manuscript_revision", request.clone());
    let mut process = Command::new(BIN)
        .args(["web", "--profile-root"])
        .arg(&t.profile)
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
        .unwrap()
        .split_once("/#")
        .unwrap();
    let task = pending["task_id"].as_str().unwrap();
    let id = pending["decision_id"].as_str().unwrap();
    let payload=json!({"command_id":"test-web","expected_version":2,"payload":{"option_id":"approve","decision_id":id,
         "reason":"Local test fixture","confirmed_at":"2026-12-17T02:13:14Z"}}).to_string();
    let mut socket = TcpStream::connect(host).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    write!(socket,"POST /api/v1/tasks/{task}/decisions/{id}/resolution HTTP/1.1\r\nHost: {host}\r\nOrigin: http://{host}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{payload}",payload.len()).unwrap();
    let result = support::response(socket);
    let _ = process.kill();
    let _ = process.wait();
    let (reply, _) = result.unwrap();
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    let accepted = t.call("confirm_manuscript_revision", request);
    assert_eq!(accepted["manuscript"]["confirmed_current"], true);
    fs::write(t.project.join("visual.md"), "Changed").unwrap();
    assert_eq!(
        t.call("manuscript_status", json!({}))["confirmed_current"],
        false
    );
}
#[test]
fn profile_contract_and_local_receipt() {
    let t = Fixture::new();
    t.canonical();
    let mut p = json!({"schema_version":"1.0","target":{"name":"Sample","article_type":"Article","researched_at":"2026-01-01"},
        "sources":[{"id":"source","authority":"official","url":"https://example.org/","checked_at":"2026-01-01"}],
        "format":{"manuscript_formats":["tex"],"source_ids":["source"]},"five_part_preferences":{},
        "package_requirements":[{"id":"main","role":"main_manuscript","disposition":"required","condition_status":"applies","accepted_extensions":[".tex"],"reuse_policy":"revalidate","source_ids":["source"]}],
        "compliance":{"coverage":[],"rules":[{"id":"title-words","area":"title","metric":"word_count","scope":"title",
            "verification":"machine_verifiable","unit":"words","operator":"max","limit":10,
            "source_ids":["source"],"source_locator":"§1","remediation":"Shorten the title."}]}});
    for area in [
        "title",
        "abstract",
        "body",
        "figures",
        "tables",
        "references",
        "attachments",
        "required_sections",
        "required_materials",
    ] {
        p["compliance"]["coverage"].as_array_mut().unwrap().push(json!({
            "area":area,"source_ids":["source"],"source_locator":"§1",
            "status":if area=="title" {"known"} else {"not_applicable"},"note":"No additional limit."}));
    }
    for key in [
        "front_matter",
        "introduction",
        "methods_or_approach",
        "results_or_analysis",
        "discussion_and_conclusion",
    ] {
        p["five_part_preferences"][key] = json!({"preferred_moves":["text"],"avoid":[],"evidence_expectations":[],"source_ids":["source"]});
    }
    t.write("profile.json", p);
    let request =
        json!({"request":{"operation":"profile_check","inputs":{"profile":"profile.json"}}});
    let result = t.call("publication_cycle", request);
    assert_eq!(result["stage"], "target_profile_ready");
    let receipt = &result["context"]["publication_cycle"]["latest"];
    assert!(std::path::Path::new(receipt["result_file"].as_str().unwrap()).is_file());
    assert_eq!(
        receipt["result"]["signals"]["external_action_authorized"],
        false
    );
    assert!(
        t.run(
            "publication_cycle",
            json!({"request":{"operation":"submit"}})
        )
        .is_err()
    );
}

#[test]
fn figure_selection_is_bound_to_the_candidate_bytes() {
    let t = Fixture::new();
    t.write("out/lumathesis_config.json", json!({}));
    t.write("out/figure_requests.json",json!({"schema_version":"1.0","paper_id":"p","figures":[{
        "figure_id":"F1","figure_kind":"schematic","claim":"A chart for this example","caption":"First figure","decision":"create"}]}));
    let waiting = t.call("advance", json!({}));
    assert_eq!(waiting["stage"], "awaiting_candidates");
    for id in ["A", "B"] {
        for name in ["candidate", "authoring_report", "panel_manifest"] {
            t.write(
                &format!("figure/candidates/F1/{id}/{name}.json"),
                json!({"candidate":id}),
            );
        }
        fs::write(
            t.project
                .join(format!("figure/candidates/F1/{id}/figure.svg")),
            "<svg/>",
        )
        .unwrap();
    }
    let awaiting = t.call("advance", json!({}));
    assert_eq!(awaiting["stage"], "awaiting_review");
    let decision = json!({"decision":{"schema_version":"1.1","project_id":"p","review_scope":"all_figures","status":"confirmed",
       "figures":[{"figure_id":"F1","selected_candidate":"A","confirmed":true,"panel_decisions":[]}]}});
    let first = t.call("record_decision", decision.clone());
    assert_eq!(first["status"], "needs_user_input");
    fs::write(
        t.project.join("figure/candidates/F1/A/figure.svg"),
        "<svg>modified</svg>",
    )
    .unwrap();
    let second = t.call("record_decision", decision);
    assert_ne!(first["decision_id"], second["decision_id"]);
    assert!(
        !t.project
            .join("figure/review/review_decision.json")
            .exists()
    );
}

#[test]
fn absolute_legacy_directories_stay_under_the_project() {
    let f = Fixture::new();
    let root = f.project.canonicalize().unwrap();
    let path = root.to_str().unwrap();
    #[cfg(windows)]
    let path = path.strip_prefix(r"\\?\").unwrap_or(path);
    let base = std::path::Path::new(path);
    let mut definition: Value =
        serde_json::from_slice(&fs::read(root.join("integration_job.json")).unwrap()).unwrap();
    definition["paper"]["output_dir"] = json!(base.join("new-output"));
    definition["figure"]["job_dir"] = json!(base.join("drawings"));
    f.write("integration_job.json", definition.clone());
    assert_eq!(f.call("status", json!({}))["state"]["task_version"], 0);
    definition["paper"]["output_dir"] = json!(base.parent().unwrap().join("adjacent"));
    f.write("integration_job.json", definition);
    assert!(f.run("status", json!({})).is_err());
}

#[test]
fn historical_handoff_metadata_is_read_without_rewriting_user_files() {
    let f = Fixture::new();
    let file = ["paper", "spine", "config.json"].join("_");
    let previous = ["paper", "spine"].concat();
    let job = json!({"job_id":"legacy-one","schema_version":"1.0","project_root":".",
        "paper":{"output_dir":"out","required_artifacts":[file]},"figure":{"job_dir":"figure"}});
    f.write("integration_job.json", job.clone());
    f.write(&format!("out/{file}"), json!({"tier":"flash"}));
    let state = json!({"job_id":"legacy-one","stage":"initialized",
        "events":[{"type":format!("{previous}.configuration.saved")}],"context":{}});
    f.write("integration_state.json", state.clone());
    let body = json!({"contract_type":format!("{previous}.figure.body")});
    f.write("out/figure_body_contract.json", body.clone());
    let result = f.call("status", json!({}));
    assert_eq!(
        result["body_contract"]["contract_type"],
        "lumathesis.figure.body"
    );
    assert_eq!(result["configuration"]["using_previous_config"], true);
    assert_eq!(result["configuration"]["values"]["tier"], "flash");
    assert_eq!(
        result["state"]["events"][0]["type"],
        "lumathesis.configuration.saved"
    );
    assert!(!result.to_string().contains(&file));
    for (path, source) in [
        ("integration_job.json", job),
        ("integration_state.json", state),
        ("out/figure_body_contract.json", body),
    ] {
        assert_eq!(
            fs::read_to_string(f.project.join(path)).unwrap(),
            source.to_string()
        );
    }
}

#[test]
fn v11_job_hash_cannot_be_bypassed_by_the_new_state_key() {
    let f = Fixture::new();
    let previous = ["quill", "trace"].concat();
    let old_key = format!("{previous}_job_hash");
    let config = format!("{previous}_config.json");
    let mut job = json!({"job_id":"legacy-one","schema_version":"1.0","project_root":".",
       "paper":{"output_dir":"out","required_artifacts":[config]},"figure":{"job_dir":"figure"}});
    f.write("integration_job.json", job.clone());
    f.write(&format!("out/{config}"), json!({"tier":"flash"}));
    let saved = f.call(
        "save_configuration",
        json!({"expected_version":0,"configuration":{
        "workflow":"rewrite_existing","scene":"journal","target_name":"Journal"}}),
    );
    let mut state = saved["state"].clone();
    let hash = state
        .as_object_mut()
        .unwrap()
        .remove("lumathesis_job_hash")
        .unwrap();
    state[&old_key] = hash.clone();
    state["events"][0]["type"] = json!(format!("{previous}.configuration.saved"));
    f.write("integration_state.json", state.clone());
    fs::remove_file(f.project.join("out/lumathesis_config.json")).unwrap();
    let report = f.call("status", json!({}));
    assert_eq!(report["configuration"]["using_previous_config"], true);
    assert_eq!(report["state"]["lumathesis_job_hash"], hash);
    assert_eq!(
        report["state"]["events"][0]["type"],
        "lumathesis.configuration.saved"
    );
    assert!(report["state"].get(&old_key).is_none());
    assert_eq!(
        fs::read_to_string(f.project.join("integration_state.json")).unwrap(),
        state.to_string()
    );
    state["lumathesis_job_hash"] = hash.clone();
    state[&old_key] = json!("forged");
    f.write("integration_state.json", state.clone());
    assert!(
        f.run("status", json!({}))
            .unwrap_err()
            .contains("job changed")
    );
    state[&old_key] = hash;
    state.as_object_mut().unwrap().remove("lumathesis_job_hash");
    f.write("integration_state.json", state);
    job["paper"]["required_artifacts"][0] = json!("lumathesis_config.json");
    f.write("integration_job.json", job);
    assert!(
        f.run("status", json!({}))
            .unwrap_err()
            .contains("job changed")
    );
}
