//! End-to-end tests of the file-backed MCP manuscript actions through host.
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{fs, io::Read, path::PathBuf, process::Command};
use tempfile::TempDir;

const MAIN: &str = "out/final_paper/demo.tex";
const INTRO: &str = "out/final_paper/parts/intro.tex";
const DETAIL: &str = "out/final_paper/parts/detail.tex";
const BIB: &str = "out/refs/sample.bib";
const IMAGE: &str = "out/final_paper/figures/test.png";
const STYLE: &str = "out/final_paper/demo.sty";
const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
const TEX: &str = r"\documentclass{sample}
\usepackage{demo,graphicx}
\graphicspath{{figures/}}
\begin{document}
\input{parts/intro}
\include{parts/detail}
\includegraphics[width=1cm]{test}
\cite{john}
\bibliographystyle{plain}
\bibliography{../refs/sample}
\end{document}
";

struct Job {
    tmp: TempDir,
    root: PathBuf,
}

impl Job {
    fn new(pdf: bool, word: bool) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let j = Self {
            root: tmp.path().join("job"),
            tmp,
        };
        j.write("integration_job.json",json!({"schema_version":"1.0","job_id":"tex-demo","project_root":".",
            "paper":{"output_dir":"out"},"figure":{"job_dir":"fig"},
            "manuscript":{"source_file":MAIN,"require_pdf":pdf,"require_word":word,"word_file":"out/final_paper/paper.docx"}}).to_string());
        j.write("integration_state.json",json!({"job_id":"tex-demo","schema_version":"1.3","stage":"canonical_paper_ready","context":{}}).to_string());
        j.write(MAIN, TEX);
        j.write(
            "out/final_paper/sample.cls",
            r"\ProvidesClass{sample}\LoadClass{article}",
        );
        j.write(
            STYLE,
            r"\ProvidesPackage{demo}\newcommand{\Text}{Class text}",
        );
        j.write(
            INTRO,
            r"\section{Intro} Intro sample \Text. \input parts/extra.tex ",
        );
        j.write("out/final_paper/parts/extra.tex", "Nested text.");
        j.write(DETAIL, r"\section{Details} Original detail.");
        j.write(BIB,r"@article{john, author={Smith, John}, title={Example References}, journal={Example Periodical}, year={2024}}");
        j.write(IMAGE, STANDARD.decode(PNG).unwrap());
        j.write("out/final_paper/unrelated.tex", "private unrelated data");
        j
    }
    fn write(&self, path: &str, data: impl AsRef<[u8]>) {
        let path = self.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.root.join(path)).unwrap()
    }
    fn run(&self, op: &str, mut args: Value) -> Result<Value, String> {
        args["job_path"] = json!("integration_job.json");
        let out = Command::new(env!("CARGO_BIN_EXE_quilltrace"))
            .args(["host", "--profile-root"])
            .arg(self.tmp.path().join("profile"))
            .arg("--legacy-root")
            .arg(&self.root)
            .arg(format!("quilltrace5_{op}"))
            .arg("--arguments")
            .arg(args.to_string())
            .output()
            .unwrap();
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).into());
        }
        Ok(serde_json::from_slice(&out.stdout).unwrap())
    }
    fn status(&self) -> Value {
        self.run("manuscript_status", json!({})).unwrap()
    }
    fn save(&self, req: Value) -> Result<Value, String> {
        self.run("save_manuscript_revision", req)
            .map(|v| v["manuscript"].clone())
    }
    fn restore(&self, id: &Value) -> Result<Value, String> {
        self.run(
            "restore_manuscript_revision",
            json!({"request":{"revision_id":id}}),
        )
        .map(|v| v["manuscript"].clone())
    }
}

fn entry<'a>(status: &'a Value, path: &str) -> &'a Value {
    status["project"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["path"] == path)
        .unwrap()
}
fn request(status: &Value, changes: &[(&str, &str)]) -> Value {
    let files = changes
        .iter()
        .map(|(path, content)| {
            json!({"path":path,"content":content,
                "base_sha256":entry(status,path)["sha256"]})
        })
        .collect::<Vec<_>>();
    json!({"revision":{"base_source_sha256":status["hashes"]["source_sha256"],
        "base_project_sha256":status["hashes"]["project_sha256"],"files":files}})
}

#[test]
fn nested_files_revise_restore_and_optimistic_lock() {
    let j = Job::new(false, false);
    let start = j.status();
    assert_eq!(start["available"], true, "{start}");
    assert_eq!(start["project"]["files"].as_array().unwrap().len(), 8);
    assert!(!start.to_string().contains("unrelated.tex"));
    assert_eq!(entry(&start, IMAGE)["editable"], false);
    assert_eq!(entry(&start, STYLE)["kind"], "package");
    assert_eq!(entry(&start, INTRO)["content"], j.read(INTRO));
    let old_bib = j.read(BIB);
    let changed = old_bib.replace("2024", "2025");
    let req = request(&start, &[(DETAIL, "Updated detail."), (BIB, &changed)]);
    let save = j.save(req.clone()).unwrap();
    assert_eq!(j.read(DETAIL), "Updated detail.");
    assert_eq!(j.read(BIB), changed);
    assert_eq!(j.read(MAIN), TEX);
    assert_eq!(
        save["hashes"]["source_sha256"],
        start["hashes"]["source_sha256"]
    );
    assert_ne!(
        save["hashes"]["project_sha256"],
        start["hashes"]["project_sha256"]
    );
    assert_eq!(save["can_confirm"], false);
    assert!(j.save(req).unwrap_err().contains("base_project_sha256"));
    let id = &save["revision"]["revision_id"];
    let restored = j.restore(id).unwrap();
    assert_eq!(restored["hashes"], start["hashes"]);
    assert_eq!(j.read(BIB), old_bib);
    assert!(j.read(DETAIL).contains("Original detail"));
    let before = j
        .root
        .join("out/manuscript_revisions")
        .join(id.as_str().unwrap())
        .join("before");
    assert!(!before.join("out/final_paper/unrelated.tex").exists());
    fs::write(before.join(DETAIL), "tampered").unwrap();
    assert!(j.restore(id).unwrap_err().contains("backup hash mismatch"));
    assert_eq!(j.status()["hashes"], start["hashes"]);
}

#[test]
fn only_declared_text_can_be_edited_and_paths_cannot_redirect() {
    let j = Job::new(false, false);
    let start = j.status();
    let mut stale = request(&start, &[(DETAIL, "Updated")]);
    stale["revision"]["files"][0]["base_sha256"] = json!("stale");
    assert!(j.save(stale).is_err());
    let mut unknown = request(&start, &[(DETAIL, "Updated")]);
    unknown["revision"]["files"][0]["path"] = json!("../escape.tex");
    assert!(j.save(unknown).is_err());
    for edits in [
        vec![(IMAGE, "image")],
        vec![(DETAIL, r"\input{unrelated}")],
        vec![(DETAIL, r"\input{parts/intro}\input{parts/detail}")],
        vec![(DETAIL, "a"), (DETAIL, "b")],
        vec![(DETAIL, r"\immediate\write18{exit}")],
    ] {
        assert!(j.save(request(&start, &edits)).is_err());
    }
    assert_eq!(start["hashes"], j.status()["hashes"]);
    assert!(!j.root.join("out/manuscript_revisions").exists());
    let mut missing = request(&start, &[(DETAIL, "Updated")]);
    missing["revision"]
        .as_object_mut()
        .unwrap()
        .remove("base_project_sha256");
    assert!(j.save(missing).is_err());
    j.write(IMAGE, "replacement");
    assert!(j.save(request(&start, &[(DETAIL, "Updated")])).is_err());
}

#[test]
fn reject_unsafe_inputs_but_ignore_comments_and_verbatim() {
    let j = Job::new(false, false);
    for input in [
        r"\input{../../../secret}",
        r"\input{/etc/secret}",
        r"\input{C:/secret.tex}",
        r"\input{\\server\secret}",
        r"\includegraphics{https://example.com/p.png}",
        r"\input{\file}",
        r"\openin1=secret",
        r"\input{parts/detail}",
        r"\include{missing}",
        r"\input{../../.hidden/list}",
        r"\includegraphics{paper.pdf}",
    ] {
        j.write(DETAIL, input);
        assert_eq!(j.status()["available"], false, "{input}");
    }
    j.write(
        DETAIL,
        r"% \input{outside}
\verb|\write18| \% literal
\begin{verbatim}
\openin \input{unrelated}
\end{verbatim}",
    );
    let status = j.status();
    assert_eq!(status["available"], true, "{status}");
    assert_eq!(status["project"]["files"].as_array().unwrap().len(), 8);
    j.write("out/final_paper/b.bib", "% temporary bib");
    j.write("out/final_paper/test.bst", "ENTRY {}{}{}");
    j.write(
        MAIN,
        TEX.replace(
            r"\bibliographystyle{plain}",
            r"\bibliographystyle{test}\addbibresource[location=local]{b.bib}",
        ),
    );
    let status = j.status();
    assert_eq!(
        entry(&status, "out/final_paper/test.bst")["kind"],
        "bibliography_style"
    );
    assert_eq!(status["project"]["files"].as_array().unwrap().len(), 10);
}

#[test]
fn linked_assets_rejected() {
    let j = Job::new(false, false);
    let link = j.root.join(DETAIL);
    fs::remove_file(&link).unwrap();
    fs::hard_link(j.root.join(INTRO), &link).unwrap();
    assert_eq!(j.status()["available"], false);
    #[cfg(unix)]
    {
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(j.root.join(INTRO), &link).unwrap();
        assert_eq!(j.status()["available"], false);
    }
}

#[test]
fn original_sections_work_with_nested_inputs_and_stale_products_are_visible() {
    let j = Job::new(true, false);
    let pdf = j.root.join("out/final_paper/paper.pdf");
    j.write("out/final_paper/paper.pdf", "old");
    fs::File::options()
        .write(true)
        .open(pdf)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000))
        .unwrap();
    let status = j.status();
    assert_eq!(status["products"]["pdf"]["exists"], true);
    assert_eq!(status["products"]["pdf"]["fresh"], false);
    let j = Job::new(false, false);
    let status = j.status();
    let mut edits = request(&status, &[(DETAIL, "New text")]);
    edits["revision"]["sections"] = status["sections"].clone();
    let result = j.save(edits).unwrap();
    assert!(!j.read(MAIN).contains(r"\section{正文}"));
    assert_eq!(j.read(DETAIL), "New text");
    j.write(BIB, "% locally changed");
    assert!(j.restore(&result["revision"]["revision_id"]).is_err());
    assert_eq!(j.read(BIB), "% locally changed");
}

#[test]
fn failed_build_preserves_all_products_and_sources() {
    let j = Job::new(false, true);
    j.write(IMAGE, "invalid binary");
    j.write("out/final_paper/paper.docx", "old docx");
    j.write("out/final_paper/paper.pdf", "old pdf");
    let start = j.status();
    let err = j
        .save(request(&start, &[(DETAIL, "Updated detail.")]))
        .unwrap_err();
    assert!(err.contains("original products retained"), "{err}");
    assert_eq!(start["hashes"], j.status()["hashes"]);
    let rev = fs::read_dir(j.root.join("out/manuscript_revisions"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert!(rev.join("rebuild-failure.json").is_file());
    assert_eq!(
        fs::read_to_string(rev.join("candidate").join(DETAIL)).unwrap(),
        "Updated detail."
    );
    assert_eq!(
        fs::read_to_string(rev.join("before").join(DETAIL)).unwrap(),
        j.read(DETAIL)
    );
}

#[test]
#[ignore = "requires cached Tectonic, Pandoc with --sandbox, pdftotext and pdftoppm"]
fn build_and_read_back_real_pdf_and_docx() {
    let j = Job::new(true, true);
    let start = j.status();
    let save = j
        .save(request(
            &start,
            &[(DETAIL, r"\section{Details} Updated detail.")],
        ))
        .unwrap();
    let check = |expected: &str| {
        let path = j.root.join("out/final_paper");
        let docx = path.join("paper.docx");
        let pdf = Command::new("pdftotext")
            .arg(path.join("paper.pdf"))
            .arg("-")
            .output()
            .unwrap();
        let word = Command::new("pandoc")
            .arg("-t")
            .arg("plain")
            .arg(&docx)
            .output()
            .unwrap();
        for product in [pdf, word] {
            assert!(product.status.success());
            let text = String::from_utf8(product.stdout).unwrap();
            for needle in [
                "Intro sample",
                "Class text",
                "Nested text",
                expected,
                "Smith",
                "Example Periodical",
                "2024",
            ] {
                assert!(text.contains(needle), "missing {needle} in {text}");
            }
        }
        let mut zip = zip::ZipArchive::new(fs::File::open(docx).unwrap()).unwrap();
        let name = zip
            .file_names()
            .find(|n| n.starts_with("word/media/") && n.ends_with(".png"))
            .unwrap()
            .to_owned();
        let mut data = Vec::new();
        zip.by_name(&name).unwrap().read_to_end(&mut data).unwrap();
        assert_eq!(data, STANDARD.decode(PNG).unwrap());
    };
    check("Updated detail");
    let failure = j
        .save(request(&save, &[(DETAIL, r"\unknowncommandForFailure")]))
        .unwrap_err();
    assert!(failure.contains("original products retained"), "{failure}");
    assert_eq!(j.status()["hashes"], save["hashes"]);
    let restored = j.restore(&save["revision"]["revision_id"]).unwrap();
    assert_eq!(
        restored["hashes"]["project_sha256"],
        start["hashes"]["project_sha256"]
    );
    check("Original detail");
    let second = Job::new(false, true);
    second.write(
        "out/final_paper/figures/vector.pdf",
        fs::read(j.root.join("out/final_paper/paper.pdf")).unwrap(),
    );
    second.write(
        MAIN,
        TEX.replace(
            "{test}",
            r"{test}\includegraphics[page=2,width=1cm]{vector.pdf}",
        ),
    );
    let start = second.status();
    second
        .save(request(&start, &[(DETAIL, "Independent Word rebuild.")]))
        .unwrap();
    let word = fs::File::open(second.root.join("out/final_paper/paper.docx")).unwrap();
    let doc = zip::ZipArchive::new(word).unwrap();
    assert_eq!(
        doc.file_names()
            .filter(|n| n.starts_with("word/media/") && n.ends_with(".png"))
            .count(),
        2
    );
}

fn macro_project(products: bool) -> Job {
    let j = Job::new(products, products);
    j.write(
        MAIN,
        r"\documentclass{sample}
\usepackage{demo,graphicx}
\usepackage[backend=biber,style=numeric]{biblatex}
\input{paths}
\graphicspath{{\ImageDir/}}
\addbibresource{\LitFile}
\begin{document}
\Chapter{intro}
\Chapter[parts]{detail}
\ShowPlot{test}
\cite{john}
\printbibliography
\end{document}
",
    );
    j.write(
        STYLE,
        r"\ProvidesPackage{demo}
\newcommand{\Text}{Class text}
\newcommand{\ShowPlot}[1]{\includegraphics[width=1cm]{#1}}",
    );
    j.write(
        "out/final_paper/paths.tex",
        r"\def\ImageDir{figures}
\def\LitDir{../refs}
\newcommand{\LitFile}{\LitDir/sample.bib}
\newcommand{\JoinPath}[2]{#1/#2}
\newcommand{\Chapter}[2][parts]{\input{\JoinPath{#1}{#2}}}
",
    );
    j
}

#[test]
fn local_macros_are_expanded_in_input_order_and_bound_to_the_revision() {
    let j = macro_project(false);
    let start = j.status();
    assert_eq!(start["available"], true, "{start}");
    assert_eq!(start["project"]["biber"], true);
    for path in [
        MAIN,
        INTRO,
        DETAIL,
        STYLE,
        IMAGE,
        BIB,
        "out/final_paper/paths.tex",
    ] {
        assert_eq!(entry(&start, path)["path"], path);
    }
    let revision = j
        .save(request(&start, &[(DETAIL, "Updated chapter.")]))
        .unwrap();
    assert!(j.read(MAIN).contains(r"\Chapter[parts]{detail}"));
    assert_eq!(
        j.restore(&revision["revision"]["revision_id"]).unwrap()["hashes"],
        start["hashes"]
    );
    let mut original = j.read("out/final_paper/paths.tex");
    original.push_str("\n% changed");
    j.write("out/final_paper/paths.tex", original);
    assert!(
        j.save(request(&start, &[(DETAIL, "Should fail.")]))
            .is_err()
    );
}

#[test]
fn dynamic_paths_and_recursive_macros_fail_closed() {
    let j = macro_project(false);
    for raw in [
        r"\newcommand{\Load}[1]{\input{#1}}\Load{../../../other}",
        r"\def\Fetch#1{\addbibresource{#1}}\Fetch{https://invalid.example/other.bib}",
        r"\def\Load{\Load}\Load",
        r"\def\Shell#1{\write18{#1}}",
        r"\def\Ghost{\input{\unknown}}\Ghost",
        r"\renewcommand{\includegraphics}[1]{#1}",
        r"\input{\csname Directory\endcsname/private}",
        r"\logrequest{biber}",
    ] {
        j.write(DETAIL, raw);
        let status = j.status();
        assert_eq!(status["available"], false, "{raw}: {status}");
    }
}

#[test]
#[ignore = "requires cached biblatex/Tectonic, compatible Biber, Pandoc and pdftotext"]
fn build_and_restore_real_biber_project() {
    use sha2::{Digest, Sha256};
    let j = macro_project(true);
    let start = j.status();
    assert_eq!(start["available"], true, "{start}");
    let updated = j.read(BIB).replace("2024", "2025");
    let save = j.save(request(&start, &[(BIB, &updated)])).unwrap();
    let inspect = |m: &Value, year: &str| {
        let dir = j
            .root
            .join("out/manuscript_revisions")
            .join(m["revision"]["revision_id"].as_str().unwrap());
        let receipt: Value =
            serde_json::from_slice(&fs::read(dir.join("rebuild-receipt.json")).unwrap()).unwrap();
        let b = &receipt["build"]["biber"];
        assert_eq!(b["engine"], "biber");
        assert_eq!(b["sources"][0]["path"], BIB);
        for ext in ["bcf", "bbl"] {
            let bytes = fs::read(dir.join(format!("biber/control.{ext}"))).unwrap();
            assert_eq!(
                b[format!("{ext}_sha256")],
                format!("{:x}", Sha256::digest(bytes))
            );
        }
        let pdf = Command::new("pdftotext")
            .arg(j.root.join("out/final_paper/paper.pdf"))
            .arg("-")
            .output()
            .unwrap();
        let word = Command::new("pandoc")
            .args(["-t", "plain"])
            .arg(j.root.join("out/final_paper/paper.docx"))
            .output()
            .unwrap();
        for output in [pdf, word] {
            assert!(output.status.success());
            let text = String::from_utf8(output.stdout).unwrap();
            for needle in [
                "Nested text",
                "Class text",
                "Original detail",
                "Smith",
                "Example Periodical",
                year,
            ] {
                assert!(text.contains(needle), "expected {needle}: {text}");
            }
        }
        assert!(!j.root.join("out/final_paper/demo.bcf").exists());
        assert!(!j.root.join("out/final_paper/demo.bbl").exists());
    };
    inspect(&save, "2025");
    let missing = j
        .save(request(
            &save,
            &[(DETAIL, r"\section{Details} Missing \cite{unknownKey}.")],
        ))
        .unwrap_err();
    assert!(missing.contains("original products retained"), "{missing}");
    assert_eq!(j.status()["hashes"], save["hashes"]);
    let restore = j.restore(&save["revision"]["revision_id"]).unwrap();
    inspect(&restore, "2024");
}

fn conditional_job(products: bool) -> Job {
    let j = Job::new(products, products);
    j.write(
        STYLE,
        r"\ProvidesPackage{demo}
\newif\ifshowmethod
\newcommand{\Text}{Class text}
\newcommand{\Pick}[1]{\ifnum#1>0 parts/intro\else missing\fi}
",
    );
    j.write(
        MAIN,
        r"\documentclass{sample}
\usepackage{demo,ifthen}
\input{options}
\begin{document}
\ifdefined\Edition
  \ifshowmethod
    \input{\Pick{\Edition}}
  \else
    \input{not-present}
  \fi
\fi
\ifcase\Edition
  \input{unknown}
\or
  \includegraphics{unknown}
\or
  \input{parts/detail}
\else
  \bibliography{unknown}
\fi
\ifthenelse{\equal{\Track}{accepted}\AND\NOT\isodd{\Edition}}{Camera copy.}{Draft text.}
\ifnum\numexpr\Edition*3\relax>5 Valid score.\else Broken score.\fi
\end{document}
",
    );
    j.write(
        "out/final_paper/options.tex",
        r"\showmethodtrue\def\Edition{2}\def\Track{accepted}",
    );
    j
}

#[test]
fn conditional_project_includes_only_active_dependencies() {
    let j = conditional_job(false);
    let status = j.status();
    assert_eq!(status["available"], true, "{status}");
    let files = status["project"]["files"].as_array().unwrap();
    assert_eq!(files.len(), 7, "{files:?}");
    for expected in [INTRO, DETAIL, STYLE, "out/final_paper/options.tex"] {
        assert_eq!(entry(&status, expected)["path"], expected);
    }
    for unsafe_edit in [
        r"\iftrue\input{../../../secret}\else ignored\fi",
        r"\ifcase0 \input{unrelated}\fi",
        r"\ifthenelse{\boolean{showmethod}}{\openin1=secret}{ignored}",
        r"\ifnum\unknown=1 ignored\fi",
        r"\ifshowmethod unclosed",
    ] {
        assert!(
            j.save(request(&status, &[(DETAIL, unsafe_edit)])).is_err(),
            "{unsafe_edit}"
        );
    }
    assert_eq!(status["hashes"], j.status()["hashes"]);
}

#[test]
#[ignore = "requires cached Tectonic, ifthen, Pandoc and pdftotext"]
fn conditional_project_matches_real_tex_and_word() {
    let j = conditional_job(true);
    let start = j.status();
    assert_eq!(start["available"], true, "{start}");
    let result = j
        .save(request(
            &start,
            &[(DETAIL, r"\section{Results} Chosen branch.")],
        ))
        .unwrap();
    let dir = j.root.join("out/final_paper");
    for output in [
        Command::new("pdftotext")
            .arg(dir.join("paper.pdf"))
            .arg("-")
            .output()
            .unwrap(),
        Command::new("pandoc")
            .args(["-t", "plain"])
            .arg(dir.join("paper.docx"))
            .output()
            .unwrap(),
    ] {
        assert!(output.status.success());
        let text = String::from_utf8(output.stdout).unwrap();
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        for expected in [
            "Chosen branch",
            "Intro sample",
            "Nested text",
            "Camera copy",
            "Valid score",
        ] {
            assert!(text.contains(expected), "{expected} absent from {text}");
        }
        assert!(
            !text.contains("Draft text") && !text.contains("Broken score"),
            "{text}"
        );
    }
    assert!(j.read(MAIN).contains(r"\ifcase\Edition"));
    assert_eq!(result["project"]["files"].as_array().unwrap().len(), 7);
}
