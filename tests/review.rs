//! Command-level regression tests. Fixtures are synthetic and never go online.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};
use tempfile::tempdir;

fn run(command: &str, path: &Path, args: &[&str], ok: bool) -> Value {
    let result = Command::new(env!("CARGO_BIN_EXE_quilltrace"))
        .arg(command)
        .arg(path)
        .args(args)
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(
        result.status.code(),
        Some(if ok { 0 } else { 1 }),
        "{} {}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    let data: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(data["ok"], ok);
    data
}
fn write(root: &Path, name: &str, data: &Value) {
    fs::write(root.join(name), serde_json::to_vec(data).unwrap()).unwrap();
}
fn sha(data: &str) -> String {
    format!("{:x}", Sha256::digest(data.as_bytes()))
}

#[test]
fn results_need_claim_and_evidence() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let file = root.join("results_validation.md");
    let header = "| Results Unit | Contribution Claim Tested | Result/Evidence | Allowed Interpretation |\n|---|---|---|---|\n";
    for row in [
        "",
        "| R1 | | n=10 | observed |\n",
        "| R1 | C1 | | observed |\n",
    ] {
        fs::write(&file, format!("{header}{row}")).unwrap();
        assert_eq!(
            run("results-validation-check", root, &[], false)["mapped_rows"],
            0
        );
    }
    fs::write(&file, format!("{header}| R1 | C1 | n=10 \\| n=12 | |\n")).unwrap();
    let result = run("results_validation_check", root, &["--write"], true);
    assert_eq!(result["mapped_rows"], 1);
    assert_eq!(result["warnings"].as_array().unwrap().len(), 1);
    assert!(
        fs::read_to_string(root.join("results_validation_check.md"))
            .unwrap()
            .contains("Rows mapping a claim to evidence: 1")
    );
}

#[test]
fn repeated_dois_do_not_inflate_coverage() {
    let d = tempdir().unwrap();
    let bank = d.path().join("citation_support_bank.md");
    fs::write(&bank,"| Candidate ID | Source ID | Reference | Year | Support Claim Sentence | Source Channel |\n|---|---|---|---|---|---|\n| C1 | S1 | Testing. doi:10.1234/Example | 2024 | This is an explicitly synthetic claim about the evaluation of examples. | web |\n| C2 | S2 | Testing. https://doi.org/10.1234/example | 2024 | A second claim uses the same synthetic paper for another hypothetical example. | local |\n").unwrap();
    let r = run(
        "citation-bank-check",
        &bank,
        &["--target-count", "2"],
        false,
    );
    assert_eq!(r["unique_source_count"], 1);
    assert_eq!(r["duplicated_source_uses"], 1);
    let r = run("citation-verification-en", &bank, &["--no-api"], true);
    assert_eq!(r["skipped_count"], 2);
    assert_eq!(r["checked_count"], 0);
    let r = run("citation-quality-audit", d.path(), &[], false);
    assert_eq!(r["pending_count"], 2);
    assert_eq!(r["verified"], 0);
}

#[test]
fn frozen_figure_plan_detects_backfilled_changes() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let mut authority = json!({"authority_kind":"paperspine_master","principal_id":"sample","session_id":"fixture","run_id":"r","attestation_input_id":"a"});
    authority["provenance_sha256"] = json!(sha(&format!("{authority}\n")));
    let mut plan = json!({
        "contract":"paperspine5.figure-reference-plan","schema_version":"1.0","authority_table_version":"paper-spine/references/figure-reference-mapping.md#1.0",
        "mapping_authority":authority,"external_action_authorized":false,
        "figure":{"figure_id":"f1","panel_ids":["A"]},
        "scientific_story":{"question":"What changed?","claim_boundary":"Local","intended_conclusion":"Specific to this sample","hero_panel_id":"A"},
        "reference_assets":[],"design_provenance":"original_no_reference","original_design_rationale":"Synthetic comparison",
        "domain_mappings":[{"current_panel_id":"A","source_kind":"original_component","evidence_anchor_ids":["E1"],"data_bindings":["input"],"semantic_transform":"identity","retained_differences":["sample"]}]
    });
    plan["plan_sha256"] = json!(sha(&format!("{plan}\n")));
    let request = json!({"figures":[{
        "figure_id":"f1","figure_kind":"data","source_data":["measurements.csv"],"figure_role":"primary","claim":"A difference","claim_boundary":"Local","intended_conclusion":"Specific to this sample",
        "scientific_question":"What changed?","hero_panel":"A","results_units":["R1"],"caption":"Sample measurements.",
        "panels":[{"panel_id":"A","role":"main","question":"How large?","evidence_anchor":"E1","intended_reading":"Compare means"}],
        "reference_plan":{"path":"plan.json","sha256":plan["plan_sha256"]}
    }]});
    write(root, "figure_requests.json", &request);
    write(root, "plan.json", &plan);
    run("figure-reference-check", root, &[], true);
    run("figure-story-check", root, &[], true);
    run("figure-story-check", root, &["--phase", "final"], false);
    plan["domain_mappings"][0]["semantic_transform"] = json!("modified");
    write(root, "plan.json", &plan);
    let r = run("figure-story-check", root, &[], false);
    assert!(
        r["findings"]
            .to_string()
            .contains("plan_sha256 does not recompute")
    );
}

#[test]
fn no_op_requires_confirmed_matching_bytes() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let paper = r"结果可能为 42%（样本量有限）。\cite{sample}";
    fs::write(root.join("paper.tex"), paper).unwrap();
    fs::write(root.join("revision.tex"), paper).unwrap();
    fs::write(root.join("evidence.md"), "42%").unwrap();
    let digest = sha(paper);
    write(
        root,
        "author_voice_profile.json",
        &json!({"contract":"paperspine.author-voice-profile","schema_version":"1.0","status":"unavailable","unavailable_reason":"No authorized samples","output_language":"zh-CN"}),
    );
    write(
        root,
        "author_voice_revision.json",
        &json!({
            "contract":"paperspine.author-voice-restoration","schema_version":"1.0","mode":"no_op",
            "output_language":"zh-CN","original":{"path":"paper.tex","sha256":digest},"revised":{"path":"revision.tex","sha256":digest},
            "authority_files":[{"path":"evidence.md","sha256":sha("42%"),"purpose":"Sample measurement"}],
            "semantic_audit":{"status":"pass","original_sha256":digest,"revised_sha256":digest,"audit_method":"deterministic_identity","unsupported_new_claims":0,"claim_strength_drift":0,"causal_direction_changes":0,"negation_changes":0,"modality_uncertainty_changes":0,"citation_meaning_changes":0},
            "author_confirmation":{"status":"confirmed","confirmed_sha256":digest}
        }),
    );
    let r = run("author-voice-check", root, &["--write"], true);
    assert_eq!(r["assessment_language"], "zh");
    assert!(root.join("author_voice_receipt.json").is_file());
    fs::write(root.join("revision.tex"), "结果证明为 45%。").unwrap();
    let r = run("author-voice-check", root, &[], false);
    for invariant in [
        "numbers_units",
        "citations",
        "modality_uncertainty_claim_strength",
    ] {
        assert_eq!(r["invariants"][invariant]["preserved"], false);
    }
    assert!(
        r["hard_findings"]
            .to_string()
            .contains("stale_author_confirmation")
    );
}

#[test]
fn final_ledger_requires_verified_results_and_typed_links() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let mut ledger = json!({"status":"manuscript_ready","records":{
        "sources":[{"id":"S001","verification_state":"user_authoritative","evidence_locator":"data.csv"}],
        "claims":[{"id":"C001","text":"Observed sample mean","boundary":"This dataset","source_ids":"S001","result_ids":["R001"],"used_in_final":true}],
        "methods":[{"id":"M001","verification_state":"verified","verified_by":"sample analyst"}],
        "outcomes":[{"id":"O001","name":"accuracy"}],
        "results":[{"id":"R001","verification_state":"planned","claim_ids":["C001"],"method_ids":["M001"],"outcome_ids":["O001"],"conditions":"matched trials","uncertainty":"Only one trial"}]
    }});
    let audit = |ledger: &Value, phase: &str, ok: bool| {
        write(root, "scientific_evidence_ledger.json", ledger);
        run("scientific-evidence-check", root, &["--phase", phase], ok)
    };
    audit(&ledger, "planning", true);
    audit(&ledger, "final", false);
    ledger["records"]["results"][0]["verification_state"] = json!("verified");
    ledger["records"]["results"][0]["verified_by"] = json!("sample analyst");
    assert_eq!(audit(&ledger, "final", true)["linked_records"], 5);
    ledger["records"]["results"][0]["method_ids"] = json!(["S001", "M002"]);
    let r = audit(&ledger, "final", false);
    assert!(r["findings"].to_string().contains("expected M###"));
    assert!(r["findings"].to_string().contains("missing id M002"));
}

#[test]
fn metadata_needs_reasons_and_nonempty_values() {
    let d = tempdir().unwrap();
    let mut data = json!({"fields":{}});
    for field in [
        "title",
        "affiliations",
        "corresponding_author",
        "funding",
        "conflicts",
        "ethics",
        "data_availability",
        "code_availability",
        "author_contributions",
        "ai_use_disclosure",
    ] {
        data["fields"][field] = json!({"state":"provided","value":"fixture"});
    }
    data["fields"]["authors"] = json!({"state":"blinded","reason":"Double-blind submission"});
    write(d.path(), "submission_metadata.json", &data);
    assert_eq!(
        run("metadata-readiness-check", d.path(), &[], true)["blinded"],
        1
    );
    data["fields"]["authors"]["reason"] = json!("");
    data["fields"]["title"]["value"] = Value::Null;
    write(d.path(), "submission_metadata.json", &data);
    let result = run("metadata-readiness-check", d.path(), &[], false);
    assert_eq!(result["findings"].as_array().unwrap().len(), 2);
}

#[test]
fn response_must_cover_whole_ids_in_letter_and_matrix() {
    let d = tempdir().unwrap();
    let root = d.path();
    fs::write(
        root.join("reviewer_comments_extracted.md"),
        "Comment 1: missing method.\nC10: more detail.",
    )
    .unwrap();
    fs::write(
        root.join("revision_change_log.md"),
        "Applied to final_paper/main.tex",
    )
    .unwrap();
    let response = "| Comment ID | Reviewer | Original Comment | Issue Type | Required Action | Manuscript Change | Evidence | Response Draft | Status |\n|---|---|---|---|---|---|---|---|---|\n| C10 | R1 | Detail | Question | Clarify | Added | Table 1 | Added table | final |\n";
    fs::write(root.join("response_matrix.md"), response).unwrap();
    let letter = format!("C10 {}", "测试".repeat(160));
    fs::write(root.join("response_letter.md"), &letter).unwrap();
    let r = run("respond-check", root, &[], false);
    assert_eq!(r["missing_comments"], json!(["C1"]));
    fs::write(root.join("response_matrix.md"),format!("{response}| C1 | R1 | Method | Question | Clarify | Added | Section 3 | Added method | draft |\n")).unwrap();
    fs::write(root.join("response_letter.md"), format!("C1\n{letter}")).unwrap();
    run("respond-check", root, &[], true);
}

#[test]
fn reviewer_requires_located_scope_for_no_objections() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let doc = "## Reviewer Value Map\n| Criterion | Evaluation |\n|---|---|\n| Novelty | checked |\n| Significance | checked |\n| Technical soundness | checked |\n| Evidence sufficiency | checked |\n| Clarity | checked |\n| Venue fit | checked |\n\n## Editorial Fit Map\nMethod matches sample venue.\n\n## Reviewer Objection Register\nNo genuine objections found.\n";
    fs::write(root.join("reviewer_audit.md"), doc).unwrap();
    run("reviewer-audit-check", root, &[], false);
    fs::write(
        root.join("reviewer_audit.md"),
        format!("{doc}Review scope: Section 1 and Table 3\n"),
    )
    .unwrap();
    let r = run("reviewer-audit-check", root, &[], true);
    assert_eq!(r["zero_objections_declared"], true);
}

#[test]
fn empty_contribution_and_advisory_style_report() {
    let d = tempdir().unwrap();
    let root = d.path();
    fs::write(root.join("confirmed_contribution.md"),"## Core Contribution\n| Field | Content |\n|---|---|\n| Main statement | **TODO** fill this in later |\n").unwrap();
    let r = run("contribution-check", root, &[], false);
    assert!(r["findings"].to_string().contains("placeholder"));
    assert_eq!(r["missing_sections"].as_array().unwrap().len(), 3);
    fs::write(
        root.join("paper_spine_config.json"),
        r#"{"output_language":"zh"}"#,
    )
    .unwrap();
    fs::create_dir(root.join("final_paper")).unwrap();
    fs::write(
        root.join("humanize_matrix.md"),
        "| ID | Detection Dim |\n|---|---|\n| 1 | sentence structure |\n",
    )
    .unwrap();
    fs::write(
        root.join("final_paper/main.tex"),
        format!("首先，{}\n\n", "测试".repeat(40)).repeat(3),
    )
    .unwrap();
    let r = run("humanize-check", root, &[], true);
    assert_eq!(r["readiness_authority"], false);
    assert_eq!(r["coverage_ratio"], json!(0.333));
    assert!(r["connector_density"].as_f64().unwrap() > 0.);
    assert!(r["findings"].to_string().contains("Coverage"));
}
