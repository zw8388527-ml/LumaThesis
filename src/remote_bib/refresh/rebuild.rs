//! Publishing a new bibliography must not leave the active source pointing at
//! an unbuildable document. Each authorized input set has one immutable folder.
//! The active TeX file is still the only pointer that switches on refresh.
use super::*;
use crate::tex_runtime;

/// Capture extra input authorizations at session creation, then verify them
/// again before use. The generated TeX and snapshot set are supplied internally.
pub(super) fn dependencies(cfg: &Refresh, dir: &Path) -> Result<BTreeMap<String, String>> {
    ensure!(
        cfg.allow_engine == cfg.rebuild && (cfg.rebuild || cfg.include.is_empty()),
        "use --rebuild and --allow-engine together for trusted projects"
    );
    let mut inputs = BTreeMap::new();
    if !cfg.rebuild {
        return Ok(inputs);
    }
    let main = name(&cfg.output)?;
    let stem = main
        .strip_suffix(".tex")
        .context("rebuild requires a lowercase .tex output")?;
    ensure!(cfg.include.len() < 127, "too many rebuild dependencies");
    let mut names = BTreeSet::from([main.to_lowercase(), format!("{stem}.pdf").to_lowercase()]);
    let mut size = 0;
    for file in &cfg.include {
        ensure!(
            names.insert(file.to_lowercase()),
            "duplicate or reserved rebuild input: {file}"
        );
        let bytes = tex_runtime::load(dir, file)?;
        size += bytes.len();
        ensure!(size <= 128 << 20, "too many rebuild input bytes");
        let digest = sha(&bytes);
        ensure!(
            !snapshot(Path::new(file), &digest)?,
            "remove --include for automatic qt-bib snapshots"
        );
        inputs.insert(file.clone(), digest);
    }
    Ok(inputs)
}

fn product(dir: &Path, file: &str, signature: &[u8]) -> Result<String> {
    let mut f = files::open(dir, file)?;
    let mut magic = vec![0; signature.len()];
    f.read_exact(&mut magic)?;
    ensure!(magic == signature, "unexpected export format: {file}");
    let mut hash = Sha256::new();
    hash.update(&magic);
    std::io::copy(&mut f, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

fn verify(dir: &Path, main: &str, expected: &BTreeMap<String, String>) -> Result<Value> {
    let mut bytes = Vec::new();
    files::open(dir, "runtime.json")?
        .take((16 << 20) + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= 16 << 20, "oversized runtime report");
    let report: Value = serde_json::from_slice(&bytes)?;
    ensure!(
        report["contract"] == "quilltrace.tex-runtime/1"
            && report["main"] == main
            && report["status"] == "verified"
            && report["offline"] == true
            && report["input_sha256"] == json!(expected),
        "unexpected rebuild inputs or report"
    );
    let frozen = report["frozen_sha256"]
        .as_object()
        .context("missing frozen source list")?;
    ensure!(
        frozen.len() <= 128 && expected.keys().all(|file| frozen.contains_key(file)),
        "missing frozen rebuild inputs"
    );
    for (file, digest) in frozen {
        ensure!(
            sha(&tex_runtime::load(dir, file)?) == *digest,
            "frozen rebuild input modified: {file}"
        );
    }
    let stem = main.strip_suffix(".tex").context("expected a .tex file")?;
    let pdf = product(dir, &format!("{stem}.pdf"), b"%PDF-")?;
    let word = product(dir, &format!("{stem}.docx"), b"PK\x03\x04")?;
    ensure!(
        report["pdf_sha256"] == pdf
            && report["original_pdf_sha256"] == pdf
            && report["docx_sha256"] == word,
        "export content changed"
    );
    Ok(json!({"pdf_sha256":pdf,"docx_sha256":word,"receipt_sha256":sha(&bytes)}))
}

impl Session {
    pub(super) fn rebuild(
        &self,
        next: &Version,
        id: &str,
        checkpoint: &impl Fn() -> Result<()>,
    ) -> Result<Value> {
        let main = name(&self.cfg.output)?;
        let stem = main.strip_suffix(".tex").context("expected a .tex file")?;
        let mut inputs = self.dependencies.clone();
        inputs.insert(main.to_owned(), id.to_owned());
        for hash in next.keys.keys() {
            inputs.insert(filename(hash), hash.clone());
        }
        ensure!(
            inputs.len() <= 128,
            "too many runtime files including bibliographies"
        );
        let key = sha(&serde_json::to_vec(&(
            env!("CARGO_PKG_VERSION"),
            main,
            &inputs,
        ))?);
        let folder = format!("qt-build-{key}");
        let dest = self.dir.join(&folder);
        let exists = match dest.symlink_metadata() {
            Ok(m) => {
                ensure!(m.is_dir() && !m.is_symlink(), "unsafe build directory");
                true
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            Err(e) => return Err(e.into()),
        };
        if !exists {
            let tmp = tempfile::tempdir_in(&self.dir)?;
            let stage = tmp.path().canonicalize()?;
            let source = stage.join(main);
            create(&source, next.local.as_bytes())?;
            let mut include = Vec::new();
            for (file, expected) in &inputs {
                if file == main {
                    continue;
                }
                checkpoint()?;
                let data = tex_runtime::load(&self.dir, file)?;
                ensure!(
                    sha(&data) == *expected,
                    "rebuild dependency changed: {file}"
                );
                let path = stage.join(file);
                fs::create_dir_all(path.parent().context("missing parent")?)?;
                create(&path, &data)?;
                include.push(file.clone());
            }
            let output = stage.join(".products");
            checkpoint()?;
            tex_runtime::Resolve {
                main: source,
                output: output.clone(),
                include,
                allow_engine: self.cfg.allow_engine,
                allow_static: true,
                word: true,
            }
            .resolve()?;
            verify(&output, main, &inputs)?;
            checkpoint()?;
            ensure!(!dest.try_exists()?, "build destination already exists");
            fs::rename(&output, &dest)?;
        }
        // Always re-read the published data, even after a cache hit. Do not
        // replace a folder containing edited products on the next poll.
        let mut result = verify(&dest, main, &inputs).context("verify published PDF and Word")?;
        result["status"] = json!(if exists { "reused" } else { "generated" });
        result["revision"] = json!(id);
        result["directory"] = json!(folder);
        result["pdf"] = json!(format!("{folder}/{stem}.pdf"));
        result["docx"] = json!(format!("{folder}/{stem}.docx"));
        result["receipt"] = json!(format!("{folder}/runtime.json"));
        Ok(result)
    }
}
