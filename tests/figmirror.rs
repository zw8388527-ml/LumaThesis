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

fn demo(root: &Path) -> V {
    fs::create_dir_all(root.join("examples")).unwrap();
    fs::write(
        root.join("examples/pairs.csv"),
        include_bytes!("../examples/pairs.csv"),
    )
    .unwrap();
    let mut cfg: V = serde_json::from_str(include_str!("../examples/multipanel.json")).unwrap();
    cfg["figures"][0]["final_size_context"] = json!({"physical_width_mm":170,"render_dpi":96});
    cfg
}

#[test]
fn documented_grid_has_a_verified_graph_and_three_chart_variants() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let cfg = demo(root);
    write(root.join("job.json"), &cfg);
    let report = ok(run(root, &["generate", "out", "--config", "job.json"]));
    assert_eq!(report["all_candidates_passed"], true, "{report}");
    assert_eq!(report["ranking"].as_array().unwrap().len(), 3);
    assert_eq!(report["quality_approval"], false);
    for (i, c) in report["candidates"].as_array().unwrap().iter().enumerate() {
        assert_eq!(c["svg_audit"]["connector_count"], 5);
        assert_eq!(c["panel_count"], 3);
        assert_eq!(c["layout_audit"]["metrics"]["failed_panels"], 0);
        let base = root.join("out").join(c["directory"].as_str().unwrap());
        let svg = fs::read_to_string(base.join("figure.svg")).unwrap();
        assert!(svg.contains("id=\"panel-design\"") && svg.contains("(c)</text>"));
        assert!(svg.contains("data-source=\"p-design-node-baseline\""));
        assert!(svg.contains("data-target=\"p-design-node-pair\""));
        let m = read(base.join("panel_manifest.json"));
        assert_eq!(m["panels"][0]["bbox"][2], 920.0);
        assert_eq!(m["panels"][0]["marks_checked"], 10);
        assert_eq!(m["panels"][1]["marks_checked"], 12);
        assert_eq!(m["panels"][1]["chart"], ["bar", "dot", "heatmap"][i]);
        assert_eq!(m["panels"][2]["chart"], "scatter");
        assert_eq!(m["panels"][2]["binding"]["file"], "examples/pairs.csv");
        for panel in m["panels"].as_array().unwrap() {
            let path = |k: &str| base.join(panel["exports"][k].as_str().unwrap());
            let single = fs::read_to_string(path("svg")).unwrap();
            assert_eq!(single.matches("<g id=\"panel-").count(), 1);
            assert!(fs::read(path("pdf")).unwrap().starts_with(b"%PDF-"));
            let png = resvg::tiny_skia::Pixmap::load_png(path("png")).unwrap();
            assert!(png.width() > 100 && png.pixels().iter().any(|v| v.red() < 80));
            assert_eq!(panel["status"], "PASS");
        }
    }
    let changed = "out/candidates/F1/B/panels/relation.png";
    fs::write(root.join(changed), b"replacement").unwrap();
    let status = run(root, &["check", "out"]);
    assert_eq!(status.status.code(), Some(1));
    let fresh: V = serde_json::from_slice(&status.stdout).unwrap();
    assert!(
        fresh["candidates"][1]["failures"]
            .to_string()
            .contains("panels/relation.png hash mismatch")
    );
    assert!(!fresh["ranking"].as_array().unwrap().contains(&json!("B")));
    assert_eq!(read(root.join("out/ranking.json")), report);
}

#[test]
fn free_coordinates_and_spans_bind_separate_sources() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("time.csv"), "day,temp\n1,1.1\n3,-0.9\n12,0.2\n").unwrap();
    fs::write(
        root.join("cloud.tsv"),
        "distance\tdepth\n1\t-0.8\n1\t-0.6\n2\t0.2\n",
    )
    .unwrap();
    write(
        root.join("graph.json"),
        &json!({
            "nodes":[{"id":"start","label":"Signal","shape":"ellipse","bbox":[0.05,0.25,0.32,0.44]},
                {"id":"gate","label":"Gate","shape":"diamond","bbox":[0.65,0.25,0.32,0.44]}],
            "edges":[{"source":"start","target":"gate"},{"source":"gate","target":"start","via":[[0.8,0.94],[0.21,0.94]]}]
        }),
    );
    let free = json!({"figure_id":"free","figure_kind":"data","layout":{"mode":"free","height":650},
    "final_size_context":{"physical_width_mm":170,"render_dpi":96},"panels":[
      {"panel_id":"profile","chart":"line","source_data":["time.csv"],"bbox":[0,0,0.48,1]},
      {"panel_id":"cloud","chart":"scatter","source_data":["cloud.tsv"],"bbox":[0.51,0,0.49,0.50]},
      {"panel_id":"graph","label":"III","chart":"schematic","source_data":["graph.json"],"bbox":[0.53,0.54,0.47,0.46]}
    ]});
    let mut grid = free.clone();
    grid["figure_id"] = json!("span");
    grid["layout"] = json!({"mode":"grid","height":650,"columns":2,"rows":[1,1]});
    for (i, cell) in [
        json!({"row":0,"column":0,"row_span":2}),
        json!([0, 1, 1, 1]),
        json!([1, 1, 1, 1]),
    ]
    .into_iter()
    .enumerate()
    {
        let panel = &mut grid["panels"][i];
        panel.as_object_mut().unwrap().remove("bbox");
        panel["grid"] = cell;
    }
    write(root.join("batch.json"), &json!({"figures":[free,grid]}));
    let initial = ok(run(root, &["generate", "draw", "--config", "batch.json"]));
    assert_eq!(initial["all_candidates_passed"], true, "{initial}");
    for id in ["free", "span"] {
        let base = root.join(format!("draw/candidates/{id}/A"));
        let spec = read(base.join("figure_spec.json"));
        assert_eq!(
            spec["source"]["panels"][2]["source"]["routes"][1]["points"]
                .as_array()
                .unwrap()
                .len(),
            4
        );
        assert_eq!(spec["source"]["panels"][1]["source"]["values"][0][0], -0.8);
        assert_eq!(
            spec["binding"]["input_sha256"].as_object().unwrap().len(),
            3
        );
        assert_eq!(spec["binding"]["marks_checked"], 10);
    }
    fs::write(root.join("graph.json"), "changed").unwrap();
    let stale = ok(run(root, &["rank", "draw"]));
    assert_eq!(stale["all_candidates_passed"], false);
    assert!(
        stale["figures"][0]["candidates"][0]["failures"]
            .to_string()
            .contains("source file changed")
    );
}

#[test]
fn invalid_panel_inputs_fail_before_committing_the_batch() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let config = demo(root);
    for (pointer, bad) in [
        ("/panel_count", json!(4)),
        ("/hero_panel", json!("unknown")),
        ("/panels/0/panel_id", json!("../outside")),
        ("/panels/2/panel_id", json!("DESIGN")),
        ("/panels/1/grid", json!([0, 0, 1, 1])),
        ("/panels/0/grid", json!([0, 0, 1, 3])),
        ("/panels/1/grid", json!([1, 0, 0, 1])),
        ("/layout/rows", json!([1, -1])),
        ("/panels/0/nodes/1/id", json!("splits")),
        ("/panels/0/edges/0/target", json!("missing")),
        ("/panels/0/edges/0/source", json!("scores")),
        ("/panels/2/chart", json!("line")),
        ("/panels/2/x", json!("split")),
        ("/panels/1/chart", json!("invalid")),
    ] {
        let mut cfg = config.clone();
        *cfg["figures"][0].pointer_mut(pointer).unwrap() = bad;
        write(root.join("test.json"), &cfg);
        let out = run(root, &["generate", "bad", "--config", "test.json"]);
        assert!(!out.status.success(), "unexpected success for {pointer}");
        assert!(!root.join("bad/candidates/F1").exists());
    }
    for bbox in [
        json!([0.4, 0.1, 0.5, 0.8]),
        json!([0.6, 0.1, 0.6, 0.8]),
        json!([0.6, 0.1, 0.1, 0.1]),
    ] {
        let cfg = json!({"figure_id":"F1","figure_kind":"data","source_data":["examples/pairs.csv"],"layout":{"mode":"free"},"panels":[
            {"panel_id":"one","bbox":[0,0,0.5,1]},{"panel_id":"two","bbox":bbox}]});
        write(root.join("test.json"), &cfg);
        assert!(
            !run(root, &["generate", "bad", "--config", "test.json"])
                .status
                .success()
        );
    }
}

#[test]
fn task_scoped_mcp_and_legacy_handoff_both_support_mixed_panels() {
    let tmp = tempfile::tempdir().unwrap();
    let profile = tmp.path().join("profile");
    let legacy = tmp.path().join("legacy");
    fs::create_dir_all(legacy.join("out")).unwrap();
    let send = |name: &str, p: V| {
        ok(Command::new(BIN)
            .args(["host", "--profile-root"])
            .arg(&profile)
            .arg("--legacy-root")
            .arg(&legacy)
            .arg(name)
            .arg("--arguments")
            .arg(p.to_string())
            .output()
            .unwrap())
    };
    let task = send(
        "paperspine_open_task",
        json!({"request":{"task_id":"demo","command_id":"new","expected_version":0,"payload":{"mode":"open","title":"Panels"}}}),
    );
    let workspace = Path::new(task["workspace_root"].as_str().unwrap());
    let mut config = demo(workspace);
    config["candidate_count"] = json!(2);
    let created = send(
        "paperspine_generate_figures",
        json!({"request":{"task_id":"demo","command_id":"generate","expected_version":1,
        "payload":{"job_id":"demo","config":config}}}),
    );
    assert_eq!(created["last_figure_job"]["all_candidates_passed"], true);
    let rank = send(
        "paperspine_rank_figures",
        json!({"task_id":"demo","job_id":"demo"}),
    );
    assert_eq!(rank["task_version"], created["task_version"]);
    assert_eq!(rank["candidates"][0]["panel_count"], 3);
    assert!(
        workspace
            .join("paper/figure-candidates/job-demo/candidates/F1/A/panels/design.svg")
            .is_file()
    );

    let mut fig = demo(&legacy)["figures"][0].clone();
    fig["claim"] = json!("Compare the score for each split.");
    fig["caption"] = json!("Comparison by split");
    fig["figure_role"] = json!("primary evidence");
    fig["scientific_question"] = json!("Do scores vary by split?");
    fig["intended_conclusion"] = json!("Scores can vary across splits.");
    fig["claim_boundary"] = json!("Only observed splits");
    fig["results_units"] = json!(["score"]);
    fig["decision"] = json!("create");
    fig["final_size_context"]["column_span"] = json!("one_column");
    fig["final_size_context"]["document_layout_mode"] = json!("single_column");
    for item in fig["panels"].as_array_mut().unwrap() {
        item["question"] = json!("What is compared?");
        item["role"] = json!("evidence");
        item["evidence_anchor"] = json!("examples/pairs.csv");
        item["intended_reading"] = json!("Inspect the paired values.");
    }
    write(
        legacy.join("integration_job.json"),
        &json!({"job_id":"legacy-draw","schema_version":"1.0","project_root":".",
       "paper":{"output_dir":"out","required_artifacts":["paper_spine_config.json"]},"figure":{"job_dir":"figs"}}),
    );
    write(legacy.join("out/paper_spine_config.json"), &json!({}));
    write(
        legacy.join("out/figure_requests.json"),
        &json!({"schema_version":"1.0","paper_id":"project","figures":[fig]}),
    );
    let state = send(
        "paperspine5_advance",
        json!({"job_path":"integration_job.json"}),
    );
    assert_eq!(state["stage"], "awaiting_review", "{state}");
    let ask = send(
        "paperspine5_record_decision",
        json!({"job_path":"integration_job.json","decision":{
        "schema_version":"1.1","project_id":"project","review_scope":"all_figures","status":"confirmed",
        "figures":[{"figure_id":"F1","selected_candidate":"A","confirmed":true,"panel_decisions":[{"panel_id":"design","action":"keep"}]}]}}),
    );
    assert_eq!(ask["status"], "needs_user_input");
    assert!(!legacy.join("out/final_paper/figures/F1.pdf").exists());
}
