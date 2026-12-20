//! Only the external tests need the publisher's class. No template downloads.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples/venues")
        .join(name)
}

fn command(dir: &Path, main: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lumathesis"));
    cmd.current_dir(dir).arg("aanda-build").arg(main).args([
        "--template-dir",
        "template",
        "--output",
        "out",
    ]);
    cmd
}

fn blocked(dir: &Path, out: Output, reason: &str) {
    assert!(
        !out.status.success() && String::from_utf8_lossy(&out.stderr).contains(reason),
        "{out:?}"
    );
    assert!(!dir.join("out").exists());
}

#[test]
fn consent_and_actual_package_bytes_are_required_before_compilation() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let main = example("astronomy.tex");
    fs::create_dir(d.join("template")).unwrap();
    fs::write(
        d.join("template/aa.cls"),
        r"\ProvidesClass{aa}[2025/11/27 v9.4]",
    )
    .unwrap();
    blocked(d, command(d, &main).output().unwrap(), "--allow-engine");
    blocked(
        d,
        command(d, &main).arg("--allow-engine").output().unwrap(),
        "SHA-256",
    );
    for file in ["AA.CLS", "linenoaa.sty"] {
        blocked(
            d,
            command(d, &main)
                .args(["--allow-engine", "--include", file])
                .output()
                .unwrap(),
            "--template-dir",
        );
    }
}

fn project() -> tempfile::TempDir {
    let source = PathBuf::from(
        std::env::var_os("LUMATHESIS_AANDA_DIR")
            .expect("set LUMATHESIS_AANDA_DIR to the directory with aa.cls and linenoaa.sty"),
    );
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let bundle = dir.join("template");
    fs::create_dir(&bundle).unwrap();
    for file in ["aa.cls", "linenoaa.sty"] {
        let data = fs::read_to_string(source.join(file)).unwrap();
        fs::write(
            bundle.join(file),
            data.replace("\r\n", "\n").replace('\n', "\r\n"),
        )
        .unwrap();
    }
    // A neighboring file in the class distribution must never enter the engine.
    fs::write(
        bundle.join("lineno.sty"),
        r"\errmessage{unexpected package}",
    )
    .unwrap();
    tmp
}

#[test]
#[ignore = "requires LUMATHESIS_AANDA_DIR, cached Tectonic and Poppler"]
fn aa94_renders_both_author_layouts_and_rejects_a_missing_full_list() {
    let tmp = project();
    let dir = tmp.path();
    let bundle = dir.join("template");
    for stem in ["astronomy", "astronomy-longauth"] {
        let tex = example(&format!("{stem}.tex"));
        let output = command(dir, &tex).arg("--allow-engine").output().unwrap();
        assert!(output.status.success(), "{output:?}");
        let d = dir.join("out");
        let report: Value =
            serde_json::from_slice(&fs::read(d.join("runtime.json")).unwrap()).unwrap();
        let pdf = d.join(format!("{stem}.pdf"));
        let digest = format!("{:x}", Sha256::digest(fs::read(&pdf).unwrap()));
        assert_eq!(report["pdf_sha256"], digest);
        assert_eq!(report["original_pdf_sha256"], digest);
        assert_eq!(report["template"]["version"], "9.4");
        assert_eq!(report["observations"], 2);
        let layout = &report["template"]["pdf"];
        assert_eq!(layout["keywords_on_title_page"], true);
        assert_eq!(layout["abstract_on_title_page"], true);
        for file in ["aa.cls", "linenoaa.sty", "lineno.sty"] {
            assert!(!d.join(file).exists());
        }
        let text = Command::new("pdftotext")
            .arg(pdf)
            .arg("-")
            .output()
            .unwrap();
        assert!(text.status.success());
        let body = String::from_utf8(text.stdout).unwrap();
        let pages: Vec<_> = body.split('\u{c}').collect();
        if stem == "astronomy" {
            assert_eq!(layout["author_layout"], "standard");
            assert_eq!(layout["correspondence_page"], 1);
            assert!(pages[0].contains("meridian@example.org"));
        } else {
            assert_eq!(layout["author_layout"], "full_list_after_references");
            assert_eq!(layout["full_author_list_page"], 2);
            assert_eq!(layout["correspondence_page"], 2);
            assert!(
                pages[0].contains("Hazel")
                    && !pages[0].contains("Ivy")
                    && pages[0].contains("References")
            );
            assert!(
                pages[1].contains("Kauri")
                    && pages[1].contains("Southern Array")
                    && pages[1].contains("alder@example.org")
            );
            assert!(pages[2].contains("Bin sequences"));
        }
        fs::rename(d, dir.join(stem)).unwrap();
    }
    let long = fs::read_to_string(example("astronomy-longauth.tex")).unwrap();
    let mut missing = long.split_once(r"\begin{appendix}").unwrap().0.to_owned();
    missing.push_str(r"\end{document}");
    let input = dir.join("missing.tex");
    fs::write(&input, missing).unwrap();
    blocked(
        dir,
        command(dir, &input).arg("--allow-engine").output().unwrap(),
        "full author list",
    );
    fs::write(bundle.join("linenoaa.sty"), r"\ProvidesPackage{linenoaa}").unwrap();
    blocked(
        dir,
        command(dir, &input).arg("--allow-engine").output().unwrap(),
        "linenoaa.sty",
    );
}

#[test]
#[ignore = "requires LUMATHESIS_AANDA_DIR, cached Tectonic with marginnote and txfonts, and Poppler"]
fn aa94_additional_class_options_and_short_list_affiliations() {
    let tmp = project();
    let dir = tmp.path();
    let regular = fs::read_to_string(example("astronomy.tex")).unwrap();
    for option in ["onecolumn", "referee", "letter", "longauth"] {
        let input = dir.join(format!("{option}.tex"));
        let mut tex = regular.replace(
            r"\documentclass{aa}",
            &format!(r"\documentclass[{option}]{{aa}}"),
        );
        if option == "longauth" {
            tex = tex.replace(
                r"\end{document}",
                r"\begin{thebibliography}{1}
\bibitem[Sample(2026)]{schedule} Sample, T. 2026, Imaginary Works (fictional).
\end{thebibliography}
\end{document}",
            );
        }
        fs::write(&input, tex).unwrap();
        let out = command(dir, &input).arg("--allow-engine").output().unwrap();
        assert!(out.status.success(), "{option}: {out:?}");
        let report: Value = serde_json::from_slice(&out.stdout).unwrap();
        let pdf = &report["template"]["pdf"];
        assert_eq!(pdf["abstract_on_title_page"], true);
        assert_eq!(pdf["correspondence_page"], 1);
        if option == "longauth" {
            assert_eq!(pdf["author_layout"], "affiliations_after_references");
            let text = Command::new("pdftotext")
                .arg(dir.join("out/longauth.pdf"))
                .arg("-")
                .output()
                .unwrap();
            assert!(text.status.success());
            let content = String::from_utf8(text.stdout).unwrap();
            assert!(content.find("References").unwrap() < content.find("North Station").unwrap());
        }
        fs::rename(dir.join("out"), dir.join(option)).unwrap();
    }
}
