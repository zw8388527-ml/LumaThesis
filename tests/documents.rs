use serde_json::Value;
use std::{fs, path::Path, process::Command};
use tempfile::tempdir;

fn invoke(dir: &Path, args: &[&str], code: i32) -> String {
    let result = Command::new(env!("CARGO_BIN_EXE_lumathesis"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    let stdout = String::from_utf8(result.stdout).unwrap();
    assert_eq!(
        result.status.code(),
        Some(code),
        "{args:?}\n{stdout}\n{}",
        String::from_utf8_lossy(&result.stderr)
    );
    stdout
}

#[test]
fn upstream_latex_fixture_and_missing_bib_entry() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let stdout = invoke(
        &dir,
        &["latex-guard", "mini_paper.tex", "--bib", "references.bib"],
        0,
    );
    assert!(stdout.contains("Errors: 0"));
    let tmp = tempdir().unwrap();
    let path = tmp.path();
    fs::write(path.join("refs.bib"), "@article{other, year={2020}}").unwrap();
    fs::copy(dir.join("mini_paper.tex"), path.join("paper.tex")).unwrap();
    let json = invoke(
        path,
        &["latex_guard", "paper.tex", "--bib", "refs.bib", "--json"],
        1,
    );
    assert!(json.contains("smith2024example"));
}
#[test]
fn detects_serialization_linkage_and_style() {
    let dir = tempdir().unwrap();
    let manuscript = dir.path().join("draft.tex");
    for (s, code, fragment) in [
        (r"\\section{Bad}", 1, "serialized-command"),
        ("Unlinked work [9].", 1, "out of sync"),
        (r"See \cite{alpha}.", 0, "Errors: 0"),
        ("Prior work (Smith et al., 2019).", 0, "Errors: 0"),
        (r"See \hyperlink{missing}{here}.", 1, "link-destination"),
    ] {
        fs::write(&manuscript,format!("\\title{{Test}}\n\\begin{{document}}\\maketitle\n{s}\n\\begin{{thebibliography}}{{1}}\\bibitem{{alpha}} A.\\end{{thebibliography}}\n\\end{{document}}")).unwrap();
        assert!(invoke(dir.path(), &["latex-guard", "draft.tex"], code).contains(fragment));
        if s.starts_with("Prior") {
            assert!(
                invoke(
                    dir.path(),
                    &[
                        "latex-guard",
                        "draft.tex",
                        "--citation-style",
                        "numeric-brackets"
                    ],
                    1
                )
                .contains("Author-year citation")
            );
        }
    }
}
#[test]
fn editable_native_roundtrip_and_backup() {
    let dir = tempdir().unwrap();
    let path = dir.path();
    let src = "# A study of paired observations\n\n## Results\n\n中文 **示例** with 20% & 1 < 2.\n\n| A | B |\n|---|---|\n| 1 | 2 |\n";
    fs::write(path.join("paper.md"), src).unwrap();
    let output = invoke(
        path,
        &["manuscript-export", "paper.md", "--output-dir", "out"],
        0,
    );
    let result: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(result["engine"], "native");
    assert_eq!(result["publication_surface"]["ok"], true);
    assert_eq!(fs::read_to_string(path.join("paper.md")).unwrap(), src);
    let check = invoke(
        path,
        &[
            "word-guard",
            "out/paper.docx",
            "--min-chars",
            "25",
            "--tex",
            "out/paper.tex",
            "--json",
        ],
        0,
    );
    let report: Value = serde_json::from_str(&check).unwrap();
    assert_eq!(report["paragraph_count"], 7);
    let original = fs::read(path.join("out/paper.docx")).unwrap();
    let fix = [
        "word-guard",
        "out/paper.docx",
        "--min-chars",
        "25",
        "--fix-fonts",
        "--font-policy",
        "fallback",
    ];
    invoke(path, &fix, 0);
    let edited = fs::read(path.join("out/paper.docx")).unwrap();
    assert_eq!(
        fs::read(path.join("out/paper.docx.bak_fonts")).unwrap(),
        original
    );
    invoke(path, &fix, 0);
    assert_eq!(fs::read(path.join("out/paper.docx")).unwrap(), edited);
    assert!(invoke(path, &["latex-guard", "out/paper.tex"], 0).contains("Warnings: 0"));
}
#[test]
fn surface_fails_closed_without_touching_sources() {
    let dir = tempdir().unwrap();
    let path = dir.path();
    let draft = "## Draft status: pending\n\n[claim: C123]\n";
    fs::write(path.join("paper.md"), draft).unwrap();
    let value = invoke(
        path,
        &[
            "publication-surface-check",
            "--source",
            "paper.md",
            "missing.docx",
            "--json",
        ],
        1,
    );
    let json: Value = serde_json::from_str(&value).unwrap();
    assert_eq!(json["matches"].as_array().unwrap().len(), 2);
    assert_eq!(json["status"], "extraction_incomplete");
    assert_eq!(fs::read_to_string(path.join("paper.md")).unwrap(), draft);
    fs::write(path.join("publication_surface_check.md"), draft).unwrap();
    invoke(
        path,
        &[
            "publication-surface-check",
            ".",
            "--source",
            "publication_surface_check.md",
            "--write",
        ],
        2,
    );
    assert_eq!(
        fs::read_to_string(path.join("publication_surface_check.md")).unwrap(),
        draft
    );
}
#[test]
fn remote_figures_do_not_trigger_a_download_or_replace_existing_output() {
    let dir = tempdir().unwrap();
    let path = dir.path();
    fs::write(
        path.join("paper.md"),
        "# Test\n\n![No](https://example.invalid/example.png)",
    )
    .unwrap();
    fs::write(path.join("paper.docx"), "old").unwrap();
    invoke(
        path,
        &["manuscript-export", "paper.md", "--output-dir", "."],
        2,
    );
    assert_eq!(fs::read_to_string(path.join("paper.docx")).unwrap(), "old");
}

#[test]
fn png_placement_and_special_title_survive_both_writers() {
    let dir = tempdir().unwrap();
    let path = dir.path();
    let png: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 4,
        0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 100, 248, 15, 0, 1, 5,
        1, 1, 39, 24, 227, 102, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    fs::write(path.join("tiny.png"), png).unwrap();
    fs::write(
        path.join("paper.md"),
        "# **A** & B at 50% coverage\n\n![Single pixel example](tiny.png)\n",
    )
    .unwrap();
    invoke(
        path,
        &["manuscript-export", "paper.md", "--output-dir", "out"],
        0,
    );
    let words = invoke(
        path,
        &[
            "word-guard",
            "out/paper.docx",
            "--tex",
            "out/paper.tex",
            "--min-chars",
            "5",
            "--json",
        ],
        0,
    );
    let report: Value = serde_json::from_str(&words).unwrap();
    assert_eq!(report["expected_title"], "A & B at 50% coverage");
    assert_eq!(report["visible_figure_media_count"], 1);
    assert_eq!(
        report["figure_placements"][0]["pixel_density_status"],
        "below_reference"
    );
    assert!(invoke(path, &["latex-guard", "out/paper.tex"], 0).contains("Warnings: 0"));
}
