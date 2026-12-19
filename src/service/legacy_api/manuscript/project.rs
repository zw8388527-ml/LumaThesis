//! A revision owns only the reachable, literal inputs of its root document.
//! Everything else in the job, including other revisions, stays out of the build.
use super::syntax::{self, Kind};
use super::*;
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

const MAX_FILES: usize = 512;
const MAX_BYTES: u64 = 128 << 20;
type Changes = BTreeMap<String, Arc<[u8]>>;

pub(super) struct Link {
    pub span: Range<usize>,
    pub kind: Kind,
    pub target: Option<String>,
    pub page: u32,
}

pub(super) struct Entry {
    pub kind: &'static str,
    pub bytes: Arc<[u8]>,
    pub digest: String,
    pub(super) snapshot: bool,
    pub links: Vec<Link>,
    pub expanded: String,
}

impl Entry {
    fn editable(&self) -> bool {
        !self.snapshot
            && matches!(
                self.kind,
                "main" | "tex" | "bibliography" | "class" | "package"
            )
    }
}

pub(super) struct Project {
    pub main: String,
    pub files: BTreeMap<String, Entry>,
    pub biber: bool,
    pub digest: String,
}

fn relative(j: &Job, path: &Path) -> Result<String> {
    Ok(path
        .strip_prefix(&j.root)?
        .to_str()
        .context("non-UTF-8 project path")?
        .replace(std::path::MAIN_SEPARATOR, "/"))
}

// TeX resolves ordinary inputs relative to the main file's working directory.
// Normalize each step under project_root, checking even intermediate symlinks.
fn resolve(j: &Job, dir: &Path, name: &str) -> Result<PathBuf> {
    ensure!(
        !name.is_empty()
            && name.len() <= 1024
            && !name.starts_with(['/', '-', '~'])
            && !name.contains([
                '\\', ':', '"', '<', '>', '|', '?', '*', '$', '%', '#', '{', '}', '^'
            ])
            && !name.chars().any(char::is_control),
        "unsafe or dynamic TeX path: {name}"
    );
    let mut path = dir.to_owned();
    for part in name.split('/') {
        match part {
            "." | "" => continue,
            ".." => ensure!(path != j.root && path.pop(), "TeX input outside project"),
            _ => path = scoped(&j.root, path.join(part))?,
        }
    }
    Ok(path)
}

struct Scan<'a> {
    j: &'a Job,
    m: &'a Manuscript,
    dir: &'a Path,
    changes: &'a Changes,
    files: BTreeMap<String, Entry>,
    active: HashSet<String>,
    aliases: HashSet<String>,
    graphics: Vec<PathBuf>,
    bytes: u64,
    references: usize,
    biber: bool,
}

impl Scan<'_> {
    fn file(
        &mut self,
        path: &Path,
        kind: &'static str,
        macros: &mut syntax::Macros,
    ) -> Result<String> {
        let key = relative(self.j, path)?;
        let folded = key.to_lowercase();
        ensure!(!self.active.contains(&folded), "cyclic TeX input: {key}");
        if self.files.contains_key(&key) {
            return Ok(key);
        }
        ensure!(
            self.aliases.insert(folded.clone()),
            "ambiguous TeX filename: {key}"
        );
        ensure!(
            self.aliases.len() <= MAX_FILES && self.active.len() < 32,
            "TeX project exceeds file or nesting limit"
        );
        let canonical = path.canonicalize()?;
        ensure!(
            !path.starts_with(&self.m.revisions)
                && !canonical.starts_with(&self.m.revisions)
                && !self.m.paths[1..]
                    .iter()
                    .any(|p| p == path || p.canonicalize().is_ok_and(|output| output == canonical)),
            "revision backups and products cannot be TeX inputs"
        );
        let max = if kind == "graphic" { 64 << 20 } else { MAX_TEX };
        let data = match self.changes.get(&key) {
            Some(content) => content.clone(),
            None if self.changes.is_empty() => Arc::from(
                read(&self.j.root, path, max.min(MAX_BYTES - self.bytes))
                    .with_context(|| format!("read TeX input {key}"))?,
            ),
            None => bail!("undeclared input in revised TeX: {key}"),
        };
        self.bytes += data.len() as u64;
        ensure!(
            self.bytes <= MAX_BYTES && data.len() as u64 <= max,
            "TeX project too large"
        );
        self.active.insert(folded.clone());
        let mut links = Vec::new();
        let mut expanded = String::new();
        if kind == "bibliography" {
            syntax::check_bibliography(std::str::from_utf8(&data)?)?;
        }
        if !matches!(kind, "graphic" | "bibliography" | "bibliography_style") {
            let text =
                std::str::from_utf8(&data).with_context(|| format!("UTF-8 required for {key}"))?;
            expanded = macros
                .expand(text, &mut |macros, reference| {
                    self.biber |= reference.biber;
                    self.references += reference.names.len();
                    ensure!(self.references <= 4096, "too many project references");
                    let mut target = None;
                    if reference.kind == Kind::GraphicPath {
                        let dirs = reference
                            .names
                            .iter()
                            .map(|name| resolve(self.j, self.dir, name))
                            .collect::<Result<Vec<_>>>()?;
                        ensure!(dirs.len() <= 16, "too many graphics paths");
                        self.graphics = dirs;
                    } else {
                        for name in reference.names {
                            target = self.find(reference.kind, &name, macros)?;
                        }
                    }
                    links.push(Link {
                        span: reference.span,
                        kind: reference.kind,
                        target,
                        page: reference.page,
                    });
                    Ok(())
                })
                .with_context(|| format!("parse {key}"))?;
        }
        self.active.remove(&folded);
        let digest = hash(&data);
        let snapshot = kind == "bibliography" && crate::remote_bib::snapshot(path, &digest)?;
        self.files.insert(
            key.clone(),
            Entry {
                kind,
                digest,
                snapshot,
                bytes: data,
                links,
                expanded,
            },
        );
        Ok(key)
    }

    fn find(
        &mut self,
        kind: Kind,
        name: &str,
        macros: &mut syntax::Macros,
    ) -> Result<Option<String>> {
        use Kind::*;
        let (role, extensions, system) = match kind {
            Input
                if ["bbl", "tikz", "ltx"]
                    .contains(&name.rsplit('.').next().unwrap_or_default())
                    && name.contains('.') =>
            {
                ("tex", &["bbl", "tikz", "ltx"][..], false)
            }
            Input | Include | Subfile => ("tex", &["tex"][..], false),
            Package => ("package", &["sty"][..], true),
            Class => ("class", &["cls"][..], true),
            Bib => ("bibliography", &["bib"][..], false),
            BibStyle => ("bibliography_style", &["bst"][..], true),
            Graphic => ("graphic", &["pdf", "png", "jpg", "jpeg"][..], false),
            GraphicPath => unreachable!(),
        };
        let explicit = Path::new(name)
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| extensions.iter().any(|e| ext.eq_ignore_ascii_case(e)));
        let mut dirs = vec![self.dir.to_owned()];
        if kind == Graphic {
            dirs.extend(self.graphics.iter().cloned());
        }
        for ext in extensions {
            let filename = if explicit {
                name.to_owned()
            } else {
                format!("{name}.{ext}")
            };
            for dir in &dirs {
                let path = resolve(self.j, dir, &filename)?;
                if path.try_exists()? {
                    return self.file(&path, role, macros).map(Some);
                }
            }
            if explicit {
                break;
            }
        }
        ensure!(
            system && !name.contains('/'),
            "missing local {role} dependency: {name}"
        );
        Ok(None)
    }
}

impl Project {
    pub fn load(j: &Job, m: &Manuscript) -> Result<Self> {
        Self::scan(j, m, &Changes::new())
    }

    fn scan(j: &Job, m: &Manuscript, changes: &Changes) -> Result<Self> {
        let dir = m.paths[0].parent().context("invalid TeX source")?;
        let mut scan = Scan {
            j,
            m,
            dir,
            changes,
            files: BTreeMap::new(),
            active: HashSet::new(),
            aliases: HashSet::new(),
            graphics: Vec::new(),
            bytes: 0,
            references: 0,
            biber: false,
        };
        let mut macros = syntax::Macros::default();
        let main = scan.file(&m.paths[0], "main", &mut macros)?;
        // The upstream Word flow uses references.bib when no \bibliography is given.
        if m.word && !scan.files.values().any(|v| v.kind == "bibliography") {
            let default = scoped(&j.root, dir.join("references.bib"))?;
            if default.try_exists()? {
                scan.file(&default, "bibliography", &mut macros)?;
            }
        }
        let mut project = Project {
            main,
            files: scan.files,
            biber: scan.biber,
            digest: String::new(),
        };
        project.digest = hash(serde_json::to_vec(&project.manifest())?);
        parse(std::str::from_utf8(project.source())?)?;
        Ok(project)
    }

    pub fn source(&self) -> &[u8] {
        &self.files[&self.main].bytes
    }

    pub fn manifest(&self) -> Value {
        let list = self.files.iter().map(|(path,v)|json!({
            "path":path,"kind":v.kind,"size":v.bytes.len(),"sha256":v.digest,"editable":v.editable()
        })).collect::<Vec<_>>();
        json!(list)
    }

    pub fn status(&self) -> Value {
        let mut files = self.manifest();
        let mut remaining = 2 << 20;
        for (record, entry) in files
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .zip(self.files.values())
        {
            if entry.editable()
                && self.files.len() > 1
                && entry.bytes.len() <= remaining
                && let Ok(source) = std::str::from_utf8(&entry.bytes)
            {
                record["content"] = json!(source);
                remaining -= entry.bytes.len();
            }
        }
        json!({"root_file":self.main,"biber":self.biber,"sha256":self.digest,"files":files})
    }

    pub fn candidate(&self, j: &Job, m: &Manuscript, p: &Value, restore: bool) -> Result<Self> {
        let mut changes = Changes::new();
        let mut expected = Value::Null;
        if p.get("base_project_sha256").is_some() || (!restore && self.files.len() > 1) {
            ensure!(
                p["base_project_sha256"] == self.digest,
                "base_project_sha256 mismatch"
            );
        }
        if restore {
            let id = identifier(field(p, "revision_id")?)?;
            let folder = scoped(&m.revisions, id)?;
            let receipt = j.json(&folder.join("rebuild-receipt.json"))?;
            ensure!(
                receipt["revision_id"] == id
                    && crate::compat::marker(
                        &receipt["contract"],
                        "quilltrace5.manuscript-rebuild"
                    ),
                "invalid revision receipt"
            );
            expected = receipt["before_hashes"].clone();
            let mut remaining = MAX_BYTES;
            for (name, entry) in &self.files {
                let max = if entry.kind == "graphic" {
                    64 << 20
                } else {
                    MAX_TEX
                };
                let bytes = read(
                    &j.root,
                    &folder.join("before").join(name),
                    remaining.min(max),
                )?;
                remaining -= bytes.len() as u64;
                ensure!(
                    entry.editable() || hash(&bytes) == entry.digest,
                    "read-only input changed: {name}"
                );
                if entry.editable() {
                    changes.insert(name.clone(), Arc::from(bytes));
                }
            }
        } else {
            ensure!(
                p["base_source_sha256"] == self.files[&self.main].digest,
                "base_source_sha256 mismatch"
            );
            if p.get("sections").is_some() {
                let edited = render(&parse(std::str::from_utf8(self.source())?)?, p)?;
                changes.insert(self.main.clone(), Arc::from(edited));
            } else {
                ensure!(
                    p.get("front_matter").is_none(),
                    "front_matter requires sections"
                );
            }
            if let Some(files) = p.get("files") {
                let edits = files.as_array().context("files must be an array")?;
                ensure!(
                    (1..=MAX_FILES).contains(&edits.len()),
                    "invalid number of edited files"
                );
                for edit in edits {
                    let path = field(edit, "path")?;
                    let item = self
                        .files
                        .get(path)
                        .context("only known project files may be edited")?;
                    ensure!(
                        item.editable() && edit["base_sha256"] == item.digest,
                        "read-only or outdated file: {path}"
                    );
                    let data = edit["content"]
                        .as_str()
                        .context("expected UTF-8 file content")?;
                    ensure!(
                        data.len() as u64 <= MAX_TEX && !data.contains('\0'),
                        "invalid file content"
                    );
                    ensure!(
                        changes
                            .insert(path.to_owned(), Arc::from(data.as_bytes()))
                            .is_none(),
                        "duplicate edit for {path}"
                    );
                }
            }
            ensure!(!changes.is_empty(), "provide sections or files");
        }
        for (key, entry) in &self.files {
            changes
                .entry(key.clone())
                .or_insert_with(|| entry.bytes.clone());
        }
        let candidate = Self::scan(j, m, &changes)?;
        ensure!(
            candidate.files.keys().eq(self.files.keys()),
            "project files changed; update the local project before revising it"
        );
        if restore {
            ensure!(
                expected["source_sha256"] == candidate.files[&candidate.main].digest
                    && (self.files.len() == 1 || expected["project_sha256"] == candidate.digest),
                "backup hash mismatch"
            );
        }
        Ok(candidate)
    }

    pub fn save(&self, j: &Job, dir: &Path) -> Result<()> {
        for (path, entry) in &self.files {
            j.write(&dir.join(path), &entry.bytes)?;
        }
        Ok(())
    }
}
