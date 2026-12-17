//! CLI regressions for the legacy manuscript and evidence tools.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path, process::Command};
use tempfile::tempdir;

fn run(root: &Path, cmd: &str, args: &[&str], code: i32) -> Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_quilltrace"));
    command.current_dir(root).arg(cmd).args(args);
    if cmd != "supplement-evidence-index" {
        command.arg("--json");
    }
    let out = command.output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(code),
        "{} {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
fn put(root: &Path, name: &str, s: &str) {
    let p = root.join(name);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, s).unwrap();
}
#[test]
fn economy_advisory_strict_and_starred_sections() {
    let t = tempdir().unwrap();
    let d = t.path();
    put(
        d,
        "final_paper/main.tex",
        &(r"\section*{A}".to_owned()
            + &r"\section{B} Text.".repeat(7)
            + r"\bibliography{a}\section{Ignore}"),
    );
    let result = run(d, "section-economy-check", &["."], 0);
    assert_eq!(result["section_count"], 7);
    assert_eq!(result["findings"][0]["severity"], "advisory");
    assert_eq!(
        run(d, "section_economy_check", &[".", "--enforce"], 1)["ok"],
        false
    );
    assert_eq!(
        run(
            d,
            "section-economy-check",
            &[".", "--enforce", "--max-sections", "7"],
            0
        )["ok"],
        true
    );
}
#[test]
fn style_metrics_sections_and_citations() {
    let t = tempdir().unwrap();
    let d = t.path();
    put(d, "example.tex", include_str!("../examples/mini_paper.tex"));
    put(
        d,
        "example.md",
        "# Findings\n\nThree findings were confirmed [1].\n~~~rust\n# ignored\n~~~",
    );
    let v = run(d, "style-metrics", &["."], 0);
    assert_eq!(v["documents"][0]["section_count"], 1);
    assert_eq!(v["documents"][1]["word_count"], 40);
    assert_eq!(v["sections"][2]["section"], "Introduction");
    assert_eq!(v["sections"][2]["citation_count"], 1);
}
#[test]
fn supplement_separates_local_evidence_from_inventory() {
    let t = tempdir().unwrap();
    let d = t.path();
    let data = "Result 1. See Table S1.";
    put(d, "evidence.txt", data);
    let file = json!({"path":"evidence.txt","sha256":format!("{:X}",Sha256::digest(data))});
    let mut v = json!({"schema_version":"1.0","main_manuscript":file,"supplementary_material":file,
        "claims":[{"claim_id":"c","main_text_locator":"Result 1","requires_supplement":true}],
        "items":[{"supplement_id":"t","kind":"table","scientific_role":"Effect size","supported_claim_ids":["c"],"main_text_locators":["Result 1"],"supplement_locators":["Table S1"],
        "publication_asset":file,"upload_artifact":file,"semantic_validation":{"status":"pass","rendered_surface_summary":"Read values","caption_summary":"Effect","review_receipt":file}}],
        "submission_inventory":[{"item_id":"a","required":true,"state":"ready","artifact":file}]});
    let check = |v: &Value, code| {
        put(d, "index.json", &v.to_string());
        run(
            d,
            "supplement-evidence-index",
            &["index.json", "--write-report", "report.json"],
            code,
        )
    };
    let pass = check(&v, 0);
    for name in ["index.json", "evidence.txt"] {
        let before = fs::read(d.join(name)).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_quilltrace"))
            .current_dir(d)
            .args([
                "supplement-evidence-index",
                "index.json",
                "--write-report",
                name,
            ])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2));
        assert_eq!(fs::read(d.join(name)).unwrap(), before);
    }
    assert_eq!(pass["signals"]["external_submission_ready"], false);
    assert_eq!(pass["signals"]["submission_inventory_complete"], true);
    v["submission_inventory"][0]["artifact"]["sha256"] = json!("0".repeat(64));
    let inventory = check(&v, 1);
    assert_eq!(
        inventory["signals"]["supplement_evidence_index_valid"],
        true
    );
    assert_eq!(inventory["signals"]["submission_inventory_complete"], false);
    v["items"][0]["supplement_locators"] = json!([""]);
    v["items"][0]["semantic_validation"]["review_receipt"]["path"] = json!("../outside.txt");
    let blocked = check(&v, 1);
    assert_eq!(blocked["item_results"][0]["valid"], false);
    assert_eq!(blocked["evidence_blockers"].as_array().unwrap().len(), 2);
}
fn docx(path: &Path) {
    let mut z = zip::ZipWriter::new(fs::File::create(path).unwrap());
    for (name, raw) in [
        ("[Content_Types].xml", "<Types/>"),
        (
            "word/document.xml",
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Readable example</w:t></w:r></w:p></w:body></w:document>"#,
        ),
    ] {
        z.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(raw.as_bytes()).unwrap();
    }
    z.finish().unwrap();
}
#[test]
fn english_submission_does_not_require_chinese_files_or_font_policy() {
    let t = tempdir().unwrap();
    let d = t.path();
    put(
        d,
        "cover_letter.en.md",
        &("The original manuscript is not under consideration elsewhere. ".to_owned()
            + &"A sample letter for the editor. ".repeat(12)),
    );
    for name in ["cover_letter.en.docx", "highlights.en.docx"] {
        docx(&d.join(name));
    }
    let missing = run(d, "submission_check", &["."], 1);
    assert_eq!(missing["findings"], json!(["highlights.en.md is missing."]));
    put(
        d,
        "highlights.en.md",
        "- New method [2024]\n- More findings\n- Third result",
    );
    let pass = run(d, "submission-check", &[".", "--write"], 0);
    assert_eq!(pass["language"], "en");
    assert!(pass["warnings"].to_string().contains("Times New Roman"));
    assert!(d.join("submission_check.md").is_file());
    let path = d.join("highlights.en.docx");
    let before = fs::read(&path).unwrap();
    let fixed = run(d, "submission-check", &[".", "--fix-fonts"], 0);
    assert!(!fixed["warnings"].to_string().contains("Times New Roman"));
    assert!(!fixed["warnings"].to_string().contains("page"));
    assert_eq!(
        fs::read(d.join("highlights.en.docx.bak_fonts")).unwrap(),
        before
    );
    let after = fs::read(&path).unwrap();
    run(d, "submission-check", &[".", "--fix-fonts"], 0);
    assert_eq!(fs::read(path).unwrap(), after);
    put(d, "highlights.en.md", "- First [1]\n- Second\n- TODO");
    let issues = run(d, "submission-check", &["."], 1)["findings"].to_string();
    assert!(issues.contains("citation") && issues.contains("TODO"));
}
#[test]
fn grouped_citations_language_and_strict_depth() {
    let t = tempdir().unwrap();
    let d = t.path();
    for file in [
        "research_dossier.md",
        "exemplar_learning_dossier.md",
        "citation_support_bank.md",
        "confirmed_motivation.md",
        "section_blueprints.md",
        "source_inventory.md",
    ] {
        put(d, file, "present");
    }
    put(d, "paper_spine_config.json", r#"{"workflow":"build_new"}"#);
    put(
        d,
        "final_paper/main.tex",
        r"数据流 $\rightarrow$ 检索 \cite{one, two}",
    );
    put(d, "final_paper/ref.bib", "@article{one, a}\n@book{two, b}");
    assert_eq!(run(d, "integrity-audit", &["."], 0)["blocked"], false);
    put(
        d,
        "paper_spine_config.json",
        r#"{"workflow":"build_new","review_policy":"strict"}"#,
    );
    put(
        d,
        "writing_rationale_matrix.md",
        "| id | why |\n|---|---|\n|1|x|\n|2|x|\n|3|x|",
    );
    put(
        d,
        "final_paper/main.tex",
        r"针对导师的审阅意见 \cite{one, missing}",
    );
    let data = run(d, "integrity-audit", &[".", "--write"], 1);
    assert!(data["dimensions"][1].to_string().contains("RSN-004"));
    assert!(data["dimensions"][3].to_string().contains("missing"));
    assert!(data["dimensions"][4].to_string().contains("PRL-001"));
    assert!(d.join("integrity_audit.md").is_file());
}
#[test]
fn chinese_translation_coverage_density_structure_and_manifest() {
    let t = tempdir().unwrap();
    let d = t.path();
    put(
        d,
        "paper_spine_config.json",
        r#"{"word_output":false,"translation_package":"zh"}"#,
    );
    let registry: Value = serde_json::from_str(include_str!("../src/artifacts.json")).unwrap();
    let mut manifest = String::new();
    for group in ["TRANSLATION_COMMON", "TRANSLATION_REWRITE"] {
        for entry in registry[group].as_array().unwrap() {
            let name = entry.as_str().unwrap();
            put(d, name, "中文");
            manifest += name;
            manifest += "\n";
        }
    }
    put(d, "translation_zh/manifest.md", &manifest);
    put(
        d,
        "translation_zh/full_paper_translation.zh.md",
        &("# 中文论文\n摘要 引言 方法 实验 结果 讨论 结论 图 表 图注 局限 致谢 附录\n".to_string()
            + &"方法基于对齐模型。".repeat(180)),
    );
    assert_eq!(run(d, "translate-guard", &["."], 0)["blocked"], false);
    put(
        d,
        "writing_rationale_matrix.md",
        "| A | B |\n|---|---|\n| 1 | 2 |",
    );
    put(d, "research_dossier.md", &"source ".repeat(200));
    put(d, "translation_zh/manifest.md", "未翻译");
    let issues = run(d, "translate-guard", &[".", "--write"], 1)["findings"].to_string();
    for id in ["STRUCT-001", "DENS-001", "MANIFEST-003"] {
        assert!(issues.contains(id));
    }
    assert!(d.join("translation_zh/translate_guard_report.md").is_file());
}
#[test]
fn editorial_pass_requires_completed_consistent_judgment() {
    let t = tempdir().unwrap();
    let d = t.path();
    put(
        d,
        "final_paper/main.tex",
        r"\section{Results} Demonstration.",
    );
    let brief = run(d, "structured-review", &[".", "--write"], 0);
    assert_eq!(brief["review_status"], "PENDING_EDITORIAL_REVIEW");
    let verify = |code| {
        run(
            d,
            "structured-review",
            &[".", "--validate", "structured_review.md"],
            code,
        )
    };
    assert_eq!(verify(1)["ok"], false);
    for (status, note, code) in [
        ("NOT READY", "", 1),
        ("PASS\n- Recommendation: Major Revision", "", 1),
        ("PASS", "An unresolved blocker invalidates the claim.", 1),
        ("PASS", "There are no unresolved blockers.", 0),
        (
            "PASS",
            "The manuscript is not submission-ready until authors provide their affiliations.",
            0,
        ),
    ] {
        put(
            d,
            "structured_review.md",
            &format!(
                "# Review\n- Review status: {status}\n\n## Editor synthesis\n\n{note} {}",
                "Manuscript assessment and rationale. ".repeat(10)
            ),
        );
        assert_eq!(verify(code)["ok"], code == 0);
    }
}
#[test]
fn dispatch_writes_a_plan_and_checks_independence() {
    let t = tempdir().unwrap();
    let d = t.path();
    put(
        d,
        "paper_spine_config.json",
        r#"{"review_policy":"strict","reviewer_persona":{"methods":"Test assumptions."}}"#,
    );
    put(
        d,
        "final_paper/main.tex",
        r"\section{Methods} Example \section{Conclusions} End.",
    );
    let plan = run(d, "structured-review", &[".", "--dispatch"], 0);
    assert_eq!(plan["status"], "dispatched");
    assert!(d.join("review_plan.json").is_file());
    assert!(
        fs::read_to_string(d.join("review_prompts/methods_reviewer.md"))
            .unwrap()
            .contains("Test assumptions.")
    );
    for role in ["methods", "contribution", "clarity"] {
        put(
            d,
            &format!("reviews/{role}_reviewer.md"),
            "The same response.",
        );
    }
    let failed = run(d, "structured-review", &[".", "--validate", "reviews"], 1);
    assert_eq!(failed["independence_score"], 0.);
    let review = run(d, "structured-review", &[".", "--write"], 0);
    assert_eq!(review["sections"], 2);
    assert_eq!(review["reviewers"].as_array().unwrap().len(), 3);
    put(
        d,
        "review.md",
        "Methods & Reproducibility Reviewer\nContribution & Novelty Reviewer\nStructure & Clarity Reviewer\nEditor Synthesis\nsupported by evidence",
    );
    assert_eq!(
        run(d, "structured-review", &[".", "--validate", "review.md"], 0)["ok"],
        true
    );
}

#[test]
fn chinese_diagnosis_is_explicitly_unverified_and_skips_local_sources() {
    let t = tempdir().unwrap();
    let d = t.path();
    let check = |options: &[&str], code| run(d, "citation-verification-zh", options, code);
    assert_eq!(check(&["."], 1)["diagnostic_status"], "FAIL");
    put(
        d,
        "citation_support_bank.md",
        "| 编号 | 文献 | 来源 |\n|---|---|---|\n| C1 | 王小明，关于数据的研究。《示例期刊》，2022 年。DOI: 10.1234/example | 本地 |\n| C2 | 信息缺失 | 公开 |",
    );
    for args in [&[".", "--write"], &[".", "--online"]] {
        let v = check(args, 0);
        assert_eq!(v["complete_verification"], false);
        assert_eq!(v["diagnostic_status"], "WARN");
        assert_eq!(v["verified"], 0);
        assert_eq!(v["fake"], 0);
        assert_eq!(v["suspicious"], 1);
        assert_eq!(v["incomplete"], 1);
        assert_eq!(v["checked_count"], 0);
        assert_eq!(v["entries"][0]["lookup"], "local");
    }
    assert!(d.join("citation_verification_zh.md").is_file());
}
