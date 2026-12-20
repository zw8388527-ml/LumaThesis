//! Black-box tests with synthetic inputs and the public CLI.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};
use tempfile::tempdir;

fn invoke(cwd: &Path, args: &[&str], code: i32) -> String {
    let result = Command::new(env!("CARGO_BIN_EXE_lumathesis"))
        .current_dir(cwd)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        result.status.code(),
        Some(code),
        "{args:?}: {}\n{}",
        String::from_utf8_lossy(&result.stderr),
        String::from_utf8_lossy(&result.stdout)
    );
    String::from_utf8(result.stdout).unwrap()
}
fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn inventories_classify_materials_and_deduplicate_references() {
    let tmp = tempdir().unwrap();
    let p = tmp.path();
    fs::create_dir(p.join("inputs")).unwrap();
    for name in [
        "result_plot.png",
        "literature_review.pdf",
        "notes.docx",
        "draft.tex",
        "references.bib",
        "experiment_data.csv",
    ] {
        fs::write(p.join("inputs").join(name), "x").unwrap();
    }
    let items = parse(&invoke(
        p,
        &[
            "material_inventory",
            "inputs",
            "--output-dir",
            "out",
            "--json",
        ],
        0,
    ));
    assert_eq!(items.as_array().unwrap().len(), 6);
    for (name, kind, role) in [
        ("result_plot.png", "image", "result"),
        ("literature_review.pdf", "pdf", "research"),
        ("notes.docx", "word_text", "material"),
        ("draft.tex", "latex", "draft"),
        ("experiment_data.csv", "data", "result"),
    ] {
        let item = items
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["path"] == name)
            .unwrap();
        assert_eq!(item["file_type"], kind);
        assert_eq!(item["role_hint"], role);
        assert!(item["mtime_ns"].is_number());
    }
    let refs = parse(&invoke(
        p,
        &[
            "reference-inventory",
            "inputs",
            "inputs/notes.docx",
            "--mode",
            "specified_paths",
            "--output-dir",
            "out",
            "--json",
        ],
        0,
    ));
    assert_eq!(refs.as_array().unwrap().len(), 5);
    let index = fs::read_to_string(p.join("out/reference_materials/source_index.md")).unwrap();
    assert!(index.contains("specified_paths") && index.contains("literature_review.pdf"));
}

#[test]
fn receipts_bind_inputs_outputs_and_tool_identity() {
    let tmp = tempdir().unwrap();
    let p = tmp.path();
    fs::create_dir(p.join("inputs")).unwrap();
    fs::write(p.join("inputs/稿件"), "abc").unwrap();
    fs::write(p.join("output"), "v1").unwrap();
    let run = |action: &str, tool: &str, code| {
        parse(&invoke(
            p,
            &[
                "execution-receipt",
                action,
                "--operation",
                "render",
                "--tool",
                tool,
                "--receipt",
                "cache.json",
                "--input",
                "inputs",
                "--output",
                "output",
                "--json",
            ],
            code,
        ))
    };
    assert_eq!(run("check", "v1", 3)["status"], "MISS");
    assert_eq!(run("record", "v1", 0)["status"], "RECORDED");
    assert_eq!(run("check", "v1", 0)["status"], "REUSABLE");
    assert_eq!(
        run("check", "v2", 3)["findings"][0],
        "tool identity differs"
    );
    let cache = parse(&fs::read_to_string(p.join("cache.json")).unwrap());
    let compact = r#"[{"path":"稿件","sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad","size_bytes":3}]"#;
    assert_eq!(
        cache["inputs"][0]["sha256"],
        format!("{:x}", Sha256::digest(compact.as_bytes()))
    );
    assert_eq!(cache["scientific_readiness_inferred"], false);
    fs::write(p.join("output"), "v2").unwrap();
    assert_eq!(
        run("check", "v1", 3)["findings"][0],
        "output snapshot differs"
    );
    fs::write(p.join("inputs/稿件"), "cba").unwrap();
    assert_eq!(
        run("check", "v1", 3)["findings"][0],
        "input snapshot differs"
    );
}

#[test]
fn figure_preservation_rejects_escape_and_overwrite() {
    let tmp = tempdir().unwrap();
    let p = tmp.path();
    fs::create_dir_all(p.join("paper/fig")).unwrap();
    fs::write(p.join("paper/fig/plot.svg"), "first").unwrap();
    fs::write(p.join("source.tex"), "private").unwrap();
    let run = |name: &str, code| {
        invoke(
            p,
            &[
                "preserve-figure-revision",
                "--paper-root",
                "paper",
                "--revision",
                "r1",
                "--file",
                name,
            ],
            code,
        )
    };
    run("../source.tex", 2);
    let out = parse(&run("fig/plot.svg", 0));
    assert_eq!(out["files"][0]["file"], "fig/plot.svg");
    fs::write(p.join("paper/fig/plot.svg"), "second").unwrap();
    run("fig/plot.svg", 2);
    assert_eq!(
        fs::read_to_string(p.join("paper/figure-versions/r1/fig/plot.svg")).unwrap(),
        "first"
    );
}

#[test]
fn ledger_distinguishes_missing_telemetry_and_measured_usage() {
    let tmp = tempdir().unwrap();
    let p = tmp.path();
    let path = p.join("usage_ledger.jsonl");
    let missing = json!({"timestamp":"2026-08-22T12:00:00Z","stage":"review","role":"reader","model":"host-managed","reasoning_effort":"unknown","usage_source":"telemetry_unavailable","telemetry_note":"host returned no usage","gate_result":"pass","retry":0});
    let run = |code| {
        parse(&invoke(
            p,
            &["usage-ledger", ".", "--json", "--write"],
            code,
        ))
    };
    fs::write(&path, missing.to_string()).unwrap();
    assert_eq!(run(0)["status"], "UNAVAILABLE");
    let mut event = json!({"timestamp":"2026-09-01T00:00:00Z","stage":"latex","role":"renderer","model":"host-managed","reasoning_effort":"unknown","usage_source":"host","input_tokens":3,"cached_input_tokens":0,"reasoning_tokens":0,"output_tokens":12,"gate_result":"pass","retry":0,"execution_reuse":"hit"});
    fs::write(&path, event.to_string()).unwrap();
    assert!(
        run(1)["findings"][0]
            .as_str()
            .unwrap()
            .contains("requires execution_receipt")
    );
    event["execution_receipt"] = json!("cache.json");
    fs::write(&path, format!("{missing}\n{event}\n{event}\n")).unwrap();
    let result = run(0);
    assert_eq!(result["status"], "PASS");
    assert_eq!(result["unavailable_count"], 1);
    assert_eq!(result["totals"]["input_tokens"], 6);
    assert_eq!(result["by_stage"]["latex"]["output_tokens"], 24);
    assert!(p.join("token_budget_by_stage.md").is_file());
}

#[test]
fn revision_similarity_preserves_upstream_english_score_and_handles_chinese() {
    let tmp = tempdir().unwrap();
    let p = tmp.path();
    let args = ["revision-audit", "a.tex", "b.tex", "--json"];
    fs::write(p.join("a.tex"),r"The method preserves the reference to Section~\ref{sec:intro} while making the argument clearer.").unwrap();
    fs::write(p.join("b.tex"),r"The method keeps the reference to Section~\ref{sec:intro}, but explains why preserving structure matters during revision.").unwrap();
    assert_eq!(
        parse(&invoke(p, &args, 0))["matches"][0]["similarity"],
        0.4635
    );
    for path in ["a.tex", "b.tex"] {
        fs::write(p.join(path), "本研究采用配对样本比较两种方案。").unwrap()
    }
    let review = parse(&invoke(p, &args, 1));
    assert_eq!(review["matches"][0]["similarity"], 1.0);
    assert_eq!(review["summary"]["shallow_warning"], true);
}

#[test]
fn paired_analysis_and_svg_share_input_digest() {
    let tmp = tempdir().unwrap();
    let p = tmp.path();
    fs::write(
        p.join("pairs.csv"),
        "id,x,y\nA&,10,11\nB,20,22\nC,30,33\nD,40,44\nE,50,55\n",
    )
    .unwrap();
    let run = |command| {
        parse(&invoke(
            p,
            &[
                command,
                "pairs.csv",
                "--before",
                "x",
                "--after",
                "y",
                "--id",
                "id",
                "--output-dir",
                "out",
                "--json",
            ],
            0,
        ))
    };
    let result = run("study");
    assert_eq!(result["df"], 4);
    assert_eq!(result["mean_difference"], 3.);
    assert!((result["p_value"].as_f64().unwrap() - 0.01323559956368).abs() < 1e-10);
    assert!((result["ci_95"][0].as_f64().unwrap() - 1.03675683852).abs() < 1e-8);
    assert!(
        fs::read_to_string(p.join("out/paired_results.csv"))
            .unwrap()
            .contains("A&,10.0,11.0,1.0")
    );
    let manifest = run("figures");
    assert_eq!(result["source"], manifest["source"]);
    let svg = fs::read_to_string(p.join("out/paired.svg")).unwrap();
    assert_eq!(
        format!("{:x}", Sha256::digest(svg.as_bytes())),
        manifest["sha256"]
    );
    assert!(svg.contains("A&amp;"));
    let doc = roxmltree::Document::parse(&svg).unwrap();
    assert_eq!(
        doc.descendants()
            .filter(|n| n.has_tag_name("circle"))
            .count(),
        10
    );
}

#[test]
fn paired_analysis_rejects_bad_pairs_and_undefined_statistics() {
    let tmp = tempdir().unwrap();
    let p = tmp.path();
    for rows in [
        "1,1,3\n1,2,6",
        "1,NaN,3\n2,4,6",
        "1,,3\n2,4,6",
        "1,1,3\n2,4,6",
        "1,1,3",
    ] {
        fs::write(p.join("pairs.csv"), format!("id,x,y\n{rows}\n")).unwrap();
        invoke(
            p,
            &[
                "study",
                "pairs.csv",
                "--before",
                "x",
                "--after",
                "y",
                "--id",
                "id",
            ],
            2,
        );
        assert!(!p.join("paper_rewriting_output/study.json").exists());
    }
}

#[test]
fn svg_probe_reports_geometry_without_granting_approval() {
    let tmp = tempdir().unwrap();
    let p = tmp.path();
    fs::write(p.join("plot.svg"),r##"<svg xmlns="http://www.w3.org/2000/svg" width="240" height="120" font-family="sans-serif">
    <defs><clipPath id="crop"><rect width="10" height="120"/></clipPath></defs>
    <text x="25" y="44">baseline</text><text x="26" y="45">treatment</text>
    <text x="232" y="88">outside</text><g clip-path="url(#crop)"><text x="5" y="105">cut</text></g></svg>"##).unwrap();
    invoke(
        p,
        &[
            "figure-layout-probe",
            "--svg",
            "plot.svg",
            "--report",
            "probe.json",
        ],
        0,
    );
    let report = parse(&fs::read_to_string(p.join("probe.json")).unwrap());
    assert_eq!(report["quality_approval"], false);
    let fig = &report["figures"][0];
    assert_eq!(fig["text_count"], 4);
    assert_eq!(fig["outside_canvas"][0]["text"], "outside");
    assert_eq!(fig["clip_candidates"][0]["text"], "cut");
    assert_eq!(fig["overlap_candidates"].as_array().unwrap().len(), 1);
}

#[test]
fn comparison_creates_labelled_view_pdfs_and_refuses_overwrite() {
    let tmp = tempdir().unwrap();
    let p = tmp.path();
    fs::write(p.join("plot.svg"),r#"<svg xmlns="http://www.w3.org/2000/svg" width="240" height="120"><circle cx="40" cy="40" r="25" fill="blue"/></svg>"#).unwrap();
    let args = [
        "figure-comparison",
        "--view",
        "A",
        "plot.svg",
        "1",
        "--view",
        "B",
        "plot.svg",
        "1",
        "--clip",
        "2",
        "0",
        "0",
        "80",
        "60",
        "--export-view",
        "2",
        "solo.pdf",
        "--output",
        "out.pdf",
    ];
    let result = parse(&invoke(p, &args, 0));
    assert_eq!(result["views"].as_array().unwrap().len(), 2);
    for name in ["out.pdf", "solo.pdf"] {
        assert!(fs::read(p.join(name)).unwrap().starts_with(b"%PDF"))
    }
    invoke(p, &args, 2);
}
