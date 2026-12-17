//! Reuse the manuscript compiler's local bibliography and Word gates for
//! engine-selected TeX. Called only for private, newly staged directories.
use super::*;
use std::collections::BTreeMap;

fn staged_job(root: &Path) -> Job {
    Job {
        path: root.join("integration_job.json"),
        state_path: root.join("integration_state.json"),
        root: root.into(),
        out: root.into(),
        final_dir: root.into(),
        figures: root.join("figures"),
        job: Value::Null,
        digest: String::new(),
    }
}

pub(crate) fn render_runtime(
    root: &Path,
    main: &str,
    bibs: Option<&[String]>,
    epoch: u64,
) -> Result<(Vec<u8>, String, Value)> {
    let mut receipt = Value::Null;
    let source = root.join(main);
    if let Some(bibs) = bibs {
        let job = staged_job(root);
        let mut files = BTreeMap::new();
        for name in std::iter::once(main).chain(bibs.iter().map(String::as_str)) {
            let bytes = read(root, &root.join(name), MAX_TEX)?;
            let digest = hash(&bytes);
            files.insert(
                name.to_owned(),
                project::Entry {
                    kind: if name == main { "main" } else { "bibliography" },
                    digest,
                    bytes: bytes.into(),
                    snapshot: false,
                    links: vec![],
                    expanded: String::new(),
                },
            );
        }
        let project = Project {
            main: main.to_owned(),
            files,
            biber: true,
            digest: String::new(),
        };
        crate::save(&source, project.biber_source()?.as_bytes())?;
        receipt =
            project.bibliography_at(&job, root, &source, &root.join("qt-receipts"), Some(epoch))?;
    }
    build::tool_at(
        root,
        "tectonic",
        &[
            "--untrusted",
            "--only-cached",
            "--keep-logs",
            "-Z",
            "deterministic-mode",
            main,
        ],
        Some(epoch),
    )?;
    let log = String::from_utf8(read(root, &source.with_extension("log"), MAX_TEX)?)?;
    ensure!(
        ![
            "There were undefined citations",
            "There were undefined references",
            "Please (re)run Biber",
            "Label(s) may have changed",
            "Rerun to get cross-references right"
        ]
        .iter()
        .any(|x| log.contains(x)),
        "runtime build has unresolved citations or unstable references"
    );
    let pdf = read(root, &source.with_extension("pdf"), 128 << 20)?;
    ensure!(pdf.starts_with(b"%PDF-"), "missing runtime PDF");
    Ok((pdf, log, receipt))
}

/// Inspect the newly generated PDF under the compiler's tool timeout and
/// PATH policy. Keep Poppler output separate from permitted manuscript files.
pub(crate) fn read_runtime_pdf(root: &Path, main: &str) -> Result<String> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().canonicalize()?;
    let bytes = read(root, &root.join(main).with_extension("pdf"), 128 << 20)?;
    build::staged(&dir, Path::new("paper.pdf"), &bytes)?;
    build::tool(
        &dir,
        "pdftotext",
        &["-enc", "UTF-8", "paper.pdf", "paper.txt"],
    )?;
    Ok(String::from_utf8(read(
        &dir,
        &dir.join("paper.txt"),
        16 << 20,
    )?)?)
}

pub(crate) fn verify_frozen(
    root: &Path,
    main: &str,
    word: bool,
) -> Result<(Value, Option<Vec<u8>>)> {
    let job = staged_job(root);
    let src = root.join(main);
    let m = Manuscript {
        paths: [
            src.clone(),
            src.with_extension("pdf"),
            src.with_extension("docx"),
        ],
        revisions: root.join("manuscript_revisions"),
        pdf: false,
        word,
    };
    let project = Project::load(&job, &m)?;
    let bytes = word.then(|| project.word()).transpose()?;
    Ok((project.manifest(), bytes))
}
