//! Real CLI and legacy host workflows. All files stay under an isolated project root.
use serde_json::{Value as V, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
const BIN: &str = env!("CARGO_BIN_EXE_quilltrace");

fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .arg("figmirror")
        .args(args)
        .arg("--root")
        .arg(root)
        .output()
        .unwrap()
}
fn ok(out: Output) -> V {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
fn write(path: impl AsRef<Path>, value: &V) {
    fs::write(path, value.to_string()).unwrap();
}
fn read(path: impl AsRef<Path>) -> V {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn data_schematics_and_real_exports_are_rechecked() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(
        root.join("data.tsv"),
        "group\tbefore\tafter\nA & B\t-1.2\t0.6\nC\t0.2\t-0.9\n",
    )
    .unwrap();
    write(
        root.join("steps.json"),
        &json!({"steps":["Raw data","Model","Evaluation"]}),
    );
    let cfg = json!({"project_id":"demo","candidate_count":3,"figures":[
        {"figure_id":"plot","figure_kind":"data","source_data":["data.tsv"],"x":"group","y":["before","after"],"title":"Before < after","final_size_context":{"physical_width_mm":170,"render_dpi":96}},
        {"figure_id":"flow","figure_kind":"schematic","source_data":["steps.json"],"final_size_context":{"physical_width_mm":170,"render_dpi":96}}]});
    write(root.join("config.json"), &cfg);
    let result = ok(run(root, &["generate", "figs", "--config", "config.json"]));
    assert_eq!(result["figure_count"], 2);
    assert_eq!(result["all_candidates_passed"], true, "{result}");
    assert_eq!(result["decision"], "manual_review_required");
    assert_eq!(result["quality_approval"], false);
    assert_eq!(read(root.join("figs/review/review-data.json")), result);
    for fig in result["figures"].as_array().unwrap() {
        assert_eq!(fig["ranking"].as_array().unwrap().len(), 3);
        for item in fig["candidates"].as_array().unwrap() {
            let base = root.join("figs").join(item["directory"].as_str().unwrap());
            let svg = fs::read_to_string(base.join("figure.svg")).unwrap();
            assert!(svg.contains("<text"));
            if fig["figure_id"] == "plot" {
                assert!(svg.contains("A &amp; B") && svg.contains("Before &lt; after"));
                assert_eq!(svg.matches("data-observation=").count(), 4);
                assert!(svg.contains("data-value=\"-1.2\""));
            } else {
                assert_eq!(item["svg_audit"]["connector_count"], 2);
            }
            assert!(
                fs::read(base.join("figure.pdf"))
                    .unwrap()
                    .starts_with(b"%PDF-")
            );
            let png = resvg::tiny_skia::Pixmap::load_png(base.join("figure.png")).unwrap();
            assert_eq!(png.width(), 643);
            assert!(png.pixels().iter().any(|px| px.red() < 100));
            assert_eq!(item["weighted_scores"].as_object().unwrap().len(), 8);
            assert_eq!(item["layout_audit"]["metrics"]["overlaps"], 0);
            assert_eq!(item["layout_audit"]["metrics"]["outside_canvas"], 0);
        }
    }
    assert_eq!(ok(run(root, &["check", "figs"])), result);
    let file = root.join("figs/candidates/plot/A/figure.pdf");
    fs::write(&file, b"changed").unwrap();
    let changed = run(root, &["check", "figs"]);
    assert_eq!(changed.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&changed.stdout).contains("figure.pdf hash mismatch"));
    assert_eq!(read(root.join("figs/ranking.json")), result);
    let reranked = ok(run(root, &["generate", "figs"]));
    assert_eq!(reranked["all_candidates_passed"], false);
    assert_eq!(fs::read(file).unwrap(), b"changed");
    fs::write(root.join("steps.json"), "{}").unwrap();
    let stale = ok(run(root, &["rank", "figs"]));
    assert!(
        stale["figures"][1]["ranking"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn conservative_auto_selection_judge_margin_publication_and_reference_guard() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(
        root.join("data.csv"),
        include_bytes!("../examples/pairs.csv"),
    )
    .unwrap();
    let mut config = json!({"candidate_count":2,"review_mode":"auto","auto_accept":{"minimum_score":0,"minimum_margin":0},
        "figures":[{"figure_id":"F1","figure_kind":"data","source_data":["data.csv"],"final_size_context":{"physical_width_mm":170,"render_dpi":96}}]});
    write(root.join("request.json"), &config);
    let first = ok(run(root, &["generate", "fig", "--config", "request.json"]));
    assert!(first["selected_candidate"].is_null());
    let base = root.join("fig/candidates/F1/A");
    let hash = first["candidates"][0]["exports_sha256"]["figure.png"].clone();
    write(
        base.join("visual_judge.json"),
        &json!({"reviewer":"test-fixture","png_sha256":hash,"status":"PASS"}),
    );
    let ranked = ok(run(root, &["rank", "fig"]));
    assert_eq!(ranked["selected_candidate"], "A", "{ranked}");
    assert_eq!(ranked["quality_approval"], false);
    let path = root.join("fig/figmirror.config.json");
    config["auto_accept"]["minimum_margin"] = json!(100);
    config["auto_accept"]["require_visual_judge"] = json!(false);
    write(&path, &config);
    let close = ok(run(root, &["rank", "fig"]));
    assert!(close["selected_candidate"].is_null());
    assert!(close["reason"].as_str().unwrap().contains("close"));
    config["quality_profile"] = json!("publication");
    write(&path, &config);
    let strict = ok(run(root, &["rank", "fig"]));
    assert!(strict["ranking"].as_array().unwrap().is_empty());
    assert!(strict.to_string().contains("complexity_audit"));
    config["quality_profile"] = json!("prototype");
    config["figures"][0]["reference_assets"] = json!(["fig/candidates/F1/A/figure.png"]);
    write(root.join("request2.json"), &config);
    let guarded = ok(run(
        root,
        &["generate", "next", "--config", "request2.json"],
    ));
    assert_eq!(
        guarded["candidates"][0]["layout_audit"]["metrics"]["reference_similarity"],
        100.0
    );
    assert!(
        guarded["candidates"][0]["failures"]
            .to_string()
            .contains("similarity")
    );
}

#[test]
fn untrusted_sources_and_invalid_data_do_not_create_fabricated_figures() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    for csv in ["k,y\na,1\na,2\n", "k,y\na,NaN\nb,2\n", "k,y\na,1\nb,\n"] {
        fs::write(root.join("data.csv"), csv).unwrap();
        assert!(
            !run(root, &["generate", "job", "--data", "data.csv"])
                .status
                .success()
        );
        assert!(!root.join("job/candidates/F1").exists());
    }
    fs::write(root.join("data.csv"), "k,y\na,1\nb,2\n").unwrap();
    assert!(
        !run(root, &["generate", "job", "--data", "../data.csv"])
            .status
            .success()
    );
    assert!(
        !run(
            root,
            &["generate", "job", "--data", "data.csv", "--id", "NUL"]
        )
        .status
        .success()
    );
    assert!(
        !run(
            root,
            &["generate", "job", "--data", "data.csv", "--id", "../bad"]
        )
        .status
        .success()
    );
    fs::write(
        root.join("ref.svg"),
        r#"<svg viewBox="0 0 40 40"><script/></svg>"#,
    )
    .unwrap();
    write(
        root.join("unsafe.json"),
        &json!({"figure_id":"flow","figure_kind":"schematic","steps":["a","b"],"reference_assets":["ref.svg"]}),
    );
    assert!(
        !run(root, &["generate", "job", "--config", "unsafe.json"])
            .status
            .success()
    );
    assert!(!root.join("job/candidates/flow").exists());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root, root.join("link")).unwrap();
        assert!(
            !run(root, &["generate", "link/job", "--data", "data.csv"])
                .status
                .success()
        );
    }
}

#[test]
fn legacy_generation_uses_web_approval_and_rejects_source_drift() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("job");
    fs::create_dir_all(root.join("out")).unwrap();
    let host = |name: &str, mut p: V| {
        p["job_path"] = json!("integration_job.json");
        Command::new(BIN)
            .args(["host", "--profile-root"])
            .arg(tmp.path().join("profile"))
            .arg("--legacy-root")
            .arg(&root)
            .arg(format!("paperspine5_{name}"))
            .arg("--arguments")
            .arg(p.to_string())
            .output()
            .unwrap()
    };
    write(
        root.join("integration_job.json"),
        &json!({"job_id":"draw","schema_version":"1.0","project_root":".",
        "paper":{"output_dir":"out","required_artifacts":["paper_spine_config.json"]},
        "figure":{"job_dir":"figs","preferred_format":"pdf"}}),
    );
    write(root.join("out/paper_spine_config.json"), &json!({}));
    write(
        root.join("out/figure_requests.json"),
        &json!({"schema_version":"1.0","paper_id":"project","figures":[{
        "figure_id":"F1","figure_kind":"data","decision":"create","source_data":["data.csv"],
        "claim":"Compare the score for each split.","caption":"Comparison by split"}]}),
    );
    fs::write(
        root.join("data.csv"),
        include_bytes!("../examples/pairs.csv"),
    )
    .unwrap();
    let state = ok(host("advance", json!({})));
    assert_eq!(state["stage"], "awaiting_review", "{state}");
    assert!(state["context"]["figmirror"]["generated"]["F1/A"].is_string());
    assert_eq!(
        ok(host("status", json!({})))["review"]["all_candidates_passed"],
        true
    );
    let decision = json!({"decision":{"schema_version":"1.1","project_id":"project","review_scope":"all_figures","status":"confirmed",
        "figures":[{"figure_id":"F1","selected_candidate":"A","confirmed":true,"panel_decisions":[]}]}});
    let ask = ok(host("record_decision", decision.clone()));
    assert_eq!(ask["status"], "needs_user_input");
    assert!(!root.join("out/final_paper/figures/F1.pdf").exists());
    fs::write(root.join("data.csv"), "changed").unwrap();
    let obsolete = host("record_decision", decision);
    assert!(!obsolete.status.success());
    assert!(String::from_utf8_lossy(&obsolete.stderr).contains("source file changed"));
    assert!(!root.join("figs/review/review_decision.json").exists());
}
