//! Public offline venue profiles, writing checks and assembly gates.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};

const EXE: &str = env!("CARGO_BIN_EXE_quilltrace");
const SAMPLE: &str = include_str!("../examples/venues/paired.tex");
const BAD: &str = include_str!("../examples/venues/violations.md");
const ONE: &str = "plos-one";
const COMP: &str = "plos-computational-biology";
const SR: &str = "scientific-reports";

fn run(root: &Path, args: &[&str], ok: bool) -> Value {
    let mut cmd = Command::new(EXE);
    cmd.current_dir(root).arg("publication-cycle").args(args);
    if args[0] != "venue-profile" {
        cmd.arg("--json");
    }
    let out = cmd.output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(if ok { 0 } else { 1 }),
        "{args:?}: {out:?}"
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
fn profile(root: &Path, name: &str) -> Value {
    let profile = run(root, &["venue-profile", name], true);
    let original =
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("examples/venues/{name}.json"));
    assert_eq!(
        profile,
        serde_json::from_slice::<Value>(&fs::read(original).unwrap()).unwrap()
    );
    fs::write(root.join("profile.json"), profile.to_string()).unwrap();
    profile
}
fn check(root: &Path, name: &str, src: &str, ok: bool) -> Value {
    fs::write(root.join(name), src).unwrap();
    run(root, &["rules-check", "profile.json", name], ok)
}
fn rule<'a>(result: &'a Value, id: &str) -> &'a Value {
    result["details"]["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .unwrap()
}
fn sha(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data))
}

#[test]
fn dated_offline_profiles_differentiate_writing_from_submission() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for venue in [ONE, COMP, SR] {
        profile(root, venue);
        let p = run(root, &["profile-check", "profile.json"], true);
        assert_eq!(p["details"]["compliance_coverage_count"], 9);
        assert_eq!(p["details"]["submission_stage"], "initial");
        let good = check(root, "main.tex", SAMPLE, true);
        assert_eq!(rule(&good, "venue_review")["status"], "deferred_to_final");
        assert_eq!(good["details"]["external_action_authorized"], false);
        let bad = check(root, "bad.md", BAD, false);
        assert_eq!(rule(&bad, "abstract-citations")["observed"], 1);
        assert_eq!(rule(&bad, "abstract-citations")["blocking"], true);
        if venue == SR {
            assert_eq!(rule(&bad, "keywords")["observed"], 7);
            assert_eq!(rule(&bad, "abstract-headings")["observed"], 1);
            assert_eq!(rule(&bad, "data")["blocking"], true);
        } else {
            assert_eq!(rule(&bad, "opening")["blocking"], true);
        }
        let missing = run(
            root,
            &[
                "rules-check",
                "profile.json",
                "main.tex",
                "--phase",
                "final",
            ],
            false,
        );
        assert_eq!(
            rule(&missing, "venue_review")["status"],
            "needs_author_confirmation"
        );
    }
}

#[test]
fn plos_integer_boundaries_include_spaces_and_stop_at_the_next_section() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let title = format!("{} {}", "A".repeat(100), "B".repeat(100));
    let short = "S".repeat(71);
    let md = format!(
        "# {title}\nShort title: {short}\n## Abstract\nBrief.\n## Author Summary\n{}\n## Introduction\nMany words here are not part of the summary.",
        "study ".repeat(149)
    );
    profile(root, ONE);
    let one = check(root, "paper.md", &md, true);
    assert_eq!(rule(&one, "title-length")["observed"], 201);
    profile(root, COMP);
    let comp = check(root, "paper.md", &md, false);
    for id in ["title-length", "short_title-length", "summary-min"] {
        assert_eq!(rule(&comp, id)["blocking"], true);
    }
    assert_eq!(rule(&comp, "summary-min")["observed"], 149);
    for n in [150, 200, 201] {
        let src = format!(
            "# Title\nShort title: Short\n## Abstract\nBrief.\n## Author Summary\n{}\n## Introduction\nText.",
            "study ".repeat(n)
        );
        let a = check(root, "paper.md", &src, n <= 200);
        assert_eq!(rule(&a, "summary-max")["observed"], n);
    }
}

#[test]
fn tex_alerts_include_inline_markers_and_venue_specific_display_counts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let src = SAMPLE
        .replace(
            "We use",
            r"\parencite[3]{abc} \includegraphics{plot.png} We use",
        )
        .replace("A shared", r"\footnote{demo} A shared")
        .replace(
            r"\end{document}",
            &format!(
                "{}{}{}",
                r"\begin{figure*}Image\end{figure*}".repeat(4),
                r"\begin{table}Grid\end{table}".repeat(5),
                r"\end{document}"
            ),
        );
    profile(root, SR);
    let a = check(root, "paper.tex", &src, false);
    assert_eq!(rule(&a, "abstract-citations")["observed"], 1);
    assert_eq!(rule(&a, "abstract-graphics")["blocking"], true);
    assert_eq!(rule(&a, "display-items")["observed"], 9);
    assert_eq!(rule(&a, "footnotes")["observed"], 1);
    let long = SAMPLE.replace("We use", &"long ".repeat(210));
    let a = check(root, "paper.tex", &long, true);
    assert_eq!(rule(&a, "abstract-length")["status"], "advisory_fail");
    profile(root, ONE);
    assert_eq!(
        rule(&check(root, "paper.tex", &src, false), "graphics")["blocking"],
        true
    );
    let long = SAMPLE.replace("We use", &"long ".repeat(301));
    assert_eq!(
        rule(&check(root, "paper.tex", &long, false), "abstract-length")["blocking"],
        true
    );
}

// Generate one or two syntactically valid blank pages without a network or renderer.
fn pdf(pages: usize) -> String {
    use std::fmt::Write as _;
    let mut pdf = "%PDF-1.4\n".to_owned();
    let mut offsets = String::new();
    let kids = (3..3 + pages)
        .map(|n| format!("{n} 0 R"))
        .collect::<Vec<_>>()
        .join(" ");
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {pages} >>"),
    ];
    objects.extend((0..pages).map(|_| {
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 500 500] /Resources << >> >>".to_owned()
    }));
    let size = objects.len() + 1;
    for (i, object) in objects.iter().enumerate() {
        writeln!(offsets, "{:010} 00000 n ", pdf.len()).unwrap();
        writeln!(pdf, "{} 0 obj\n{object}\nendobj", i + 1).unwrap();
    }
    let xref = pdf.len();
    writeln!(pdf,"xref\n0 {size}\n0000000000 65535 f \n{offsets}trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF").unwrap();
    pdf
}

#[test]
fn plos_letter_pages_block_missing_tools_and_oversized_letters() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let p = profile(root, ONE);
    let writing = check(root, "main.tex", SAMPLE, true);
    assert_eq!(
        rule(&writing, "letter-pages")["status"],
        "deferred_to_final"
    );
    let installed = Command::new("pdfinfo").arg("-v").output().is_ok();
    for n in [1, 2] {
        let content = pdf(n);
        fs::write(root.join("letter.pdf"), &content).unwrap();
        let plan = json!({"schema_version":"1.0","project_root":".","target_name":p["target"]["name"],
            "target_profile_sha256":sha(p.to_string()),"items":[{"requirement_id":"cover","status":"ready","source_path":"letter.pdf","source_sha256":sha(content)}],
            "compliance_inputs":{"manuscript_path":"main.tex","expanded_sha256":writing["details"]["expanded_sha256"],"short_title":"Translation"}});
        fs::write(root.join("plan.json"), plan.to_string()).unwrap();
        let report = run(
            root,
            &[
                "rules-check",
                "profile.json",
                "main.tex",
                "--phase",
                "final",
                "--plan",
                "plan.json",
            ],
            false,
        );
        assert_eq!(rule(&report, "short_title-length")["observed"], 11);
        let pages = rule(&report, "letter-pages");
        if installed {
            assert_eq!(pages["observed"], n);
            assert_eq!(pages["blocking"], n > 1);
        } else {
            assert_eq!(pages["status"], "pending");
            assert_eq!(pages["blocking"], true);
        }
    }
}

#[test]
fn initial_plan_requires_confirmations_current_source_and_actual_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut p = profile(root, SR);
    let writing = check(root, "paper.tex", SAMPLE, true);
    let mut confirmations = vec![];
    for r in p["compliance"]["rules"].as_array().unwrap() {
        if let Some(id) = r["confirmation_id"].as_str() {
            confirmations.push(json!({"id":id,"status":"confirmed"}));
        }
    }
    for id in [
        "target_selected",
        "author_identity_and_order",
        "declarations_approved",
        "exclusive_submission",
    ] {
        confirmations.push(json!({"id":id,"status":"confirmed"}));
    }
    fs::write(root.join("receipt.txt"), "Local test only").unwrap();
    let items = ["paper", "cover"].map(|id| {
        let content = pdf(if id == "paper" { 2 } else { 1 });
        let name = format!("{id}.pdf");
        fs::write(root.join(&name), &content).unwrap();
        json!({"requirement_id":id,"status":"ready","source_path":name,"source_sha256":sha(content),
          "validation_receipts":[{"path":"receipt.txt","sha256":sha("Local test only")}]})
    });
    let mut plan = json!({"schema_version":"1.0","project_root":".","target_name":p["target"]["name"],
        "target_profile_sha256":sha(p.to_string()),"items":items,"author_confirmations":confirmations,
        "compliance_inputs":{"manuscript_path":"paper.tex","expanded_sha256":writing["details"]["expanded_sha256"]}});
    fs::write(root.join("plan.json"), plan.to_string()).unwrap();
    let args = [
        "rules-check",
        "profile.json",
        "paper.tex",
        "--phase",
        "final",
        "--plan",
        "plan.json",
    ];
    let blocked = run(root, &args, false);
    assert!(blocked["findings"].to_string().contains("conditional item"));
    p["package_requirements"][2]["condition_status"] = json!("not_applicable");
    plan["target_profile_sha256"] = json!(sha(p.to_string()));
    fs::write(root.join("profile.json"), p.to_string()).unwrap();
    fs::write(root.join("plan.json"), plan.to_string()).unwrap();
    let pass = run(root, &args, true);
    assert_eq!(
        pass["details"]["checked_package_sha256"]["paper"],
        plan["items"][0]["source_sha256"]
    );
    run(
        root,
        &["assemble", "profile.json", "plan.json", "confirmed"],
        true,
    );
    assert!(root.join("confirmed/submission_bundle.zip").is_file());
    fs::write(
        root.join("paper.tex"),
        SAMPLE.replace("translation", "shift"),
    )
    .unwrap();
    assert!(
        run(root, &args, false)["findings"]
            .to_string()
            .contains("expanded_sha256")
    );
    fs::write(root.join("paper.tex"), SAMPLE).unwrap();
    fs::write(root.join("paper.pdf"), vec![0u8; 3000001]).unwrap();
    let stale = run(root, &args, false);
    assert!(stale["findings"].to_string().contains("source_sha256"));
    assert_eq!(rule(&stale, "combined-pdf")["blocking"], true);
    run(
        root,
        &["assemble", "profile.json", "plan.json", "stale"],
        false,
    );
    assert!(!root.join("stale/submission_bundle.zip").exists());
}

#[test]
fn journal_audit_counts_only_active_conditional_tex_and_preserves_its_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    profile(root, ONE);
    let src = SAMPLE.replacen(
        "We use",
        r"\input{mode}\ifdraft\cite{draft}\else\ifnum\Edition=2 We use\else\input{missing}\fi\fi",
        1,
    );
    fs::write(
        root.join("mode.tex"),
        r"\newif\ifdraft\draftfalse\def\Edition{2}",
    )
    .unwrap();
    let clean = check(root, "main.tex", &src, true);
    assert_eq!(rule(&clean, "abstract-citations")["observed"], 0);
    assert_eq!(clean["details"]["tex_inputs"][0]["path"], "mode.tex");
    fs::write(
        root.join("mode.tex"),
        r"\newif\ifdraft\drafttrue\def\Edition{2}",
    )
    .unwrap();
    let cited = check(root, "main.tex", &src, false);
    assert_eq!(rule(&cited, "abstract-citations")["observed"], 1);
    assert_ne!(
        cited["details"]["expanded_sha256"],
        clean["details"]["expanded_sha256"]
    );
}
