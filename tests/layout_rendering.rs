//! Regressions for the IEEEtran font family and elsarticle first-page footer.
use serde_json::Value;
use std::{fs, path::Path, process::Command};

fn layout(venue: &str, dir: &Path, check: bool, ok: bool) -> Value {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/journal");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_quilltrace"));
    cmd.current_dir(dir)
        .arg("publication-cycle")
        .arg(if check { "layout-check" } else { "layout" })
        .arg(examples.join(format!("{venue}.json")));
    if check {
        cmd.args([
            "out/main.tex",
            "--receipt",
            "out/layout_receipt.json",
            "--tex-log",
            "out/main.log",
        ]);
    } else {
        cmd.arg(examples.join("pilot.tex")).arg("out");
    }
    let out = cmd.arg("--json").output().unwrap();
    assert_eq!(out.status.success(), ok, "{out:?}");
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["ok"], ok);
    report
}

#[test]
fn final_log_is_checked_against_the_class_and_job() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    layout("ieee", d, false, true);
    let write = |class: &str, line: &str, job: &str| {
        fs::write(d.join("out/main.log"),format!(
            "Document Class: {class} 1.8b\r\n{line}\r\nOutput written on {job}.xdv (1 page, 100 bytes).\r\n"
        )).unwrap();
    };
    write("IEEEtran", "LaTeX Font Info: Checking defaults", "main");
    let pass = layout("ieee", d, true, true);
    assert_eq!(pass["details"]["tex_log"]["output_completed"], true);
    assert_eq!(pass["details"]["rendered_layout_verified"], false);
    write(
        "IEEEtran",
        "LaTeX Font Warning: Font shape 'TU/ptm/m/n' undefined\nOverfull \\hbox (2.608pt too wide)\nMissing character: x\nLaTeX Warning: There were undefined references.",
        "main",
    );
    let fail = layout("ieee", d, true, false);
    let lines = &fail["details"]["tex_log"]["blocking_lines"];
    for issue in [
        "overfull_box",
        "font_warning",
        "missing_glyph",
        "unresolved_reference",
    ] {
        assert_eq!(lines[issue], 1);
    }
    for (class, job) in [("article", "main"), ("IEEEtran", "old")] {
        write(class, "", job);
        layout("ieee", d, true, false);
    }
}

#[test]
#[ignore = "requires cached IEEEtran, PSNFSS, elsarticle, Tectonic and Poppler"]
fn compiled_examples_embed_times_and_keep_the_full_footer() {
    for venue in ["ieee", "elsevier"] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        layout(venue, dir, false, true);
        let run = |tool: &str, args: &[&str]| {
            let out = Command::new(tool)
                .current_dir(dir.join("out"))
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{out:?}");
            String::from_utf8(out.stdout).unwrap()
        };
        run(
            "tectonic",
            &["--only-cached", "--untrusted", "--keep-logs", "main.tex"],
        );
        layout(venue, dir, true, true);
        let text = run("pdftotext", &["-layout", "main.pdf", "-"]);
        assert!(text.contains("Synthetic notebook"));
        if venue == "ieee" {
            let fonts = run("pdffonts", &["main.pdf"]);
            let rows: Vec<_> = fonts.lines().skip(2).collect();
            assert!(rows.len() >= 3, "{fonts}");
            for row in rows {
                let lower = row.to_ascii_lowercase();
                assert!(
                    ["nimbusrom", "times", "termes"]
                        .iter()
                        .any(|f| lower.contains(f)),
                    "{row}"
                );
                // Five fields from the right is the embedding indicator.
                assert_eq!(row.split_whitespace().rev().nth(4), Some("yes"), "{row}");
            }
        } else {
            let line = text
                .lines()
                .find(|l| l.contains("Preprint submitted to Elsevier"))
                .expect("footer");
            assert!(
                line.split_once("Elsevier")
                    .unwrap()
                    .1
                    .split_whitespace()
                    .last()
                    .is_some_and(|year| year.len() == 4 && year.parse::<u16>().is_ok()),
                "{line}"
            );
        }
    }
}
