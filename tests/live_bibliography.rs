//! A cached public bibliography, runtime-dependent text, and the two exports.
use serde_json::Value;
use std::{fs, path::Path, process::Command};

const EXE: &str = env!("CARGO_BIN_EXE_quilltrace");
const ARGS: [&str; 5] = [
    "runtime.tex",
    "--pins",
    "pins.json",
    "--output",
    "local.tex",
];

fn run(dir: &Path, program: &str, args: &[&str]) -> String {
    let out = Command::new(program)
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "{program} {args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn import(dir: &Path) -> String {
    import_source(dir, include_str!("../examples/remote-biber/runtime.tex"))
}

fn import_source(dir: &Path, source: &str) -> String {
    let pins = include_str!("../examples/remote-biber/pins.json");
    let mapping: std::collections::BTreeMap<String, String> = serde_json::from_str(pins).unwrap();
    let digest = mapping.values().next().unwrap();
    let file = format!("qt-bib-{digest}.bib");
    // GitHub's pinned blob uses LF even when the test checkout uses CRLF.
    fs::write(
        dir.join(&file),
        include_str!("../examples/journal/refs.bib").replace("\r\n", "\n"),
    )
    .unwrap();
    fs::write(dir.join("runtime.tex"), source).unwrap();
    fs::write(dir.join("pins.json"), pins).unwrap();
    let result = |command| {
        let mut args = vec![command];
        args.extend(ARGS);
        serde_json::from_str::<Value>(&run(dir, EXE, &args)).unwrap()
    };
    let initial = result("biber-import");
    let report = result("biber-refresh");
    assert_eq!(report["status"], "verified");
    assert_eq!(report["revision"], initial["output_sha256"]);
    assert_eq!(report["sources"][0]["file"], file);
    assert_eq!(report["key_count"], 1);
    file
}

#[test]
#[ignore = "requires cached Tectonic, Biber, Poppler and Pandoc"]
fn rebuild_resolves_a_dynamic_chapter_inside_the_authorized_class_and_package() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/runtime-tex");
    let biblatex = include_str!("../examples/remote-biber/runtime.tex")
        .lines()
        .skip(1)
        .take(2)
        .collect::<Vec<_>>()
        .join("\n");
    let main = include_str!("../examples/runtime-tex/deep.tex")
        .replace(
            r"\begin{document}",
            &format!("{biblatex}\n\\begin{{document}}"),
        )
        .replace(
            r"\end{document}",
            r"\newpage
Reference~\cite{fixture}.
\printbibliography
\end{document}",
        );
    import_source(dir, &main);
    let mut cmd = vec!["biber-refresh"];
    cmd.extend(ARGS);
    cmd.extend(["--rebuild", "--allow-engine"]);
    fs::create_dir(dir.join("chapters")).unwrap();
    for name in ["qtreading.cls", "qtrules.sty", "chapters/observations.tex"] {
        fs::copy(example.join(name), dir.join(name)).unwrap();
        cmd.extend(["--include", name]);
    }
    let refresh = || serde_json::from_str::<Value>(&run(dir, EXE, &cmd)).unwrap();
    let first = refresh();
    let build = &first["build"];
    assert_eq!(build["status"], "generated");
    for text in [
        run(dir, "pdftotext", &[build["pdf"].as_str().unwrap(), "-"]),
        run(
            dir,
            "pandoc",
            &["-t", "plain", build["docx"].as_str().unwrap()],
        ),
    ] {
        let content = text.split_whitespace().collect::<Vec<_>>().join(" ");
        for token in [
            "Zero reached.",
            "Sample is in the lower band.",
            "External reviewer 2.",
            "2026",
        ] {
            assert!(content.contains(token), "{content}");
        }
    }
    assert_eq!(refresh()["build"]["status"], "reused");
}

#[test]
fn runtime_example_is_offline_after_import() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let file = import(dir);
    let local = fs::read_to_string(dir.join("local.tex")).unwrap();
    assert!(local.contains(&file));
    assert!(local.contains(r"\ifdim\linewidth"));
    assert!(!local.contains("https://"));
    let source = fs::read_to_string(dir.join("runtime.tex")).unwrap();
    assert!(source.contains("https://"));
}

#[test]
#[ignore = "requires Tectonic with cached biblatex, Biber, Poppler and Pandoc"]
fn runtime_resolves_a_localized_bibliography_for_both_exports() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let bib = import(dir);
    let original = fs::read(dir.join("local.tex")).unwrap();
    run(
        dir,
        EXE,
        &[
            "tex-resolve",
            "local.tex",
            "--allow-engine",
            "--include",
            &bib,
            "--word",
            "--output",
            "resolved",
        ],
    );
    assert_eq!(original, fs::read(dir.join("local.tex")).unwrap());
    for text in [
        run(dir, "pdftotext", &["resolved/local.pdf", "-"]),
        run(dir, "pandoc", &["-t", "plain", "resolved/local.docx"]),
    ] {
        let s = text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase();
        for expected in [
            "the second page is even",
            "the wide layout",
            "bibliography package is active",
            "synthetic notebook",
            "2026",
        ] {
            assert!(s.contains(expected), "{expected}: {s}");
        }
        for absent in [
            "different page",
            "narrow layout",
            "this page is odd",
            "no bibliography command",
        ] {
            assert!(!s.contains(absent), "{absent}: {s}");
        }
    }
}

#[test]
#[ignore = "requires Tectonic with cached biblatex, Biber, Poppler and Pandoc"]
fn rebuild_static_manuscript_reuses_verified_pair_and_preserves_manual_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let pins = include_str!("../examples/remote-biber/pins.json");
    let mapping: std::collections::BTreeMap<String, String> = serde_json::from_str(pins).unwrap();
    let (url, digest) = mapping.first_key_value().unwrap();
    fs::write(
        dir.join(format!("qt-bib-{digest}.bib")),
        include_str!("../examples/journal/refs.bib").replace("\r\n", "\n"),
    )
    .unwrap();
    fs::write(dir.join("pins.json"), pins).unwrap();
    fs::write(
        dir.join("runtime.tex"),
        format!(
            r"\documentclass{{article}}
\usepackage[backend=biber]{{biblatex}}
\addbibresource[location=remote]{{{url}}}
\begin{{document}}
\input{{methods}}
A published result~\cite{{fixture}}.
\printbibliography
\end{{document}}"
        ),
    )
    .unwrap();
    fs::write(dir.join("methods.tex"), "Methods note.").unwrap();
    fs::write(dir.join("local.pdf"), "Author PDF").unwrap();
    let mut args = vec!["biber-import"];
    args.extend(ARGS);
    run(dir, EXE, &args);
    args[0] = "biber-refresh";
    args.extend(["--rebuild", "--allow-engine", "--include", "methods.tex"]);
    let build = || serde_json::from_str::<Value>(&run(dir, EXE, &args)).unwrap();
    let first = build();
    let b = &first["build"];
    assert_eq!(b["status"], "generated");
    assert_eq!(b["revision"], first["revision"]);
    let pdf = b["pdf"].as_str().unwrap();
    let word = b["docx"].as_str().unwrap();
    for text in [
        run(dir, "pdftotext", &[pdf, "-"]),
        run(dir, "pandoc", &["-t", "plain", word]),
    ] {
        assert!(
            text.contains("Methods note.") && text.contains("2026"),
            "{text}"
        );
    }
    let second = build();
    assert_eq!(second["build"]["status"], "reused");
    assert_eq!(b["directory"], second["build"]["directory"]);
    assert_eq!(
        fs::read_to_string(dir.join("local.pdf")).unwrap(),
        "Author PDF"
    );
    let pdf_before = fs::read(dir.join(pdf)).unwrap();
    fs::write(dir.join(word), "Author revision").unwrap();
    let failed = Command::new(EXE)
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(!failed.status.success());
    assert_eq!(
        fs::read_to_string(dir.join(word)).unwrap(),
        "Author revision"
    );
    assert_eq!(fs::read(dir.join(pdf)).unwrap(), pdf_before);
}
