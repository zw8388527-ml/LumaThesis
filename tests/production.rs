//! The task-scoped tools use the same dispatcher as stdio MCP.
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

fn invoke(home: &Path, op: &str, args: Value) -> Result<Value, String> {
    let out = Command::new(env!("CARGO_BIN_EXE_lumathesis"))
        .args(["host", "--profile-root"])
        .arg(home)
        .arg(format!("lumathesis_{op}"))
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

#[test]
fn journal_formatting_is_scoped_versioned_and_rechecks_its_receipt() {
    let temp = tempfile::tempdir().unwrap();
    let call = |op: &str, args: Value| invoke(temp.path(), op, args);
    let task=call("open_task",json!({"task_id":"layout","command_id":"start","expected_version":0,"payload":{"mode":"open","title":"Pilot"}})).unwrap();
    let dir = Path::new(task["workspace_root"].as_str().unwrap());
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/journal");
    for file in ["pilot.tex", "refs.bib", "ieee.json", "ieee.in"] {
        fs::copy(base.join(file), dir.join("paper").join(file)).unwrap();
    }
    let job = json!({"request":{"task_id":"layout","expected_version":1,"command_id":"format","payload":{
        "job_id":"draft","layout":"paper/ieee.json","manuscript":"paper/pilot.tex"}}});
    for (key, bad) in [
        ("layout", "../ieee.json"),
        ("job_id", "../draft"),
        ("manuscript", "paper/../../pilot.tex"),
    ] {
        let mut q = job.clone();
        q["request"]["payload"][key] = json!(bad);
        assert!(call("layout_journal", q).is_err());
    }
    let t = call("layout_journal", job.clone()).unwrap();
    let result = &t["last_journal_layout"];
    assert_eq!(result["submission_ready"], false);
    assert_eq!(call("layout_journal", job).unwrap()["task_version"], 2);
    let check = json!({"task_id":"layout","layout":result["layout"],"manuscript":result["manuscript"],"receipt":result["receipt"]});
    let valid = call("check_journal_layout", check.clone()).unwrap();
    assert_eq!(valid["status"], "PASS");
    let output = dir.join(result["manuscript"].as_str().unwrap());
    let changed = fs::read_to_string(&output).unwrap() + "\n% edit\n";
    fs::write(output, changed).unwrap();
    let stale = call("check_journal_layout", check).unwrap();
    assert_eq!(stale["status"], "BLOCKED");
    assert_eq!(stale["task_version"], 2);
    assert_eq!(
        fs::read(dir.join("paper/pilot.tex")).unwrap(),
        fs::read(base.join("pilot.tex")).unwrap()
    );
}
