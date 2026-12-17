//! Real engine tests use only cached assets. Negative preflight runs in CI.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_quilltrace"))
        .current_dir(dir)
        .args(["tex-resolve", "main.tex", "--output", "out"])
        .args(args)
        .output()
        .unwrap()
}

fn blocked(dir: &Path, args: &[&str], message: &str) {
    let result = run(dir, args);
    assert!(
        !result.status.success() && String::from_utf8_lossy(&result.stderr).contains(message),
        "{result:?}"
    );
    assert!(!dir.join("out").exists());
}

#[test]
fn refuses_unsafe_or_ambiguous_projects_before_running_the_engine() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let args = ["--allow-engine"];
    let write = |s: &str| fs::write(d.join("main.tex"), s).unwrap();
    write(r"\iftrue ok\fi");
    blocked(d, &[], "--allow-engine");
    blocked(
        d,
        &["--allow-engine", "--include", "../outside.tex"],
        "unsafe path",
    );
    blocked(d, &["--allow-engine", "--include", "MAIN.tex"], "reserved");
    blocked(d, &["--allow-engine", "--include", "main.pdf"], "reserved");
    for (src, msg) in [
        (r"\ifdefined\A\else\input{../secret}\fi", "unsafe path"),
        (r"\iftrue OK\else\write18{test}\fi", "unsupported I/O"),
        (
            r"\ifodd\value{page} X\else\input{\dynamic}\fi",
            "unsafe path",
        ),
        (r"\IfFileExists{/etc/file}{ok}{no}", "unsafe path"),
        (r"\iftrue ^^61\fi", "unsafe TeX escapes"),
        (r"\ifdefined\X no end", "unbalanced runtime condition"),
        (
            r"\ifdim\linewidth>10pt yes\else x\else y\fi",
            "unbalanced runtime condition",
        ),
        (r"\ifUnknown x\fi", "unsupported runtime predicate"),
        (
            r"\iftrue\addbibresource{https://example.com/refs.bib}\fi",
            "unsafe path",
        ),
        (r"\iftrue\input{C:/outside}\fi", "unsafe path"),
        (r"\iftrue\fi\fi", "unexpected"),
        (r"\verb|\iftrue|\relax %\ifodd", "no runtime conditions"),
    ] {
        write(src);
        blocked(d, &args, msg);
        assert_eq!(fs::read_to_string(d.join("main.tex")).unwrap(), src);
    }
    write(&format!("{}{}", "\\iftrue ".repeat(50), "\\fi ".repeat(50)));
    blocked(d, &args, "nested too deeply");
    fs::create_dir(d.join("out")).unwrap();
    fs::write(d.join("out/existing"), "keep").unwrap();
    assert!(!run(d, &args).status.success());
    assert_eq!(fs::read_to_string(d.join("out/existing")).unwrap(), "keep");
}

#[test]
#[ignore = "needs cached Tectonic, pdftotext and Pandoc"]
fn engine_measures_real_columns_and_pages_for_both_products() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let main = include_str!("../examples/runtime-tex/main.tex");
    let note = include_str!("../examples/runtime-tex/note.tex");
    fs::write(d.join("main.tex"), main).unwrap();
    fs::write(d.join("note.tex"), note).unwrap();
    fs::write(d.join("private.tex"), "outside grant").unwrap();
    let result = run(d, &["--allow-engine", "--word", "--include", "note.tex"]);
    assert!(result.status.success(), "{result:?}");
    let r: Value = serde_json::from_slice(&result.stdout).unwrap();
    let receipt: Value =
        serde_json::from_slice(&fs::read(d.join("out/runtime.json")).unwrap()).unwrap();
    assert_eq!(r, receipt);
    assert_eq!(r["observations"], 2);
    assert_eq!(r["decisions"].as_array().unwrap().len(), 7);
    assert_eq!(r["original_pdf_sha256"], r["pdf_sha256"]);
    let digest = |key: &str| format!("{:x}", Sha256::digest(fs::read(d.join(key)).unwrap()));
    assert_eq!(r["pdf_sha256"], digest("out/main.pdf"));
    assert_eq!(r["docx_sha256"], digest("out/main.docx"));
    assert_eq!(r["input_sha256"]["main.tex"], digest("main.tex"));
    assert_eq!(r["frozen_sha256"]["note.tex"], digest("out/note.tex"));
    assert_eq!(fs::read_to_string(d.join("main.tex")).unwrap(), main);
    assert!(!d.join("out/private.tex").exists());
    for (exe, args) in [
        ("pdftotext", &["out/main.pdf", "-"][..]),
        ("pandoc", &["-t", "plain", "out/main.docx"][..]),
    ] {
        let o = Command::new(exe)
            .current_dir(d)
            .args(args)
            .output()
            .unwrap();
        assert!(o.status.success(), "{o:?}");
        let text = String::from_utf8(o.stdout)
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        for expected in [
            "comparison package is loaded",
            "has spare room",
            "Even leaf.",
        ] {
            assert!(text.contains(expected), "{text}")
        }
        for absent in [
            "Narrow page",
            "Odd leaf.",
            "No package.",
            "was omitted",
            "This note moved",
        ] {
            assert!(!text.contains(absent), "{text}")
        }
    }
}

#[test]
#[ignore = "needs cached Tectonic"]
fn a_macro_with_two_different_answers_is_not_silently_frozen() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    fs::write(
        d.join("main.tex"),
        r"\documentclass{article}
\newcommand{\leaf}{\ifodd\value{page} Odd\else Even\fi}
\begin{document}
\leaf
\newpage
\leaf
\end{document}",
    )
    .unwrap();
    blocked(d, &["--allow-engine"], "different branches");
}
