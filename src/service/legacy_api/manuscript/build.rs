use super::syntax::Kind;
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::collections::HashMap;

const LIMIT: usize = 128 << 20;

pub(super) fn tool(dir: &Path, name: &str, args: &[&str]) -> Result<()> {
    tool_at(dir, name, args, None)
}

pub(super) fn tool_at(dir: &Path, name: &str, args: &[&str], epoch: Option<u64>) -> Result<()> {
    use std::io::Seek;
    let mut errors = tempfile::tempfile()?;
    let paths = std::env::var_os("PATH").context("missing executable search path")?;
    let executable = |s: &str| format!("{s}{}", std::env::consts::EXE_SUFFIX);
    let path = std::env::split_paths(&paths)
        .filter(|p| p.is_absolute())
        .map(|p| p.join(executable(name)))
        .find(|p| p.is_file())
        .with_context(|| format!("install a local {name} for this output"))?;
    let mut command = Command::new(path);
    let fontconfig = crate::fontconfig::prepare(name, &mut command)?;
    if name == "tectonic" {
        // Automatic Biber discovery would bypass the validated, offline phase.
        let filtered = std::env::split_paths(&paths)
            .filter(|p| p.is_absolute() && !p.join(executable("biber")).is_file());
        command.env("PATH", std::env::join_paths(filtered)?);
        if let Some(epoch) = epoch {
            // Runtime probes use an identical clock, cached resources only
            // and the same filtered PATH as the static manuscript build.
            command
                .env("SOURCE_DATE_EPOCH", epoch.to_string())
                .env_remove("TEXINPUTS")
                .env_remove("BIBINPUTS");
        }
    } else if name == "biber" {
        for key in [
            "BIBINPUTS",
            "BIBER_CONFIG",
            "BIBER_CONF",
            "PERL5OPT",
            "PERL5LIB",
            "TEXINPUTS",
            "TEXMFOUTPUT",
        ] {
            command.env_remove(key);
        }
    }
    let mut child = command
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(errors.try_clone()?)
        .spawn()
        .with_context(|| format!("install a local {name} for this output"))?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            errors.rewind()?;
            let mut buffer = Vec::new();
            errors.take(8192).read_to_end(&mut buffer)?;
            let detail = String::from_utf8_lossy(&buffer);
            ensure!(
                status.success(),
                "{name} rebuild failed ({status}): {}",
                detail.trim()
            );
            if fontconfig.is_some() {
                crate::fontconfig::verify(&detail)?;
            }
            if name == "pandoc" {
                ensure!(
                    !detail.contains("Could not fetch resource")
                        && !detail.contains("Could not load include")
                        && !(detail.contains("Citeproc:") && detail.contains("not found")),
                    "incomplete Word output: {}",
                    detail.trim()
                );
            }
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(90) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("{name} timed out")
        }
        std::thread::sleep(Duration::from_millis(60));
    }
}

// The sandboxed Pandoc reader cannot open arbitrary local resources.
// Pass validated images as data URLs and verify the resulting ZIP entries.
struct WordAssets {
    count: usize,
    pages: HashMap<(String, u32), Vec<u8>>,
    expected: HashSet<String>,
    started: Instant,
}

impl WordAssets {
    fn insert(&mut self, out: &mut String, bytes: &[u8], page: u32, name: &str) -> Result<()> {
        let data = if bytes.starts_with(b"%PDF-") {
            let key = (hash(bytes), page);
            if !self.pages.contains_key(&key) {
                ensure!(
                    self.started.elapsed() < Duration::from_secs(90),
                    "PDF illustration conversion timed out"
                );
                let tmp = tempfile::tempdir()?;
                let dir = tmp.path().canonicalize()?;
                staged(&dir, Path::new("image.pdf"), bytes)?;
                let index = page.to_string();
                tool(
                    &dir,
                    "pdftoppm",
                    &[
                        "-singlefile",
                        "-png",
                        "-f",
                        &index,
                        "-l",
                        &index,
                        "-scale-to",
                        "2048",
                        "image.pdf",
                        "image",
                    ],
                )?;
                let png = read(&dir, &dir.join("image.png"), 32 << 20)?;
                self.pages.insert(key.clone(), png);
            }
            self.pages[&key].as_slice()
        } else {
            bytes
        };
        let mime = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            "image/png"
        } else if data.starts_with(b"\xff\xd8\xff") {
            "image/jpeg"
        } else {
            bail!("Word requires a PNG, JPEG or PDF graphic: {name}");
        };
        ensure!(
            out.len() + data.len().div_ceil(3) * 4 < LIMIT,
            "embedded images too large"
        );
        self.expected.insert(hash(data));
        out.push_str(&format!("data:{mime};base64,"));
        STANDARD.encode_string(data, out);
        Ok(())
    }
}

pub(super) fn staged(dir: &Path, path: &Path, data: &[u8]) -> Result<()> {
    use std::io::Write;
    let target = dir.join(path);
    fs::create_dir_all(target.parent().context("missing stage directory")?)?;
    fs::File::create_new(target)?.write_all(data)?;
    Ok(())
}

impl Project {
    fn pdf(&self, j: &Job, dest: &Path, biber: &mut Value) -> Result<Vec<u8>> {
        let engine = j.job["manuscript"]["pdf_engine"].as_str().unwrap_or("auto");
        ensure!(
            matches!(engine, "auto" | "tectonic"),
            "controlled builds require pdf_engine=auto or tectonic"
        );
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        for (name, entry) in &self.files {
            if self.biber && *name == self.main {
                staged(&root, Path::new(name), self.biber_source()?.as_bytes())?;
            } else {
                staged(&root, Path::new(name), &entry.bytes)?;
            }
        }
        let source = root.join(&self.main);
        let name = source
            .file_name()
            .and_then(|v| v.to_str())
            .context("invalid source basename")?;
        let dir = source.parent().context("invalid source directory")?;
        let output = source.with_extension("pdf");
        ensure!(
            !name.starts_with('-') && !output.try_exists()?,
            "unsafe TeX input or output name"
        );
        if self.biber {
            *biber = self.bibliography(j, &root, &source, dest)?;
        }
        tool(
            dir,
            "tectonic",
            &["--untrusted", "--only-cached", "--keep-logs", name],
        )?;
        if source.with_extension("log").try_exists()? {
            let log = read(&root, &source.with_extension("log"), MAX_TEX)?;
            let log = String::from_utf8_lossy(&log);
            ensure!(
                !log.contains("There were undefined citations")
                    && !log.contains("There were undefined references")
                    && !log.contains("Please (re)run Biber"),
                "unresolved TeX references or citations"
            );
        }
        let bytes = read(&root, &output, LIMIT as u64)?;
        ensure!(bytes.starts_with(b"%PDF-"), "invalid rebuilt PDF");
        Ok(bytes)
    }

    fn expand(
        &self,
        key: &str,
        out: &mut String,
        assets: &mut WordAssets,
        depth: usize,
    ) -> Result<()> {
        assets.count += 1;
        ensure!(
            assets.count <= 8192 && depth <= 32,
            "too many expanded inputs"
        );
        let entry = &self.files[key];
        let text = &entry.expanded;
        let mut start = 0;
        for link in &entry.links {
            out.push_str(&text[start..link.span.start]);
            start = link.span.end;
            match link.kind {
                Kind::Input | Kind::Include | Kind::Subfile => {
                    let target = link.target.as_deref().context("missing included file")?;
                    if link.kind == Kind::Include {
                        out.push_str("\n\\clearpage\n");
                    }
                    if link.kind == Kind::Subfile {
                        let mut child = String::new();
                        self.expand(target, &mut child, assets, depth + 1)?;
                        let sections = parse(&child)?;
                        out.push_str(
                            &child[sections.preamble.len()..child.len() - sections.ending.len()],
                        );
                    } else {
                        self.expand(target, out, assets, depth + 1)?;
                    }
                    out.push('\n');
                }
                Kind::Graphic => {
                    let name = link.target.as_deref().context("missing graphic")?;
                    let data = &self.files[name].bytes;
                    assets.insert(out, data, link.page, name)?;
                }
                Kind::GraphicPath | Kind::Bib | Kind::BibStyle => {}
                Kind::Package | Kind::Class => out.push_str(&text[link.span.clone()]),
            }
            ensure!(out.len() <= LIMIT, "expanded text too large");
        }
        out.push_str(&text[start..]);
        ensure!(out.len() <= LIMIT, "expanded text too large");
        Ok(())
    }

    pub(super) fn word(&self) -> Result<Vec<u8>> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let mut args = vec![
            "--sandbox",
            "-f",
            "latex",
            "-t",
            "docx",
            "--number-sections",
            "main.tex",
            "-o",
            "main.docx",
        ];
        let mut tex = String::new();
        let mut bibs = Vec::new();
        for entry in self.files.values() {
            if entry.kind == "bibliography" {
                let name = format!("references-{}.bib", bibs.len());
                staged(&root, Path::new(&name), &entry.bytes)?;
                bibs.push(format!("--bibliography={name}"));
            }
        }
        if !bibs.is_empty() {
            args.push("--citeproc");
            args.extend(bibs.iter().map(String::as_str));
        }
        let mut assets = WordAssets {
            count: 0,
            pages: HashMap::new(),
            expected: HashSet::new(),
            started: Instant::now(),
        };
        self.expand(&self.main, &mut tex, &mut assets, 0)?;
        staged(&root, Path::new("main.tex"), tex.as_bytes())?;
        tool(&root, "pandoc", &args)?;
        let bytes = read(&root, &root.join("main.docx"), LIMIT as u64)?;
        let mut doc = zip::ZipArchive::new(std::io::Cursor::new(&bytes))?;
        ensure!(
            doc.by_name("word/document.xml").is_ok(),
            "invalid rebuilt DOCX"
        );
        let mut remaining = LIMIT as u64;
        for idx in 0..doc.len() {
            let entry = doc.by_index(idx)?;
            if entry.name().starts_with("word/media/") {
                let mut data = Vec::new();
                entry.take(remaining + 1).read_to_end(&mut data)?;
                ensure!(data.len() as u64 <= remaining, "oversized Word media");
                remaining -= data.len() as u64;
                assets.expected.remove(&hash(data));
            }
        }
        ensure!(
            assets.expected.is_empty(),
            "Word omitted or replaced a required image"
        );
        Ok(bytes)
    }

    pub fn compile(
        &self,
        j: &Job,
        m: &Manuscript,
        dest: &Path,
        biber: &mut Value,
    ) -> Result<Vec<(usize, Vec<u8>)>> {
        let mut artifacts = Vec::new();
        if m.pdf {
            artifacts.push((1, self.pdf(j, dest, biber)?));
        }
        if m.word {
            artifacts.push((2, self.word()?));
        }
        Ok(artifacts)
    }
}
