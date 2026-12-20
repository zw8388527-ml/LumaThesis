//! Public offline venue profiles, writing checks and assembly gates.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};

const EXE: &str = env!("CARGO_BIN_EXE_lumathesis");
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

const EXTENDED: &str = include_str!("../examples/venues/submission.tex");

#[test]
fn four_additional_profiles_check_drafts_and_never_auto_approve() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    for venue in ["ieee-access", "jmlr", "bioinformatics", "pnas"] {
        profile(d, venue);
        let report = run(d, &["profile-check", "profile.json"], true);
        assert_eq!(report["details"]["compliance_coverage_count"], 9);
        let ok = check(d, "main.tex", EXTENDED, true);
        assert_eq!(rule(&ok, "venue_review")["status"], "deferred_to_final");
        assert_eq!(rule(&ok, "required-files")["status"], "deferred_to_final");
        let bad = check(
            d,
            "bad.md",
            include_str!("../examples/venues/incomplete.md"),
            false,
        );
        assert_eq!(rule(&bad, "abstract-present")["blocking"], true);
        let final_without_plan = run(
            d,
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
            rule(&final_without_plan, "required-files")["blocking"],
            true
        );
        assert_eq!(
            rule(&final_without_plan, "venue_review")["status"],
            "needs_author_confirmation"
        );
    }
}

#[test]
fn access_portal_keywords_and_the_checked_source_are_independent_of_pdf() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let p = profile(d, "ieee-access");
    for n in [2, 3, 10, 11] {
        let terms = (0..n)
            .map(|i| format!("term {i}"))
            .collect::<Vec<_>>()
            .join(", ");
        let src = format!(
            r"\title{{A title}}\begin{{abstract}}Text\end{{abstract}}\begin{{IEEEkeywords}}{terms}\end{{IEEEkeywords}}\bibliography{{refs}}\begin{{IEEEbiographynophoto}}{{Author}}Bio.\end{{IEEEbiographynophoto}}"
        );
        let a = check(d, "access.tex", &src, (3..=10).contains(&n));
        assert_eq!(rule(&a, "keywords-min")["observed"], n);
        assert_eq!(rule(&a, "biographies")["status"], "advisory_pass");
    }
    let paper = pdf(1);
    fs::write(d.join("draft.pdf"), &paper).unwrap();
    let manuscript = "# Title\n## Abstract\nText";
    let draft = check(d, "draft.md", manuscript, true);
    assert_eq!(rule(&draft, "keywords-min")["status"], "deferred_to_final");
    fs::write(d.join("wrong.tex"), EXTENDED).unwrap();
    let plan = json!({"schema_version":"1.0","project_root":".","target_name":p["target"]["name"],
        "target_profile_sha256":sha(p.to_string()),"items":[
            {"requirement_id":"paper","status":"ready","source_path":"draft.pdf","source_sha256":sha(&paper)},
            {"requirement_id":"source","status":"ready","source_path":"wrong.tex","source_sha256":sha(EXTENDED)}],
        "compliance_inputs":{"manuscript_path":"draft.md","expanded_sha256":draft["details"]["expanded_sha256"],
            "submission_keywords":["ranking","scores","mathematics"]}});
    fs::write(d.join("plan.json"), plan.to_string()).unwrap();
    let result = run(
        d,
        &[
            "rules-check",
            "profile.json",
            "draft.md",
            "--plan",
            "plan.json",
            "--phase",
            "final",
        ],
        false,
    );
    assert_eq!(rule(&result, "keywords-min")["observed"], 3);
    assert_eq!(rule(&result, "paper-bytes")["observed"], paper.len());
    assert_eq!(rule(&result, "required-files")["status"], "pass");
    assert!(result["findings"].to_string().contains("source upload"));
}

#[test]
fn pnas_significance_statement_lengths_exclude_the_next_section() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    profile(d, "pnas");
    for n in [0, 1, 120, 121] {
        let s = "word ".repeat(n);
        let md = format!(
            "# Title\nKeywords: a; b; c\n## Abstract\nText.\n## Significance Statement\n{s}\n## Introduction\nUncounted next paragraph."
        );
        let tex = format!(
            r"\title{{Title}}\keywords{{a | b | c}}\begin{{abstract}}Text.\end{{abstract}}\significancestatement{{{s}}}\section{{Introduction}}Uncounted next paragraph."
        );
        for (name, src) in [("paper.md", md), ("paper.tex", tex)] {
            let report = check(d, name, &src, (1..=120).contains(&n));
            assert_eq!(rule(&report, "significance-max")["observed"], n);
            assert_eq!(rule(&report, "keywords-min")["observed"], 3);
        }
    }
    for n in [250, 251] {
        let md = format!(
            "# Title\nKeywords: a, b, c\n## Abstract\n{}\n## Significance Statement\nBrief.",
            "term ".repeat(n)
        );
        let report = check(d, "paper.md", &md, n <= 250);
        assert_eq!(rule(&report, "abstract-length")["observed"], n);
    }
}

#[test]
fn bioinformatics_abstract_advice_is_separate_from_blocking_rules() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    profile(d, "bioinformatics");
    let good = check(d, "main.tex", EXTENDED, true);
    assert_eq!(rule(&good, "abstract-parts")["status"], "advisory_pass");
    let md = "# Study\n## Abstract\n### Motivation\nQuestion.\n### Results\nObservations.\n### Availability and implementation\nDetails.\n### Contact\nAddress.\n### Supplementary information\nNone.\n## Data availability\nStatement.";
    assert_eq!(
        rule(&check(d, "main.md", md, true), "abstract-parts")["status"],
        "advisory_pass"
    );
    let bad = md
        .replace("### Results", "### Counterresults")
        .replace("Question.", &"long ".repeat(151));
    let report = check(d, "main.md", &bad, true);
    assert_eq!(
        rule(&report, "abstract-parts")["observed"]["first_out_of_order_or_missing"],
        "Results"
    );
    assert_eq!(rule(&report, "abstract-length")["status"], "advisory_fail");
}

#[test]
fn jmlr_uses_five_terms_and_requires_a_letter_justification_over_fifty_pages() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let p = profile(d, "jmlr");
    for (terms, title, words, ok) in [
        ("a,b,c,d,e", 50, 200, true),
        ("a,b,c,d", 50, 200, false),
        ("a,b,c,d,e,f", 50, 200, false),
        ("a,b,c,d,e", 51, 200, false),
        ("a,b,c,d,e", 50, 201, false),
    ] {
        let src = format!(
            r"\title{{Title}}\ShortHeadings{{{}}}{{Authors}}\abstract{{{}}}\begin{{keywords}}{terms}\end{{keywords}}",
            "A".repeat(title),
            "word ".repeat(words)
        );
        let report = check(d, "draft.tex", &src, ok);
        assert_eq!(
            rule(&report, "keywords-exact")["observed"],
            terms.split(',').count()
        );
        assert_eq!(rule(&report, "running-title")["observed"], title);
    }
    let draft = check(d, "main.tex", EXTENDED, true);
    let installed = Command::new("pdfinfo").arg("-v").output().is_ok();
    for (n, confirm, expect) in [
        (50, false, "not_applicable"),
        (51, false, "needs_author_confirmation"),
        (51, true, "pass"),
    ] {
        let paper = pdf(n);
        fs::write(d.join("paper.pdf"), &paper).unwrap();
        let plan = json!({"schema_version":"1.0","project_root":".","target_name":p["target"]["name"],
            "target_profile_sha256":sha(p.to_string()),"items":[{"requirement_id":"paper","status":"ready","source_path":"paper.pdf","source_sha256":sha(paper)}],
            "author_confirmations":[{"id":"length-justification","status":if confirm{"confirmed"}else{"pending"}}],
            "compliance_inputs":{"manuscript_path":"main.tex","expanded_sha256":draft["details"]["expanded_sha256"],"short_title":"Example"}});
        fs::write(d.join("plan.json"), plan.to_string()).unwrap();
        let report = run(
            d,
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
        let result = rule(&report, "length-justification");
        assert_eq!(result["status"], if installed { expect } else { "pending" });
        assert_eq!(result["blocking"], !installed || (n > 50 && !confirm));
    }
}

const LETTERS: &str = include_str!("../examples/venues/letters.tex");
const ASTRONOMY: &str = include_str!("../examples/venues/astronomy.tex");
const SOFTWARE: &str = include_str!("../examples/venues/paper.md");
const SOFTWARE_BIB: &str = include_str!("../examples/venues/paper.bib");
const DISCIPLINES: &str = include_str!("../examples/venues/disciplines.tex");
const NOTES: &str = include_str!("../examples/venues/notes.tex");
const STATISTICS: &str = include_str!("../examples/venues/statistics.tex");

fn reviewed(root: &Path, venue: &str) -> Value {
    let mut p = profile(root, venue);
    let tested = run(root, &["profile-check", "profile.json"], true);
    assert_eq!(tested["details"]["compliance_coverage_count"], 9);
    let bad = check(
        root,
        "bad.md",
        include_str!("../examples/venues/incomplete.md"),
        false,
    );
    let (filename, sample) = match venue {
        "joss" => ("paper.md", SOFTWARE),
        "prl" | "prb" | "jamia-open" => ("example.tex", LETTERS),
        "aanda" => ("example.tex", ASTRONOMY),
        "jss" => ("statistics.tex", STATISTICS),
        "rnaas" | "biogeosciences" | "plos-medicine" | "conservation-physiology" => {
            ("notes.tex", NOTES)
        }
        _ => ("example.tex", DISCIPLINES),
    };
    assert_eq!(
        rule(
            &bad,
            if venue == "joss" {
                "metadata"
            } else {
                "abstract-present"
            }
        )["blocking"],
        true
    );
    let draft = check(root, filename, sample, true);
    assert_eq!(rule(&draft, "venue_review")["status"], "deferred_to_final");
    assert_eq!(
        rule(&draft, "required-files")["status"],
        "deferred_to_final"
    );

    // Artificial approvals and empty PDF pages are for the packaging test only.
    let mut confirmations: Vec<_> = p["compliance"]["rules"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["confirmation_id"].as_str())
        .map(|id| json!({"id":id,"status":"confirmed"}))
        .collect();
    for id in [
        "target_selected",
        "author_identity_and_order",
        "declarations_approved",
        "exclusive_submission",
    ] {
        confirmations.push(json!({"id":id,"status":"confirmed"}));
    }
    fs::write(root.join("receipt.txt"), "Local regression test").unwrap();
    let mut items = Vec::new();
    for req in p["package_requirements"].as_array_mut().unwrap() {
        if req["disposition"] == "conditional" {
            req["condition_status"] = json!("not_applicable");
            continue;
        }
        let id = req["id"].as_str().unwrap();
        let (name, body) = match (venue, id) {
            ("apjl" | "joss" | "rnaas", "paper") => (filename, sample.to_owned()),
            ("jss", "software") => (
                "study.R",
                "runs <- function(x) sum(x > 5 & !c(FALSE, head(x > 5, -1)))\n".to_owned(),
            ),
            ("jss", "replication") => (
                "replicate.R",
                "source('study.R')\nstopifnot(runs(c(2, 7, 6, 3)) == 1)\n".to_owned(),
            ),
            ("plos-medicine", "cover") => ("letter.pdf", pdf(1)),
            ("joss", "bibliography") => ("paper.bib", SOFTWARE_BIB.to_owned()),
            (_, "graphical") => ("graphic.pdf", pdf(1)),
            _ => ("paper.pdf", pdf(2)),
        };
        fs::write(root.join(name), &body).unwrap();
        items.push(json!({"requirement_id":id,"source_path":name,"status":"ready","source_sha256":sha(body),
              "output_name":if id=="graphical" {"graphical_abstract.pdf"} else {name},
              "validation_receipts":[{"path":"receipt.txt","sha256":sha("Local regression test")}]}));
    }
    fs::write(root.join("profile.json"), p.to_string()).unwrap();
    json!({"schema_version":"1.0","project_root":".","target_name":p["target"]["name"],"target_profile_sha256":sha(p.to_string()),
        "author_confirmations":confirmations, "items":items,
        "compliance_inputs":{"manuscript_path":filename,"expanded_sha256":draft["details"]["expanded_sha256"],
        "short_summary":"Two bright readings belong to one event.",
        "rnaas_counts":{"title":8,"abstract":100,"text":1300,"headings":15,"captions":42,"acknowledgements":5,"references":30},
        "aps_counts":{"text_words":3000,"single_equation_rows":1,"double_equation_rows":1,"figures":[{"columns":1,"width":2,"height":1},{"columns":2,"width":2,"height":1}],"tables":[{"columns":1,"lines":1},{"columns":2,"lines":1}]},
        "short_title":"Offset example", "publication_counts":{"words":4500,"figures":2,"tables":1}}})
}

fn inspect_plan(root: &Path, plan: &Value, ok: bool) -> Value {
    fs::write(root.join("plan.json"), plan.to_string()).unwrap();
    run(
        root,
        &[
            "rules-check",
            "profile.json",
            plan["compliance_inputs"]["manuscript_path"]
                .as_str()
                .unwrap(),
            "--phase",
            "final",
            "--plan",
            "plan.json",
        ],
        ok,
    )
}

#[test]
fn discipline_profiles_check_all_nine_areas_and_recheck_the_packaged_files() {
    for venue in [
        "apjl",
        "grl",
        "nucleic-acids-research",
        "nature-communications",
        "prl",
        "prb",
        "aanda",
        "jamia-open",
        "joss",
        "jss",
        "rnaas",
        "biogeosciences",
        "plos-medicine",
        "conservation-physiology",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let plan = reviewed(d, venue);
        let report = inspect_plan(d, &plan, true);
        assert_eq!(report["details"]["external_action_authorized"], false);
        run(
            d,
            &["assemble", "profile.json", "plan.json", "confirmed"],
            true,
        );
        assert!(d.join("confirmed/submission_bundle.zip").is_file());
    }
}

#[test]
fn grl_bounds_count_characters_per_point_and_words_in_the_correct_sections() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    profile(d, "grl");
    for (n, length, words, summary, ok) in [
        (1, 140, 149, 200, true),
        (4, 140, 149, 200, false),
        (3, 141, 149, 200, false),
        (2, 140, 150, 200, false),
        (3, 140, 149, 201, false),
    ] {
        let pt = format!("{} é", "A".repeat(length - 2));
        let md = format!(
            "# Sample\n## Key Points\n{}## Abstract\n{}\n## Plain Language Summary\n{}\n## Open Research\nSource information.",
            format!("- {pt}\n").repeat(n),
            "word ".repeat(words),
            "word ".repeat(summary)
        );
        let tex = format!(
            r"\title{{Sample}}\begin{{keypoints}}{}\end{{keypoints}}\begin{{abstract}}{}\end{{abstract}}\section*{{Plain Language Summary}}{}\section*{{Open Research}}Source information.",
            format!(r"\item \textbf{{{pt}}}").repeat(n),
            "word ".repeat(words),
            "word ".repeat(summary)
        );
        for (name, src) in [("main.md", md), ("main.tex", tex)] {
            let report = check(d, name, &src, ok);
            assert_eq!(rule(&report, "points-max")["observed"], n);
            assert_eq!(rule(&report, "point-length")["observed"], length);
            assert_eq!(rule(&report, "plain-max")["observed"], summary);
            assert_eq!(rule(&report, "abstract-length")["observed"], words);
        }
    }
}

#[test]
fn grl_units_preserve_fractional_overflow_and_require_verified_input_counts() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let mut plan = reviewed(d, "grl");
    for (words, status) in [
        (json!(4500), "pass"),
        (json!(4501), "fail"),
        (json!(-1), "pending"),
        (json!(0), "pending"),
        (json!(1.1), "pending"),
        (json!(null), "pending"),
    ] {
        plan["compliance_inputs"]["publication_counts"]["words"] = words.clone();
        let report = inspect_plan(d, &plan, status == "pass");
        let units = rule(&report, "publication-units");
        assert_eq!(units["status"], status);
        if words == 4501 {
            assert_eq!(units["observed"], 12.002);
        }
    }
}

#[test]
fn nar_checks_actual_graphic_upload_name_and_standard_issue_abstract() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let mut plan = reviewed(d, "nucleic-acids-research");
    let ok = inspect_plan(d, &plan, true);
    assert_eq!(rule(&ok, "graphic-name")["observed"], "graphical_abstract");
    for wrong in [
        "picture.pdf",
        "nested/graphical_abstract.pdf",
        "graphical_abstract.exe",
    ] {
        plan["items"][1]["output_name"] = json!(wrong);
        assert_eq!(
            rule(&inspect_plan(d, &plan, false), "graphic-name")["blocking"],
            true
        );
    }
    plan["items"].as_array_mut().unwrap().pop();
    let report = inspect_plan(d, &plan, false);
    assert_eq!(
        rule(&report, "required-files")["observed"]["missing"],
        json!(["graphical"])
    );
    for sep in ["\n\n", r"\par "] {
        let src = DISCIPLINES.replace(
            "separation.",
            &format!(r"separation.{sep}\url{{https://example.org}}"),
        );
        let report = check(d, "paper.tex", &src, false);
        assert_eq!(rule(&report, "abstract-urls")["observed"], 1);
        assert_eq!(rule(&report, "abstract-paragraphs")["observed"], 2);
    }
}

#[test]
fn apjl_estimates_maximum_panels_per_figure_and_counts_deluxe_tables() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    profile(d, "apjl");
    for (panels, short, ok) in [(9, 44, true), (10, 44, true), (10, 45, false)] {
        let tex = format!(
            r"\documentclass[linenumbers]{{aastex7}}\title{{Test}}\shorttitle{{{}}}\begin{{abstract}}Text.\end{{abstract}}\begin{{figure*}}\plottwo{{a}}{{b}}{}\end{{figure*}}\begin{{figure}}\plotone{{c}}\end{{figure}}{}",
            "A".repeat(short),
            r"\plotone{d}".repeat(panels - 2),
            r"\begin{deluxetable*}Data\end{deluxetable*}".repeat(4)
        );
        let report = check(d, "paper.tex", &tex, ok);
        assert_eq!(rule(&report, "line-numbers")["observed"], 1);
        assert_eq!(rule(&report, "figure-panels")["observed"], panels);
        assert_eq!(
            rule(&report, "figure-panels")["status"],
            if panels == 9 {
                "advisory_pass"
            } else {
                "advisory_fail"
            }
        );
        assert_eq!(rule(&report, "display-items")["observed"], 6);
        assert_eq!(rule(&report, "running-title")["observed"], short);
    }
}

#[test]
fn nature_communications_counts_nested_methods_and_keeps_editorial_advice_optional() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    profile(d, "nature-communications");
    let draft = format!(
        "# {}\n## Abstract\n{}\n## Methods\nSmall example.\n### Detail\n{}\n## Data Availability\nExcluded text.",
        "Title ".repeat(16),
        "study ".repeat(151),
        "method ".repeat(2999)
    );
    let report = check(d, "paper.md", &draft, true);
    for (id, n) in [
        ("title-length", 16),
        ("abstract-length", 151),
        ("methods-estimate", 3001),
    ] {
        assert_eq!(rule(&report, id)["observed"], n);
        assert_eq!(rule(&report, id)["status"], "advisory_fail");
    }
    assert_eq!(rule(&report, "combined-pdf")["limit"], 30_000_000);
}

#[test]
fn aps_letters_apply_the_column_sensitive_formula_without_rounding() {
    for (venue, limit) in [("prl", 3750), ("prb", 4500)] {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        let mut plan = reviewed(d, venue);
        let draft = check(d, "draft.tex", LETTERS, true);
        assert_eq!(rule(&draft, "aps-length")["status"], "deferred_to_final");
        // 48 in displayed equations, 95 + 340 in figures, 19.5 + 39 in tables.
        for (words, ok) in [(limit - 542, true), (limit - 541, false)] {
            plan["compliance_inputs"]["aps_counts"]["text_words"] = json!(words);
            let report = inspect_plan(d, &plan, ok);
            let r = rule(&report, "aps-length");
            assert_eq!(r["observed"], f64::from(words) + 541.5);
            assert_eq!(r["blocking"], !ok);
        }
        let key = "aps_counts";
        plan["compliance_inputs"][key]["text_words"] = json!(1000);
        for (field, bad) in [
            ("tables", json!([{"columns":1,"lines":-2}])),
            ("figures", json!([{"columns":1,"width":0,"height":2}])),
            ("figures", json!([{"columns":3,"width":1,"height":2}])),
            ("single_equation_rows", json!(1.5)),
            ("double_equation_rows", Value::Null),
        ] {
            let mut altered = plan.clone();
            altered["compliance_inputs"][key][field] = bad;
            assert_eq!(
                rule(&inspect_plan(d, &altered, false), "aps-length")["status"],
                "pending"
            );
        }
        plan["compliance_inputs"]
            .as_object_mut()
            .unwrap()
            .remove(key);
        assert_eq!(
            rule(&inspect_plan(d, &plan, false), "aps-length")["status"],
            "pending"
        );
    }
}

#[test]
fn aps_distinguishes_inline_math_from_abstract_displays() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    profile(d, "prl");
    let input = r"\title{Test}\begin{abstract}Inline $x$, \[x\], $$y$$ and \begin{align*}z\end{align*}.\end{abstract}";
    let report = check(d, "example.tex", input, true);
    let r = rule(&report, "abstract-displays");
    assert_eq!(r["observed"], 3);
    assert_eq!(r["status"], "advisory_fail");
}

#[test]
fn astronomy_counts_all_five_arguments_and_keeps_hyphenated_keywords() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    profile(d, "aanda");
    for (n, ok) in [(297, true), (298, false)] {
        let src = format!(
            r"\title{{Example}}\abstract{{}} {{One}} {{\emph{{Two}}}} {{Three}} {{{}}} \keywords{{x-ray - b - c - d - e - f}}",
            "word ".repeat(n)
        );
        let report = check(d, "t.tex", &src, ok);
        assert_eq!(rule(&report, "abstract-length")["observed"], n + 3);
        assert_eq!(rule(&report, "keywords")["observed"], 6);
    }
    let one = check(d, "t.tex", r"\title{Test}\abstract{Short.}", true);
    assert_eq!(rule(&one, "abstract-form")["observed"], 1);
    for args in [
        "{First}{Two}",
        "{}{Aim}{}{Result}{}",
        "{}{Aim}{Method}{Result}{}{}",
    ] {
        let report = check(
            d,
            "t.tex",
            &format!(r"\title{{Test}}\abstract{args}"),
            false,
        );
        assert_eq!(rule(&report, "abstract-form")["blocking"], true);
    }
    let bad = check(
        d,
        "t.tex",
        r"\title{Test}\abstract{}{Aim}{Method}{Result}{\cite{late}}\keywords{a - b - c - d - e - f - g}",
        false,
    );
    assert_eq!(rule(&bad, "abstract-citations")["observed"], 1);
    assert_eq!(rule(&bad, "keywords")["observed"], 7);
}

#[test]
fn informatics_profile_separates_review_advice_and_hard_limits() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    profile(d, "jamia-open");
    let base = check(d, "base.tex", LETTERS, true);
    assert_eq!(rule(&base, "abstract-headings")["status"], "advisory_pass");
    for (n, ok) in [(0, true), (1, false)] {
        let src = format!(
            r"\title{{T}}\keywords{{a,b,c,d,e{}}}\begin{{abstract}}{}\end{{abstract}}\section{{Lay Summary}}{}{}{}",
            if ok { "" } else { ",f" },
            "word ".repeat(250 + n),
            "word ".repeat(201),
            r"\begin{figure*}x\end{figure*}".repeat(6 + n),
            r"\begin{table*}x\end{table*}".repeat(4 + n)
        );
        let report = check(d, "test.tex", &src, ok);
        for id in ["abstract-length", "keywords", "figures-max", "tables-max"] {
            assert_eq!(rule(&report, id)["blocking"], !ok);
        }
        assert_eq!(
            rule(&report, "abstract-headings")["status"],
            "advisory_fail"
        );
        assert_eq!(rule(&report, "lay-summary")["status"], "advisory_fail");
    }
}

#[test]
fn software_paper_requires_real_markdown_sections_and_matching_file_names() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let mut plan = reviewed(d, "joss");
    let good = inspect_plan(d, &plan, true);
    assert_eq!(rule(&good, "words-min")["status"], "advisory_fail");
    let fake = SOFTWARE.replace("# Software design", "~~~text\n# Software design\n~~~");
    let report = check(d, "test.md", &fake, false);
    assert_eq!(
        rule(&report, "sections")["observed"]["missing"],
        json!(["Software design"])
    );
    for bad in [
        SOFTWARE.replace("paper.bib", "elsewhere.bib"),
        SOFTWARE.replace("Interval Fixture", "\x60Interval Fixture\x60"),
        SOFTWARE.replace("title:", "title: duplicate\ntitle:"),
    ] {
        assert_eq!(
            rule(&check(d, "test.md", &bad, false), "metadata")["blocking"],
            true
        );
    }
    plan["items"][1]["output_name"] = json!("other.bib");
    assert_eq!(
        rule(&inspect_plan(d, &plan, false), "stem-bibliography")["blocking"],
        true
    );
    fs::write(
        d.join("paper.md"),
        SOFTWARE.replace("synthetic", "modified"),
    )
    .unwrap();
    plan["items"][1]["output_name"] = json!("paper.bib");
    assert!(
        inspect_plan(d, &plan, false)["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n.as_str().unwrap().contains("source_sha256"))
    );
}

#[test]
fn aanda_94_counts_contacts_only_inside_author_fields_and_keeps_keyword_hyphens() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    profile(d, "aanda");
    let report = check(d, "t.tex", ASTRONOMY, true);
    for id in ["aa-class", "aa-contact", "aa-orcids"] {
        assert_eq!(rule(&report, id)["status"], "advisory_pass");
    }
    let src = r"\documentclass[longauth]{aa}
\title{Title}\author{A. Example\and B. Example\orcidlink{0000-0000-0000-000X}}
% \author{Test\corrauth{example@invalid}}
\institute{\corrauth{wrong@example.org}}
\abstract{}{Aim}{Method}{Result}{}
\keywords{X-ray -- binary stars -- high-energy physics}
\section{Other} 0000-0000-0000-0001";
    let report = check(d, "t.tex", src, true);
    assert_eq!(rule(&report, "aa-contact")["observed"], 0);
    assert_eq!(rule(&report, "aa-orcids")["observed"], 1);
    assert_eq!(rule(&report, "keywords")["observed"], 3);
    assert!(!report.to_string().contains("wrong@example.org"));
    assert!(!report.to_string().contains("0000-0000-0000-000X"));
}

#[test]
fn research_notes_count_every_component_and_exclude_simultaneous_figures_and_tables() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let mut p = reviewed(d, "rnaas");
    let report = inspect_plan(d, &p, true);
    assert_eq!(rule(&report, "note-total")["observed"], 1500);
    p["compliance_inputs"]["rnaas_counts"]["references"] = json!(31);
    let report = inspect_plan(d, &p, false);
    assert_eq!(rule(&report, "note-total")["observed"], 1501);
    for value in [json!(-1), json!(null), json!(u32::MAX), json!(1.5)] {
        p["compliance_inputs"]["rnaas_counts"]["references"] = value;
        assert_eq!(
            rule(&inspect_plan(d, &p, false), "note-total")["status"],
            "pending"
        );
    }
    p["compliance_inputs"]["rnaas_counts"]
        .as_object_mut()
        .unwrap()
        .remove("references");
    assert_eq!(
        rule(&inspect_plan(d, &p, false), "note-total")["blocking"],
        true
    );
    let both = NOTES.replace(
        r"\begin{document}",
        r"\begin{document}\linenumbers\begin{figure}\end{figure}",
    );
    let report = check(d, "both.tex", &both, false);
    assert_eq!(rule(&report, "line-numbers")["blocking"], true);
    assert_eq!(rule(&report, "display-limit")["observed"], 2);
    assert_eq!(rule(&report, "note-total")["status"], "deferred_to_final");
}

#[test]
fn biogeosciences_form_counts_unicode_spaces_and_checks_plain_prose_independently() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let mut p = reviewed(d, "biogeosciences");
    p["compliance_inputs"]["short_summary"] = json!(format!("{} {}", "光".repeat(498), "α"));
    let report = inspect_plan(d, &p, true);
    assert_eq!(rule(&report, "short-summary")["observed"], 500);
    assert!(!report.to_string().contains("光光光"));
    p["compliance_inputs"]["short_summary"] = json!("光".repeat(501));
    assert_eq!(
        rule(&inspect_plan(d, &p, false), "short-summary")["status"],
        "fail"
    );
    for (value, rule_id) in [
        ("First.\n\nSecond.", "summary-paragraphs"),
        ("- First\n- Second", "summary-lists"),
        ("   ", "summary-paragraphs"),
    ] {
        p["compliance_inputs"]["short_summary"] = json!(value);
        assert_eq!(rule(&inspect_plan(d, &p, false), rule_id)["blocking"], true);
    }
    p["compliance_inputs"]
        .as_object_mut()
        .unwrap()
        .remove("short_summary");
    assert_eq!(
        rule(&inspect_plan(d, &p, false), "short-summary")["status"],
        "pending"
    );
    let extra = NOTES.replace(
        r"\end{document}",
        r"\paragraph{Deep}\label{tab:light}\label{a b}\end{document}",
    );
    let report = check(d, "deep.tex", &extra, false);
    assert_eq!(rule(&report, "heading-depth")["observed"], 4);
    assert_eq!(rule(&report, "label-errors")["observed"], 2);
    assert_eq!(
        rule(&report, "short-summary")["status"],
        "deferred_to_final"
    );
    let report = check(
        d,
        "deep.md",
        "# Title\n## Abstract\nA paper.\n## Introduction\n##### Too deep\nText.",
        false,
    );
    assert_eq!(rule(&report, "heading-depth")["observed"], 4);
}

#[test]
fn jss_distinguishes_template_fields_and_requires_replication_materials() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let mut p = reviewed(d, "jss");
    let report = inspect_plan(d, &p, true);
    assert_eq!(rule(&report, "jss-terms")["observed"], 3);
    assert_eq!(rule(&report, "plain-fields")["status"], "advisory_pass");
    p["items"]
        .as_array_mut()
        .unwrap()
        .retain(|item| item["requirement_id"] != "replication");
    let report = inspect_plan(d, &p, false);
    assert_eq!(
        rule(&report, "required-files")["observed"]["missing"],
        json!(["replication"])
    );
    let src = STATISTICS
        .replace(r"\Plaintitle", r"\titlewithmarkup")
        .replace(r"\Keywords", r"\keywords")
        .replace(r"\Address", r"\address")
        .replace("{jss}", "{article}");
    let report = check(d, "bad.tex", &src, false);
    for id in ["jss-template", "jss-terms", "jss-address"] {
        assert_eq!(rule(&report, id)["blocking"], true);
    }
    assert_eq!(rule(&report, "plain-fields")["status"], "advisory_fail");
}

#[test]
fn format_free_submission_keeps_later_style_requirements_nonblocking() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let mut p = reviewed(d, "plos-medicine");
    let src = "# Title\n## Abstract\n### Background\nQuestion.\n### Methods and Findings\nResults.\n### Conclusions\nInterpretation.";
    let report = check(d, "abstract.md", src, true);
    assert_eq!(rule(&report, "abstract-labels")["status"], "advisory_pass");
    let long = format!("# Title\n## Abstract\n{}", "word ".repeat(501));
    let report = check(d, "abstract.md", &long, true);
    for id in ["preferred-length", "revision-length", "abstract-labels"] {
        assert_eq!(rule(&report, id)["status"], "advisory_fail");
    }
    p["items"]
        .as_array_mut()
        .unwrap()
        .retain(|item| item["requirement_id"] != "cover");
    assert_eq!(
        rule(&inspect_plan(d, &p, false), "required-files")["blocking"],
        true
    );
    profile(d, "conservation-physiology");
    let sample = r"\documentclass{article}\title{Title}\begin{document}
\section*{Lay Summary}Five words for general readers.
\begin{abstract}Short text.\end{abstract}\keywords{alpha, beta, gamma}
\section{Introduction}Body\end{document}";
    let report = check(d, "cp.tex", sample, true);
    assert_eq!(rule(&report, "lay-summary-length")["observed"], 5);
    assert_eq!(rule(&report, "terms-min")["status"], "advisory_pass");
    let report = check(d, "cp.tex", &sample.replace(", gamma", ""), true);
    assert_eq!(rule(&report, "terms-min")["status"], "advisory_fail");
    assert_eq!(rule(&report, "line-numbers")["status"], "advisory_fail");
}
