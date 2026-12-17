//! The task-scoped tools use the same dispatcher as stdio MCP.
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

fn invoke(home: &Path, op: &str, args: Value) -> Result<Value, String> {
    let out = Command::new(env!("CARGO_BIN_EXE_quilltrace"))
        .args(["host", "--profile-root"])
        .arg(home)
        .arg(format!("paperspine_{op}"))
        .arg("--arguments")
        .arg(args.to_string())
        .output()
        .unwrap();
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    Ok(serde_json::from_slice(&out.stdout).unwrap())
}

#[test]
fn versioned_drawing_and_read_only_rank_and_audit() {
    let temp = tempfile::tempdir().unwrap();
    let call = |op: &str, args: Value| invoke(temp.path(), op, args);
    let t = call(
        "open_task",
        json!({"request":{"task_id":"draft","command_id":"new","expected_version":0,
        "payload":{"mode":"open","title":"Evidence"}}}),
    )
    .unwrap();
    let root = Path::new(t["workspace_root"].as_str().unwrap());
    fs::write(
        root.join("paper/pairs.csv"),
        "split,baseline,treatment\nA,10,12\nB,17,18\nC,14,15\n",
    )
    .unwrap();
    let job = json!({"request":{"task_id":"draft","command_id":"draw","expected_version":1,
        "payload":{"job_id":"plot","config":{"project_id":"draft","candidate_count":2,
            "review_mode":"manual","figures":[{"figure_id":"F1","figure_kind":"data",
            "source_data":["paper/pairs.csv"],"x":"split","y":["baseline","treatment"],"title":"Split comparison"}]}}}});
    let mut stale = job.clone();
    stale["request"]["expected_version"] = json!(2);
    assert!(
        call("generate_figures", stale)
            .unwrap_err()
            .contains("version_conflict")
    );
    assert!(!root.join("paper/figure-candidates").exists());
    let t = call("generate_figures", job.clone()).unwrap();
    assert_eq!(t["task_version"], 2);
    assert_eq!(t["last_figure_job"]["figure_count"], 1);
    assert_eq!(t["last_figure_job"]["quality_approval"], false);
    assert!(
        root.join(t["last_figure_job"]["report"].as_str().unwrap())
            .is_file()
    );
    assert_eq!(call("generate_figures", job).unwrap()["task_version"], 2);
    let rank = call("rank_figures", json!({"task_id":"draft","job_id":"plot"})).unwrap();
    assert_eq!(rank["candidates"].as_array().unwrap().len(), 2);
    assert_eq!(rank["all_candidates_passed"], true, "{rank}");
    assert_eq!(rank["decision"], "manual_review_required");
    assert!(
        call(
            "rank_figures",
            json!({"task_id":"draft","job_id":"../plot"})
        )
        .is_err()
    );
    fs::write(
        root.join("paper/main.tex"),
        r"\documentclass{article}\begin{document}Test.\end{document}",
    )
    .unwrap();
    fs::write(root.join("paper/profile.json"), "{}").unwrap();
    let mut audit =
        json!({"task_id":"draft","profile":"paper/profile.json","manuscript":"paper/main.tex"});
    let report = call("audit_journal", audit.clone()).unwrap();
    assert_eq!(report["status"], "BLOCKED");
    audit["profile"] = json!("paper/../paper/profile.json");
    assert!(call("audit_journal", audit).is_err());
    let final_task = call("get_task", json!({"task_id":"draft"})).unwrap();
    assert_eq!(final_task["task_version"], 2);
    assert_eq!(final_task["events"][1]["event_type"], "figures.generated");
    assert_eq!(final_task["external_action_authorized"], false);
}
