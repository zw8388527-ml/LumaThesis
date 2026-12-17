//! Freeze dynamic TeX branches only after two independent offline observations
//! and byte-for-byte reproduction of the uninstrumented PDF.
mod branches;
mod calls;
mod inputs;
mod names;
use crate::{
    service::{self, files},
    tex_syntax,
};
use anyhow::{Context, Result, bail, ensure};
use branches::{Choices, Test};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(clap::Args)]
pub struct Resolve {
    /// Entry point of a trusted local TeX document.
    main: PathBuf,
    /// New directory that receives frozen source, PDF and runtime.json.
    #[arg(long)]
    output: PathBuf,
    /// Explicit dependency relative to the main file. Repeat for additional files.
    #[arg(long)]
    include: Vec<String>,
    /// Allow four isolated, offline Tectonic runs on these files.
    #[arg(long)]
    allow_engine: bool,
    /// Also render a Word copy with the manuscript pipeline's sandboxed Pandoc.
    #[arg(long)]
    word: bool,
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn safe_name(name: &str) -> Result<()> {
    files::relative_path(name)?;
    ensure!(
        name.len() <= 512
            && name.split('/').all(|part| !part.starts_with(['.', '-'])
                && part
                    .chars()
                    .all(|ch| ch.is_alphanumeric() || "._-+".contains(ch))),
        "expected literal relative runtime path: {name}"
    );
    Ok(())
}

fn load(dir: &Path, name: &str) -> Result<Vec<u8>> {
    safe_name(name)?;
    let ext = Path::new(name)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let max = match ext {
        "tex" | "bib" => 8 << 20,
        "png" | "jpg" | "jpeg" | "pdf" => 64 << 20,
        _ => bail!("unsupported runtime input type: {name}"),
    };
    let mut data = Vec::new();
    files::open(dir, name)?
        .take(max + 1)
        .read_to_end(&mut data)?;
    ensure!(
        data.len() <= max as usize,
        "oversized runtime input: {name}"
    );
    if ext == "bib" {
        crate::remote_bib::snapshot(Path::new(name), &hash(&data))?;
        tex_syntax::check_bibliography(std::str::from_utf8(&data)?)?;
    }
    Ok(data)
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let path = dir.join(name);
    fs::create_dir_all(path.parent().context("missing parent")?)?;
    fs::File::create_new(path)?.write_all(bytes)?;
    Ok(())
}

#[derive(Clone, Copy)]
enum Mode<'a> {
    Original,
    Trace(&'a str),
    Frozen(&'a Choices),
}

#[derive(Default)]
struct Project {
    main: String,
    files: BTreeMap<String, Vec<u8>>,
    nodes: Vec<Test>,
    prepared: BTreeMap<String, String>,
    calls: BTreeMap<String, usize>,
    generated: Vec<String>,
    copies: BTreeMap<String, String>,
    bibs: Vec<String>,
    biber: bool,
    epoch: u64,
}
impl Project {
    fn read(opt: &Resolve, dir: &Path) -> Result<Self> {
        let main = opt
            .main
            .file_name()
            .and_then(|s| s.to_str())
            .context("invalid input filename")?;
        ensure!(
            main.ends_with(".tex") && opt.include.len() <= 127,
            "expected .tex and at most 127 dependencies"
        );
        let mut project = Self {
            main: main.to_owned(),
            epoch: SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
            ..Self::default()
        };
        let mut names = BTreeSet::new();
        let mut flags = BTreeSet::new();
        let mut total = 0;
        let declared = regex::Regex::new(r"\\newif\s*\\(if[A-Za-z@]+)")?;
        let mut sources = BTreeMap::new();
        for name in std::iter::once(main).chain(opt.include.iter().map(String::as_str)) {
            ensure!(
                names.insert(name.to_lowercase())
                    && !name
                        .eq_ignore_ascii_case(&format!("{}.pdf", main.trim_end_matches(".tex")))
                    && !name.starts_with("qt-receipts/"),
                "duplicate or reserved runtime input: {name}"
            );
            let data = load(dir, name)?;
            total += data.len();
            ensure!(total <= 128 << 20, "runtime inputs exceed 128 MiB");
            if name.ends_with(".tex") {
                let src = std::str::from_utf8(&data)?;
                ensure!(
                    !src.contains("^^") && !src.contains('\0'),
                    "unsafe TeX escapes"
                );
                let normalized = names::normalize(src)?;
                if normalized != src {
                    project.generated.push(name.into());
                }
                let clean = tex_syntax::visible(&normalized)?;
                project.preflight(&clean)?;
                for cap in declared.captures_iter(&clean) {
                    flags.insert(cap[1].to_owned());
                }
                sources.insert(name.to_owned(), normalized);
            } else if name.ends_with(".bib") {
                project.bibs.push(name.to_owned());
            }
            project.files.insert(name.to_owned(), data);
        }
        project.calls = calls::expand(&mut sources)?;
        project.copies = inputs::specialize(main, &mut sources, project.files.len())?;
        let mut prepared_total = 0;
        for (name, src) in sources {
            prepared_total += src.len();
            ensure!(
                prepared_total <= 128 << 20,
                "prepared TeX project exceeds 128 MiB"
            );
            let clean = tex_syntax::visible(&src)?;
            branches::collect(&name, &clean, &flags, &mut project.nodes)?;
            if project.files.get(&name).map(Vec::as_slice) != Some(src.as_bytes()) {
                ensure!(!src.contains("^^"), "unsafe expanded TeX escapes");
                project.preflight(&clean)?;
                project.prepared.insert(name, src);
            }
        }
        ensure!(
            !project.nodes.is_empty() || !project.generated.is_empty(),
            "no runtime conditions found"
        );
        Ok(project)
    }

    fn preflight(&mut self, clean: &str) -> Result<()> {
        for link in tex_syntax::runtime_inputs(clean)? {
            self.biber |= link.biber;
            for path in link.names {
                let path = path.strip_prefix("./").unwrap_or(&path);
                let path = if link.kind == tex_syntax::Kind::GraphicPath {
                    path.trim_end_matches('/')
                } else {
                    path
                };
                safe_name(path)?;
            }
        }
        Ok(())
    }

    fn stage(&self, dir: &Path, mode: Mode<'_>) -> Result<()> {
        for (name, data) in self.files.iter().chain(
            self.copies
                .iter()
                .map(|(key, original)| (key, &self.files[original])),
        ) {
            if self.copies.contains_key(name) && matches!(mode, Mode::Original) {
                continue;
            }
            let first = self.nodes.partition_point(|n| n.file < *name);
            let last = self.nodes.partition_point(|n| n.file <= *name);
            let nodes = &self.nodes[first..last];
            if (nodes.is_empty() && !self.prepared.contains_key(name))
                || matches!(mode, Mode::Original)
            {
                write(dir, name, data)?;
            } else {
                let raw = self
                    .prepared
                    .get(name)
                    .map(String::as_str)
                    .unwrap_or(std::str::from_utf8(data)?);
                let src = match mode {
                    Mode::Original => unreachable!(),
                    Mode::Trace(tag) => branches::trace(raw, nodes, tag),
                    Mode::Frozen(choices) => branches::freeze(raw, nodes, choices)?,
                };
                write(dir, name, src.as_bytes())?;
            }
        }
        Ok(())
    }

    fn render(&self, mode: Mode<'_>) -> Result<(Vec<u8>, String, Value)> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        self.stage(&root, mode)?;
        service::render_runtime(
            &root,
            &self.main,
            self.biber.then_some(&self.bibs),
            self.epoch,
        )
    }

    fn trace(&self, expected: &str) -> Result<Choices> {
        let tag = format!("QT{}", uuid::Uuid::new_v4().simple());
        let (pdf, log, _) = self.render(Mode::Trace(&tag))?;
        ensure!(
            hash(&pdf) == expected,
            "instrumentation changed the PDF or the original is unstable"
        );
        branches::choices(&log, &tag, &self.nodes)
    }

    fn hashes(&self, dir: &Path) -> Result<BTreeMap<String, String>> {
        self.files
            .keys()
            .map(|name| Ok((name.clone(), hash(&load(dir, name)?))))
            .collect()
    }
}

fn parent(dir: &Path) -> Result<PathBuf> {
    Ok(dir
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?)
}

impl Resolve {
    pub fn run(self) -> Result<bool> {
        ensure!(
            self.allow_engine,
            "--allow-engine is required for this trusted local document"
        );
        ensure!(
            self.output.file_name().is_some() && self.output.symlink_metadata().is_err(),
            "choose a new output directory"
        );
        let dest = parent(&self.output)?;
        let dir = parent(&self.main)?;
        let project = Project::read(&self, &dir)?;
        let input: BTreeMap<_, _> = project
            .files
            .iter()
            .map(|(k, v)| (k.clone(), hash(v)))
            .collect();
        let expected = hash(
            &project
                .render(Mode::Original)
                .context("original TeX build")?
                .0,
        );
        let choices = project.trace(&expected).context("first runtime probe")?;
        ensure!(
            choices == project.trace(&expected).context("second runtime probe")?,
            "unstable runtime branch choices"
        );
        let tmp = tempfile::tempdir_in(dest)?;
        let root = tmp.path().canonicalize()?;
        project.stage(&root, Mode::Frozen(&choices))?;
        let (reachable, docx) = service::verify_frozen(&root, &project.main, self.word)
            .context("validate selected TeX")?;
        let (pdf, _, biber) = project
            .render(Mode::Frozen(&choices))
            .context("compile frozen TeX")?;
        ensure!(
            hash(&pdf) == expected,
            "frozen TeX did not reproduce the original PDF"
        );
        let stem = project.main.strip_suffix(".tex").unwrap();
        write(&root, &format!("{stem}.pdf"), &pdf)?;
        if let Some(bytes) = docx.as_ref() {
            write(&root, &format!("{stem}.docx"), bytes)?;
        }
        let decisions = project
            .nodes
            .iter()
            .map(|node| {
                let chosen = choices.get(&node.id).map(Vec::as_slice).unwrap_or_default();
                let uniform = chosen.first().filter(|first| chosen.iter().all(|x|x==*first));
                json!({"id":node.id,"file":node.file,"command":node.command,
                "source_bytes":(!project.prepared.contains_key(&node.file)).then_some([node.span.start,node.span.end]),
                "probe_bytes":[node.span.start,node.span.end],
                "choice":uniform,"sequence":chosen,"executions":chosen.len()})
            })
            .collect::<Vec<_>>();
        let mut frozen = project.hashes(&root)?;
        for name in project.copies.keys() {
            frozen.insert(name.clone(), hash(&load(&root, name)?));
        }
        let report = json!({"contract":"quilltrace.tex-runtime/1","main":project.main,"epoch":project.epoch,
            "engine":"tectonic","offline":true,"observations":2,"status":"verified",
            "input_sha256":input,"frozen_sha256":frozen,"input_copies":project.copies,
            "generated_names_in":project.generated, "macro_calls":project.calls,
            "prepared_sha256":project.prepared.iter().map(|(n,src)|(n,hash(src.as_bytes()))).collect::<BTreeMap<_,_>>(),
            "decisions":decisions,"reachable":reachable,"biber":biber,
            "original_pdf_sha256":expected,"pdf_sha256":hash(&pdf),"docx_sha256":docx.as_deref().map(hash)});
        let body = serde_json::to_string_pretty(&report)?;
        write(&root, "runtime.json", body.as_bytes())?;
        ensure!(
            project.hashes(&dir)? == input,
            "input changed during runtime resolution"
        );
        ensure!(
            self.output.symlink_metadata().is_err(),
            "output already exists"
        );
        fs::rename(tmp.path(), &self.output)?;
        println!("{body}");
        Ok(true)
    }
}
