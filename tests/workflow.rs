use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, io::Read, path::Path, process::Command};
use tempfile::tempdir;

fn cli(dir: &Path, args: &[&str], code: i32) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_lumathesis"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(code),
        "{args:?}: {} {}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    String::from_utf8(out.stdout).unwrap()
}
fn write(dir: &Path, name: &str, obj: &Value) {
    fs::write(dir.join(name), obj.to_string()).unwrap();
}
#[test]
fn task_rejects_stale_writes_and_modified_files() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let init = ["init", "paper", "--title", "测试"];
    cli(root, &init, 0);
    cli(root, &init, 2);
    fs::write(root.join("paper/draft.md"), "published bytes").unwrap();
    let record = [
        "record",
        "paper",
        "--stage",
        "followwriting",
        "--note",
        "new",
        "--version",
        "1",
        "draft.md",
    ];
    cli(root, &record, 0);
    cli(root, &record, 2);
    cli(
        root,
        &["wait", "paper", "--after", "1", "--timeout", "0"],
        0,
    );
    cli(
        root,
        &["wait", "paper", "--after", "2", "--timeout", "0"],
        1,
    );
    let zip = ["deliver", "paper", "--output", "archive.zip"];
    cli(root, &zip, 0);
    cli(root, &zip, 2);
    let mut z = zip::ZipArchive::new(fs::File::open(root.join("archive.zip")).unwrap()).unwrap();
    assert_eq!(z.len(), 2);
    let mut text = String::new();
    z.by_name("draft.md")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    assert_eq!(text, "published bytes");
    fs::write(root.join("paper/draft.md"), "modified").unwrap();
    assert!(cli(root, &["status", "paper"], 1).contains("draft.md"));
    cli(root, &["deliver", "paper", "--output", "other.zip"], 2);
    assert!(!root.join("other.zip").exists());
}
#[test]
fn previous_workspace_keeps_its_id_history_and_original_state_file() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let project = root.join("paper");
    let state = project.join(".lumathesis");
    let previous = project.join(format!(".{}", ["quill", "trace"].concat()));
    let init = ["init", "paper", "--title", "证据 2025"];
    let task: Value = serde_json::from_str(&cli(root, &init, 0)).unwrap();
    fs::rename(&state, &previous).unwrap();
    let old_file = previous.join("task.json");
    let original = fs::read(&old_file).unwrap();
    cli(root, &init, 2);
    cli(root, &["status", "paper"], 0);
    assert_eq!(fs::read(&old_file).unwrap(), original);
    assert!(!state.exists());
    fs::write(project.join("draft.md"), "Old article").unwrap();
    let record = [
        "record",
        "paper",
        "--stage",
        "study",
        "--note",
        "续写",
        "--version",
        "1",
        "draft.md",
    ];
    cli(root, &record, 0);
    cli(root, &record, 2);
    let latest: Value = serde_json::from_str(&cli(
        root,
        &["wait", "paper", "--after", "1", "--timeout", "0"],
        0,
    ))
    .unwrap();
    assert_eq!(latest["task_id"], task["task_id"]);
    assert_eq!(latest["history"][0], task["history"][0]);
    assert_eq!(latest["title"], "证据 2025");
    assert_eq!(latest["task_version"], 2);
    assert!(!state.exists());
    cli(root, &["deliver", "paper", "--output", "out.zip"], 0);
    let mut zip = zip::ZipArchive::new(fs::File::open(root.join("out.zip")).unwrap()).unwrap();
    let manifest: Value =
        serde_json::from_reader(zip.by_name("lumathesis-manifest.json").unwrap()).unwrap();
    assert_eq!(manifest["task_id"], task["task_id"]);
    assert_eq!(manifest["files"], latest["artifacts"]);
    let updated = fs::read(&old_file).unwrap();
    fs::create_dir(&state).unwrap();
    fs::write(state.join("task.json"), &original).unwrap();
    cli(root, &["status", "paper"], 2);
    cli(root, &record, 2);
    assert_eq!(fs::read(&old_file).unwrap(), updated);
    assert_eq!(fs::read(state.join("task.json")).unwrap(), original);
}

#[cfg(unix)]
#[test]
fn previous_workspace_never_follows_a_state_or_lock_link() {
    use std::os::unix::fs::symlink;
    let temp = tempdir().unwrap();
    let root = temp.path();
    let project = root.join("paper");
    let previous = project.join(format!(".{}", ["quill", "trace"].concat()));
    let init = ["init", "paper", "--title", "Old workspace"];
    cli(root, &init, 0);
    let state = project.join(".lumathesis");
    let saved = root.join("saved");
    fs::rename(state, &saved).unwrap();
    symlink(&saved, &previous).unwrap();
    cli(root, &["status", "paper"], 2);
    cli(root, &init, 2);
    fs::remove_file(&previous).unwrap();
    fs::create_dir(&previous).unwrap();
    symlink(saved.join("task.json"), previous.join("task.json")).unwrap();
    cli(root, &["status", "paper"], 2);
    cli(root, &init, 2);
    fs::remove_file(previous.join("task.json")).unwrap();
    fs::copy(saved.join("task.json"), previous.join("task.json")).unwrap();
    symlink(saved.join("lock"), previous.join("lock")).unwrap();
    cli(
        root,
        &["record", "paper", "--stage", "study", "--note", "No edit"],
        2,
    );
    assert_eq!(
        fs::read(saved.join("task.json")).unwrap(),
        fs::read(previous.join("task.json")).unwrap()
    );
}

#[test]
fn never_package_outside_files() {
    let temp = tempdir().unwrap();
    let d = temp.path();
    cli(d, &["init", "p", "--title", "local"], 0);
    fs::write(d.join("private.txt"), "private").unwrap();
    let record = |name| {
        cli(
            d,
            &["record", "p", "--stage", "review", "--note", "scan", name],
            2,
        );
    };
    record("../private.txt");
    record(".lumathesis/task.json");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(d.join("private.txt"), d.join("p/link")).unwrap();
        record("link");
    }
}
#[test]
fn strict_contract_binds_reviewers_costs_and_claims() {
    let temp = tempdir().unwrap();
    let dir = temp.path();
    let text = "Study sample sizes were fixed.";
    let hash = format!("{:x}", Sha256::digest(text.as_bytes()));
    fs::write(dir.join("paper.md"), text).unwrap();
    let roles = ["methods", "contribution", "clarity"];
    let mut c = json!({"schema_version":"1.0","review_id":"r","policy":"strict","literature_scope":"open_literature","manuscript":{"path":"paper.md","sha256":hash},
        "tool_receipts":roles.map(|r|json!({"receipt_id":r,"status":"completed","action":"manuscript_read","target_locator":"line 1","usage":{"input_tokens":100,"wall_seconds":2.5}})),
        "reviewers":roles.map(|r|json!({"receipt_id":r,"role":r,"persona_id":r,"reviewer_id":r,"independent_pass":true})),
        "findings":[{"finding_id":"f","reviewer_id":"methods","criterion":"methods","severity":"MAJOR","summary":"Clarify units","recommendation":"Name the units","confidence":0.9,"disposition":"resolved","paper_evidence":[{"kind":"quote","source_sha256":hash,"locator":"line 1","quote":text}],"tool_receipt_ids":["methods"]}],
        "synthesis":{"status":"PASS","blocker_finding_ids":[]}});
    let check = |v: &Value, code| {
        write(dir, "review.json", v);
        serde_json::from_str::<Value>(&cli(
            dir,
            &[
                "evidence-grounded-review",
                "validate",
                "review.json",
                "--manuscript",
                "paper.md",
                "--json",
            ],
            code,
        ))
        .unwrap()
    };
    let result = check(&c, 0);
    assert_eq!(result["input_tokens"], 300);
    assert_eq!(result["wall_seconds"], 7.5);
    c["findings"][0]["criterion"] = json!("novelty");
    check(&c, 1);
    c["findings"][0]["external_evidence"] = json!([{"status":"provider_failure","query":"paper","provider":"Crossref","error":"timeout"}]);
    check(&c, 1);
    c["findings"][0]["criterion"] = json!("methods");
    c["findings"][0]["disposition"] = json!("open");
    check(&c, 1);
    c["findings"][0]["disposition"] = json!("resolved");
    fs::write(dir.join("paper.md"), "amended").unwrap();
    check(&c, 1);
}
#[test]
fn calibration_counts_unique_papers() {
    let temp = tempdir().unwrap();
    let d = temp.path();
    write(
        d,
        "ai.json",
        &json!({"review_id":"p1","findings":[{"finding_id":"1","summary":"Study group"}]}),
    );
    write(
        d,
        "human.json",
        &json!({"findings":[{"finding_id":"H","matching_ai_ids":["1"]},{"finding_id":"H2","criterion":"baseline","expected_persona":"baseline_scout"}]}),
    );
    cli(
        d,
        &[
            "evidence-grounded-review",
            "calibrate",
            "ai.json",
            "human.json",
            "--output",
            "delta.json",
        ],
        0,
    );
    let mut delta: Value =
        serde_json::from_str(&fs::read_to_string(d.join("delta.json")).unwrap()).unwrap();
    assert_eq!(delta["metrics"]["n_hits"], 1);
    delta["paper_id"] = json!("p2");
    write(d, "delta2.json", &delta);
    cli(
        d,
        &[
            "evidence-grounded-review",
            "aggregate",
            "delta.json",
            "delta2.json",
            "delta2.json",
            "--output",
            "report.json",
        ],
        0,
    );
    let report: Value =
        serde_json::from_str(&fs::read_to_string(d.join("report.json")).unwrap()).unwrap();
    assert_eq!(report["recommendations"][0]["support"], 2);
}
#[test]
fn install_rollback_and_modified_files() {
    let temp = tempdir().unwrap();
    let d = temp.path();
    let skill = |op, code| {
        cli(d, &["skills", op, "host"], code);
    };
    skill("install", 0);
    skill("install", 2);
    skill("verify", 0);
    skill("update", 0);
    skill("rollback", 0);
    skill("uninstall", 0);
    assert!(!d.join("host/lumathesis").exists());
    skill("rollback", 0);
    let file = d.join("host/lumathesis/SKILL.md");
    fs::write(&file, "manual edits").unwrap();
    skill("verify", 2);
    skill("uninstall", 2);
    skill("update", 2);
    assert_eq!(fs::read_to_string(file).unwrap(), "manual edits");
}
#[test]
fn revision_flags_changed_numbers_and_untraceable_passages() {
    let temp = tempdir().unwrap();
    let d = temp.path();
    for (file, text) in [
        ("a", "12 rows"),
        ("b", "12 examples"),
        ("guide", "Sample"),
        ("data", "n=12"),
    ] {
        fs::write(d.join(file), text).unwrap();
    }
    let mut rows = json!([{"original":"12 rows","revised":"12 examples","reference":"guide","exemplar":"Sample","source":"data","evidence":"n=12"}]);
    let check = |r: &Value, code| {
        write(d, "anchors.json", r);
        cli(
            d,
            &["followwriting", "a", "b", "--anchors", "anchors.json"],
            code,
        );
    };
    check(&rows, 0);
    fs::write(d.join("b"), "15 examples").unwrap();
    check(&rows, 2);
    rows[0]["revised"] = json!("15 examples");
    check(&rows, 1);
}
#[test]
fn artifact_policy_and_pdf_consistency() {
    let temp = tempdir().unwrap();
    let d = temp.path();
    write(
        d,
        "lumathesis_config.json",
        &json!({"workflow":"build_from_materials","scene":"journal","word_output":false}),
    );
    fs::create_dir(d.join("final_paper")).unwrap();
    fs::write(d.join("final_paper/main.pdf"), "one").unwrap();
    fs::write(d.join("final_paper/paper.pdf"), "two").unwrap();
    let out = cli(d, &["artifact-check", ".", "--json", "--write"], 1);
    assert!(
        out.contains("stale paper.pdf")
            && out.contains("results_validation.md")
            && out.contains("source_inventory.md")
    );
    assert!(d.join("artifact_check.md").exists());
}
