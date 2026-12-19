//! Exercise the public CLI with local, synthetic journal evidence. No network.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};
use tempfile::TempDir;
const BIN: &str = env!("CARGO_BIN_EXE_quilltrace");
const SOURCE: &str = r"\documentclass{article}
\title[Short]{Two {nested \emph{words}}}
\begin{document}
\abstract{A pilot {study} involving \textbf{two} samples.}
\section*[Methods]{Study \textbf{design}}
This study includes two cases. % \begin{figure} hidden
\begin{figure*}text not counted\end{figure*}
\begin{table}cells not counted\end{table}
\section{Results}
Both completed.
\begin{thebibliography}{99}\bibitem{one}First\end{thebibliography}
\end{document}
";
fn sha(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn profile() -> Value {
    let mut p = json!({"schema_version":"1.0","target":{"name":"Fixture","article_type":"Article","researched_at":"2026-01-01"},
        "sources":[{"id":"official","authority":"official","url":"https://example.org/authors","checked_at":"2026-01-01"},
        {"id":"samples","authority":"published_corpus","url":"https://example.org/articles","checked_at":"2026-01-01"}],
        "format":{"manuscript_formats":["tex"],"source_ids":["official"],"abstract":{"word_limit":6}},
        "five_part_preferences":{},"package_requirements":[],"compliance":{"coverage":[],"rules":[]}});
    for key in [
        "front_matter",
        "introduction",
        "methods_or_approach",
        "results_or_analysis",
        "discussion_and_conclusion",
    ] {
        p["five_part_preferences"][key] = json!({"preferred_moves":["brief"],"avoid":[],"evidence_expectations":[],"source_ids":["samples"]});
    }
    for (id, role, ext) in [
        ("paper", "main_manuscript", ".tex"),
        ("note", "cover_letter", ".txt"),
    ] {
        p["package_requirements"].as_array_mut().unwrap().push(json!({"id":id,"role":role,"disposition":"required",
            "accepted_extensions":[ext],"condition_status":"applies","reuse_policy":"revalidate","source_ids":["official"]}));
    }
    for (area, metric, limit) in [
        ("title", "word_count", json!(3)),
        ("abstract", "word_count", json!(6)),
        ("body", "word_count", json!(10)),
        ("figures", "count", json!(1)),
        ("tables", "count", json!(1)),
        ("references", "count", json!(2)),
        ("attachments", "count", json!(1)),
        (
            "required_sections",
            "required_sections",
            json!(["Study design", "Results"]),
        ),
        (
            "required_materials",
            "required_material",
            json!(["paper", "note"]),
        ),
    ] {
        p["compliance"]["coverage"].as_array_mut().unwrap().push(
            json!({"area":area,"status":"known","source_locator":"§1","source_ids":["official"]}),
        );
        p["compliance"]["rules"].as_array_mut().unwrap().push(json!({"id":area,"area":area,"scope":area,"verification":"machine_verifiable",
            "operator":if limit.is_array(){"required"}else{"max"},"unit":"items","metric":metric,"limit":limit,
            "source_locator":"§1","source_ids":["official"],"remediation":"Revise this area."}));
    }
    p["compliance"]["rules"].as_array_mut().unwrap().push(json!({"id":"approved","area":"required_materials",
        "metric":"confirmation","operator":"required","unit":"confirmation","confirmation_id":"declarations_approved",
        "source_ids":["official"],"source_locator":"§2","verification":"needs_author_confirmation","remediation":"Ask authors."}));
    p
}
fn initialize() -> (TempDir, Value, Value) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let p = profile();
    fs::write(root.join("profile.json"), p.to_string()).unwrap();
    fs::write(root.join("main.tex"), SOURCE).unwrap();
    fs::write(root.join("ref.bib"), "@article{two, title={Study}}\n").unwrap();
    fs::write(root.join("note.txt"), "A cover letter").unwrap();
    fs::write(root.join("receipt.md"), "Approved").unwrap();
    let receipt = json!({"path":"receipt.md","sha256":sha("Approved")});
    let confirmed = [
        "target_selected",
        "author_identity_and_order",
        "declarations_approved",
        "exclusive_submission",
    ]
    .map(|id| json!({"id":id,"status":"confirmed"}));
    let plan = json!({"schema_version":"1.0","target_name":"Fixture","target_profile_sha256":sha(p.to_string()),
        "project_root":".","compliance_inputs":{"manuscript_path":"main.tex","bibliography_paths":["ref.bib"]},
        "author_confirmations":confirmed,"forbidden_target_terms":["Old Journal"],
        "items":[{"requirement_id":"paper","status":"ready","source_path":"main.tex","output_name":"论文/main.tex","validation_receipts":[receipt]},
        {"requirement_id":"note","status":"ready","source_path":"note.txt","validation_receipts":[receipt]}]});
    fs::write(root.join("plan.json"), plan.to_string()).unwrap();
    (dir, p, plan)
}
fn run(root: &Path, args: &[&str], ok: bool) -> Value {
    let out = Command::new(BIN)
        .current_dir(root)
        .arg("publication_cycle")
        .args(args)
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(if ok { 0 } else { 1 }),
        "{args:?}: {out:?}"
    );
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["ok"], ok);
    report
}
fn rule<'a>(result: &'a Value, key: &str) -> &'a Value {
    result["details"]["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == key)
        .unwrap()
}

#[test]
fn profile_checks_official_citations_coverage_and_mirrored_limits() {
    let (dir, mut p, _) = initialize();
    let root = dir.path();
    let a = run(root, &["profile-check", "profile.json", "--write"], true);
    assert_eq!(a["details"]["compliance_coverage_count"], 9);
    assert!(root.join("target_profile_check.md").is_file());
    p["compliance"]["coverage"][2]["status"] = json!("pending");
    p["compliance"]["rules"][0]["source_ids"] = json!(["samples"]);
    p["format"]["abstract"]["word_limit"] = json!(7);
    p["package_requirements"][1]["source_ids"] = json!(["unlisted"]);
    fs::write(root.join("profile.json"), p.to_string()).unwrap();
    let a = run(root, &["profile-check", "profile.json"], false);
    for issue in [
        "official source",
        "pending",
        "mirrored exactly",
        "unknown source_ids",
    ] {
        assert!(a["findings"].to_string().contains(issue), "{a}");
    }
}

#[test]
fn balanced_tex_abstract_body_exclusions_and_author_checks() {
    let (dir, _, mut plan) = initialize();
    let root = dir.path();
    let a = run(
        root,
        &["rules-check", "profile.json", "main.tex", "--write"],
        true,
    );
    for (id, n) in [
        ("title", 3),
        ("abstract", 6),
        ("body", 10),
        ("figures", 1),
        ("tables", 1),
        ("references", 1),
    ] {
        assert_eq!(rule(&a, id)["observed"], n, "{id}");
    }
    for id in ["attachments", "approved", "required_materials"] {
        assert_eq!(rule(&a, id)["status"], "deferred_to_final");
    }
    assert!(root.join("journal_rules_precheck.json").is_file());
    assert_eq!(
        rule(&a, "abstract")["source"][0]["url"],
        "https://example.org/authors"
    );
    assert_eq!(a["details"]["manuscript_sha256"], sha(SOURCE));
    plan["author_confirmations"][2]["status"] = json!("pending");
    fs::write(root.join("plan.json"), plan.to_string()).unwrap();
    let a = run(
        root,
        &[
            "rules-check",
            "profile.json",
            "main.tex",
            "--plan",
            "plan.json",
            "--phase",
            "final",
            "--write",
        ],
        false,
    );
    assert_eq!(rule(&a, "references")["observed"], 2);
    assert_eq!(rule(&a, "attachments")["observed"], 1);
    assert_eq!(rule(&a, "approved")["status"], "needs_author_confirmation");
    assert!(root.join("journal_rules_final_preflight.md").is_file());
    assert_eq!(a["details"]["external_action_authorized"], false);
}

#[test]
fn markdown_advisory_character_limits_and_missing_sections() {
    let (dir, mut p, _) = initialize();
    let root = dir.path();
    let title = &mut p["compliance"]["rules"][0];
    title["metric"] = json!("character_count");
    title["verification"] = json!("advisory");
    title["source_ids"] = json!(["samples"]);
    fs::write(root.join("profile.json"), p.to_string()).unwrap();
    fs::write(root.join("测试.md"),"# 简 短 标 题\r\n## 摘要\r\n试点摘要\r\n## Study design\r\nPilot\r\n## References\r\n1. Reference\r\n").unwrap();
    let a = run(root, &["rules-check", "profile.json", "测试.md"], false);
    assert_eq!(rule(&a, "title")["observed"], 4);
    assert_eq!(rule(&a, "title")["status"], "advisory_fail");
    assert_eq!(rule(&a, "title")["blocking"], false);
    assert_eq!(
        rule(&a, "required_sections")["observed"]["missing"],
        json!(["Results"])
    );
    assert_eq!(rule(&a, "references")["observed"], 1);
}

#[test]
fn final_bundle_is_repeatable_and_excludes_evidence_from_zip() {
    let (dir, _, _) = initialize();
    let root = dir.path();
    let a = run(
        root,
        &["assemble", "profile.json", "plan.json", "首次交付"],
        true,
    );
    let b = run(
        root,
        &["assemble", "profile.json", "plan.json", "second"],
        true,
    );
    assert_eq!(a["details"]["archive"], b["details"]["archive"]);
    let out = root.join("首次交付");
    let file = out.join("submission_bundle.zip");
    let mut zip = zip::ZipArchive::new(fs::File::open(&file).unwrap()).unwrap();
    assert_eq!(zip.len(), 2);
    assert!(zip.by_name("论文/main.tex").is_ok());
    assert!(zip.by_name("note.txt").is_ok());
    assert_eq!(
        a["details"]["archive"]["sha256"],
        sha(fs::read(file).unwrap())
    );
    assert_eq!(
        a["details"]["journal_rules"]["json_sha256"],
        sha(fs::read(out.join("journal_rules_final.json")).unwrap())
    );
    assert_eq!(a["details"]["external_action_authorized"], false);
    run(
        root,
        &["assemble", "profile.json", "plan.json", "second"],
        false,
    );
}
#[test]
fn assembly_blocks_changed_receipts_placeholders_old_names_and_windows_paths() {
    let (dir, _, mut plan) = initialize();
    let root = dir.path();
    fs::write(root.join("note.txt"), "Old Journal").unwrap();
    fs::write(root.join("receipt.md"), "Changed").unwrap();
    let a = run(
        root,
        &["assemble", "profile.json", "plan.json", "leak"],
        false,
    );
    assert!(a["findings"].to_string().contains("old-target"));
    assert!(a["findings"].to_string().contains("receipt hash"));
    assert!(!root.join("leak/submission_bundle.zip").exists());
    fs::write(root.join("note.txt"), "TODO").unwrap();
    let a = run(
        root,
        &["assemble", "profile.json", "plan.json", "todo"],
        false,
    );
    assert!(a["findings"].to_string().contains("placeholders"));
    for (i, name) in [
        r"..\bad.tex",
        r"C:\temp\bad.tex",
        "../outside.tex",
        "aux.tex",
        "input:stream.tex",
    ]
    .iter()
    .enumerate()
    {
        plan["items"][0]["output_name"] = json!(name);
        fs::write(root.join("plan.json"), plan.to_string()).unwrap();
        let a = run(
            root,
            &["assemble", "profile.json", "plan.json", &format!("bad-{i}")],
            false,
        );
        assert!(a["findings"].to_string().contains("unsafe output_name"));
    }
}

#[test]
fn review_round_binds_quotes_changes_and_revalidation() {
    let (dir, _, _) = initialize();
    let root = dir.path();
    let receipt = json!({"path":"receipt.md","sha256":sha("Approved")});
    let checks=["scientific_content","visual","citation","metadata","artifact"].map(|dimension|
        json!({"dimension":dimension,"status":"passed","path":"receipt.md","sha256":sha("Approved")}));
    let mut review = json!({"schema_version":"1.0","project_root":".","round_id":"round-2","round_number":2,
        "decision_type":"major_revision","previous_round":receipt,"source_decision_files":[receipt],"cover_note":"Thank you.",
        "comments":[{"id":"R1.C1","issue_type":"major","quoted_comment":"Approved","quoted_comment_sha256":sha("Approved"),
            "atomic_issue":"Explain the pilot.","author_intent":{"status":"confirmed","position":"Clarify."},
            "strategy":"clarify","evidence":[{"id":"e1","type":"new_analysis","verification_status":"verified"}],
            "manuscript_changes":[{"locator":"§1","summary":"Clarified the pilot.","evidence_ids":["e1"],"status":"verified"}],
            "response":{"status":"final","final_text":"The design section now describes the pilot."}}],
        "revalidation":checks});
    fs::write(root.join("round.json"), review.to_string()).unwrap();
    run(root, &["rebuttal-check", "round.json", "--write"], true);
    run(root, &["rebuttal-render", "round.json", "response"], true);
    assert!(
        fs::read_to_string(root.join("response/response_matrix.md"))
            .unwrap()
            .contains("R1.C1")
    );
    assert!(
        fs::read_to_string(root.join("response/response_letter.md"))
            .unwrap()
            .contains("> Approved")
    );
    review["comments"][0]["quoted_comment"] = json!("Not approved");
    review["comments"][0]["manuscript_changes"][0]["evidence_ids"] = json!(["other"]);
    review["revalidation"][2]["status"] = json!("not_affected");
    fs::write(root.join("round.json"), review.to_string()).unwrap();
    let a = run(
        root,
        &["rebuttal-render", "round.json", "bad-response"],
        false,
    );
    assert!(a["findings"].as_array().unwrap().len() >= 3);
    assert!(!root.join("bad-response").exists());
}

#[test]
fn transfer_requires_authorized_identity_and_fit() {
    let (dir, mut destination, _) = initialize();
    let root = dir.path();
    destination["target"]["name"] = json!("Other");
    destination["format"]["manuscript_formats"] = json!(["docx"]);
    destination["package_requirements"][1]["reuse_policy"] = json!("author_supply");
    fs::write(root.join("destination.json"), destination.to_string()).unwrap();
    let mut request = json!({"schema_version":"1.0","project_root":".","origin_target":"Fixture","selected_target":"Other",
        "selected_target_confirmed":true,"user_named_destination":true,
        "user_preferences":{"must_haves":[],"nice_to_haves":[],"deal_breakers":[],"budget_or_access":"open","timing":"any","format_preferences":["docx"]},
        "candidate_comparison":[{"target":"Other","reasons":["Fit"],"tradeoffs":["Format"],"verdict":"reshape"}],
        "fit_assessment":{"verdict":"reshape","reasons":["Scope"],"reshape_actions":["Shorten"],"reshape_confirmed":true},
        "paper_identity":{"confirmed":true,"claim_boundary":"Pilot","canonical_manuscript":{"path":"main.tex","sha256":sha(SOURCE)},
            "confirmed_contribution":{"path":"receipt.md","sha256":sha("Approved")}}});
    fs::write(root.join("transfer.json"), request.to_string()).unwrap();
    let a = run(
        root,
        &[
            "transfer-plan",
            "profile.json",
            "destination.json",
            "transfer.json",
            "delta",
        ],
        true,
    );
    assert_eq!(
        a["details"]["five_part_changes"].as_array().unwrap().len(),
        5
    );
    assert_eq!(
        a["details"]["package_changes"][1]["action"],
        "request_from_author"
    );
    assert!(root.join("delta/transfer_delta.json").is_file());
    request["fit_assessment"]["reshape_confirmed"] = json!(false);
    fs::write(root.join("transfer.json"), request.to_string()).unwrap();
    fs::write(root.join("main.tex"), "Changed").unwrap();
    let a = run(
        root,
        &[
            "transfer-plan",
            "profile.json",
            "destination.json",
            "transfer.json",
            "conflict",
        ],
        false,
    );
    assert!(a["findings"].to_string().contains("reshape_actions"));
    assert!(a["findings"].to_string().contains("receipt hash"));
}

#[test]
fn page_limit_requires_real_rendered_pdf() {
    use std::fmt::Write as _;
    let (dir, mut p, _) = initialize();
    let root = dir.path();
    p["compliance"]["rules"].as_array_mut().unwrap().push(json!({"id":"pages","area":"body","verification":"machine_verifiable","metric":"page_count",
        "scope":"rendered_manuscript","operator":"max","limit":1,"unit":"pages","source_ids":["official"],"source_locator":"§5","remediation":"Reduce pages."}));
    fs::write(root.join("profile.json"), p.to_string()).unwrap();
    let a = run(root, &["rules-check", "profile.json", "main.tex"], false);
    assert_eq!(rule(&a, "pages")["status"], "pending");
    fs::write(root.join("bad.pdf"), b"Text /Type /Page").unwrap();
    let a = run(
        root,
        &[
            "rules-check",
            "profile.json",
            "main.tex",
            "--rendered-pdf",
            "bad.pdf",
        ],
        false,
    );
    assert_eq!(rule(&a, "pages")["status"], "pending");
    if Command::new("pdfinfo").arg("-v").output().is_err() {
        return;
    }
    let mut pdf = "%PDF-1.4\n".to_string();
    let mut offsets = String::new();
    for (i, object) in [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 500 500] >>",
    ]
    .iter()
    .enumerate()
    {
        writeln!(offsets, "{:010} 00000 n ", pdf.len()).unwrap();
        writeln!(pdf, "{} 0 obj\n{object}\nendobj", i + 1).unwrap();
    }
    let xref = pdf.len();
    writeln!(pdf,"xref\n0 4\n0000000000 65535 f \n{offsets}trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF").unwrap();
    fs::write(root.join("paper.pdf"), pdf).unwrap();
    let a = run(
        root,
        &[
            "rules-check",
            "profile.json",
            "main.tex",
            "--rendered-pdf",
            "paper.pdf",
        ],
        true,
    );
    assert_eq!(rule(&a, "pages")["observed"], 1);
}

#[test]
fn invocation_binds_inputs_and_rejects_out_of_project_files() {
    let (dir, p, _) = initialize();
    let root = dir.path();
    let request = json!({"contract":"quilltrace.publication-cycle.invoke-request","interface_version":"1.0",
        "project_root":".","operation":"assemble","inputs":{"profile":"profile.json","plan":"plan.json"},"outputs":{"directory":"upload-set"}});
    fs::write(root.join("invoke.json"), request.to_string()).unwrap();
    let result = run(root, &["invoke", "invoke.json"], true);
    assert_eq!(result["outcome"], "BUNDLE_READY");
    assert_eq!(result["signals"]["external_action_authorized"], false);
    assert_eq!(result["input_receipts"][0]["sha256"], sha(p.to_string()));
    assert!(
        result["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["path"] == "upload-set/submission_bundle.zip")
    );
    let mut bad = request;
    let other = tempfile::tempdir().unwrap();
    let outside = other.path().join("profile.json");
    fs::write(&outside, p.to_string()).unwrap();
    bad["inputs"]["profile"] = json!(outside);
    bad["outputs"]["directory"] = json!("must-not-create");
    fs::write(root.join("invoke.json"), bad.to_string()).unwrap();
    let result = run(root, &["invoke", "invoke.json"], false);
    assert_eq!(result["signals"]["submission_bundle_ready"], false);
    assert!(!root.join("must-not-create").exists());
}

#[test]
fn tex_audit_counts_nested_inputs_and_requires_approved_child_files() {
    let (dir, mut p, mut plan) = initialize();
    let root = dir.path();
    let args = ["rules-check", "profile.json", "main.tex"];
    fs::create_dir(root.join("secs")).unwrap();
    let main = SOURCE.replace(
        "\\section{Results}\nBoth completed.",
        "\\include{secs/r}\n% \\input{missing}",
    );
    fs::write(root.join("main.tex"), &main).unwrap();
    fs::write(
        root.join("secs/r.tex"),
        "\\section{Results}\n\\subfile{end.tex}",
    )
    .unwrap();
    let end = r"\documentclass{article}\begin{document}Both completed.\end{document}";
    fs::write(root.join("end.tex"), end).unwrap();
    let a = run(root, &args, true);
    assert_eq!(rule(&a, "body")["observed"], 10);
    assert_eq!(a["details"]["tex_inputs"].as_array().unwrap().len(), 2);
    assert_eq!(a["details"]["tex_inputs"][0]["sha256"], sha(end));
    let blocked = run(
        root,
        &["assemble", "profile.json", "plan.json", "missing_parts"],
        false,
    );
    assert!(
        blocked["findings"].to_string().contains("TeX dependency"),
        "{blocked}"
    );
    assert!(!root.join("missing_parts/submission_bundle.zip").exists());
    for (id, path) in [("results", "secs/r.tex"), ("end", "end.tex")] {
        let mut req = p["package_requirements"][0].clone();
        req["id"] = json!(id);
        req["role"] = json!("supplementary_file");
        p["package_requirements"].as_array_mut().unwrap().push(req);
        let mut item = plan["items"][0].clone();
        item["requirement_id"] = json!(id);
        item["source_path"] = json!(path);
        item["output_name"] = json!(format!("论文/{path}"));
        plan["items"].as_array_mut().unwrap().push(item);
    }
    for rule in p["compliance"]["rules"].as_array_mut().unwrap() {
        if rule["id"] == "attachments" {
            rule["limit"] = json!(3);
        }
    }
    plan["target_profile_sha256"] = json!(sha(p.to_string()));
    fs::write(root.join("profile.json"), p.to_string()).unwrap();
    fs::write(root.join("plan.json"), plan.to_string()).unwrap();
    run(
        root,
        &["assemble", "profile.json", "plan.json", "ready"],
        true,
    );
    assert_eq!(
        fs::read_to_string(root.join("ready/upload/论文/end.tex")).unwrap(),
        end
    );
    fs::write(
        root.join("end.tex"),
        end.replace("Both", "Two participants"),
    )
    .unwrap();
    let failed = run(root, &args, false);
    assert_eq!(rule(&failed, "body")["observed"], 11);
    for path in ["main", "../outside", r"\dynamic", "absent"] {
        fs::write(root.join("secs/r.tex"), format!("\\input{{{path}}}")).unwrap();
        run(root, &args, false);
    }
}

fn layout_examples() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/journal");
    for entry in fs::read_dir(examples).unwrap() {
        let item = entry.unwrap();
        fs::copy(item.path(), dir.path().join(item.file_name())).unwrap();
    }
    dir
}

#[test]
fn layout_adapters_preserve_scientific_content_and_bind_files() {
    let dir = layout_examples();
    let root = dir.path();
    let original = fs::read(root.join("pilot.tex")).unwrap();
    for (name, class, bst) in [
        ("ieee", "IEEEtran", "IEEEtran"),
        ("elsevier", "elsarticle", "elsarticle-num"),
        ("acm", "acmart", "ACM-Reference-Format"),
        ("reading", "article", "plain"),
    ] {
        let spec = format!("{name}.json");
        let result = run(root, &["layout", &spec, "pilot.tex", name], true);
        assert_eq!(result["details"]["rendered_layout_verified"], false);
        let main = format!("{name}/main.tex");
        let receipt = format!("{name}/layout_receipt.json");
        let rendered = fs::read_to_string(root.join(&main)).unwrap();
        assert!(rendered.contains(&format!("]{{{class}}}")));
        assert!(rendered.contains(&format!("\\bibliographystyle{{{bst}}}")));
        assert!(rendered.contains("Both equal 3."));
        assert_eq!(result["details"]["manuscript_sha256"], sha(&rendered));
        run(
            root,
            &["layout-check", &spec, &main, "--receipt", &receipt],
            true,
        );
        fs::write(
            root.join(&main),
            rendered.replace("Both equal 3.", "Both equal 4."),
        )
        .unwrap();
        let changed = run(
            root,
            &["layout-check", &spec, &main, "--receipt", &receipt],
            false,
        );
        assert!(changed["findings"].to_string().contains("receipt mismatch"));
        run(root, &["layout", &spec, "pilot.tex", name], false);
    }
    assert_eq!(fs::read(root.join("pilot.tex")).unwrap(), original);
}

#[test]
fn layout_rejects_style_drift_and_broken_references() {
    let dir = layout_examples();
    let root = dir.path();
    run(root, &["layout", "ieee.json", "pilot.tex", "paper"], true);
    let path = root.join("paper/main.tex");
    let old = fs::read_to_string(&path).unwrap();
    let broken = old
        .replace("10pt,journal,twocolumn", "12pt,journal,onecolumn")
        .replace("Results:", "Conclusion:")
        .replace("Methods", "Other")
        .replace("IEEEtran}", "plain}")
        .replace("\\cite{fixture}", "\\cite{missing}")
        .replace(
            "\\caption{Synthetic input values}",
            "% \\caption{Synthetic input values}",
        );
    fs::write(path, broken).unwrap();
    let a = run(
        root,
        &["layout-check", "ieee.json", "paper/main.tex"],
        false,
    );
    let issues = a["findings"].to_string();
    for issue in [
        "document_class",
        "columns",
        "font_size_pt",
        "section_order",
        "abstract_labels",
        "table_caption",
        "bibliography_style",
        "citation_keys",
    ] {
        assert!(issues.contains(issue), "{issue} in {issues}");
    }
    fs::write(root.join("ieee.in"), "unknown template").unwrap();
    let a = run(
        root,
        &["layout", "ieee.json", "pilot.tex", "blocked"],
        false,
    );
    assert!(a["findings"].to_string().contains("SHA-256 mismatch"));
    assert!(!root.join("blocked").exists());
}

#[test]
fn profile_applies_layout_to_rules_and_disallows_submission_of_draft() {
    let dir = layout_examples();
    let root = dir.path();
    let mut p = profile();
    let mut adapter: Value =
        serde_json::from_slice(&fs::read(root.join("reading.json")).unwrap()).unwrap();
    adapter["rules"]["margin_mm"] = json!(25);
    adapter["rules"]["required_packages"] = json!(["geometry"]);
    adapter["rules"]["forbidden_packages"] = json!([]);
    let template = fs::read_to_string(root.join("reading.in"))
        .unwrap()
        .replace(
            "{{qt:preamble}}",
            "{{qt:preamble}}\n\\usepackage[margin=25mm]{geometry}",
        );
    fs::write(root.join("reading.in"), &template).unwrap();
    adapter["template"]["sha256"] = json!(sha(&template));
    p["format"]["layout"] = adapter;
    p["format"]["abstract"]["word_limit"] = json!(100);
    for r in p["compliance"]["rules"].as_array_mut().unwrap() {
        if r["operator"] == "max" {
            r["limit"] = json!(100);
        }
        if r["metric"] == "required_sections" {
            r["limit"] = json!(["Methods", "Results"]);
        }
    }
    fs::write(root.join("profile.json"), p.to_string()).unwrap();
    run(root, &["layout", "profile.json", "pilot.tex", "out"], true);
    let a = run(root, &["rules-check", "profile.json", "out/main.tex"], true);
    assert_eq!(a["details"]["layout"]["purpose"], "draft");
    // On Windows the CLI uses drive paths while canonical dependencies use
    // verbatim paths. Exercise another spelling of the same root on every OS.
    fs::create_dir(root.join("alias")).unwrap();
    let via_parent = run(
        root,
        &["rules-check", "profile.json", "alias/../out/main.tex"],
        true,
    );
    assert_eq!(a["details"]["layout"], via_parent["details"]["layout"]);
    let a = run(
        root,
        &[
            "rules-check",
            "profile.json",
            "out/main.tex",
            "--phase",
            "final",
        ],
        false,
    );
    assert!(a["findings"].to_string().contains("Draft layout"));
    let path = root.join("out/main.tex");
    let edited = fs::read_to_string(&path)
        .unwrap()
        .replace("margin=25mm", "margin=30mm")
        .replace("linespread{1.25}", "linespread{1.0}");
    fs::write(path, edited).unwrap();
    let a = run(
        root,
        &["rules-check", "profile.json", "out/main.tex"],
        false,
    );
    for id in ["margin_mm", "line_spread"] {
        assert!(a["findings"].to_string().contains(id));
    }
}

#[test]
fn layout_accepts_windows_checkout_for_text_adapters_only() {
    let dir = layout_examples();
    let root = dir.path();
    let file = root.join("ieee.in");
    let lf = fs::read_to_string(&file).unwrap().replace("\r\n", "\n");
    fs::write(file, lf.replace('\n', "\r\n")).unwrap();
    let a = run(root, &["layout", "ieee.json", "pilot.tex", "windows"], true);
    assert_eq!(a["details"]["template_sha256"], sha(lf));
    let mut config: Value =
        serde_json::from_slice(&fs::read(root.join("ieee.json")).unwrap()).unwrap();
    config["assets"] = json!([{"path":"custom.sty","sha256":sha("original\n")}]);
    fs::write(root.join("custom.sty"), "original\r\n").unwrap();
    fs::write(root.join("ieee.json"), config.to_string()).unwrap();
    let bad = run(
        root,
        &["layout", "ieee.json", "pilot.tex", "changed"],
        false,
    );
    assert!(bad["findings"].to_string().contains("custom.sty"));
}
