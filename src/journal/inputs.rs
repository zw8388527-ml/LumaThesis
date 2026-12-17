//! Expand local macro definitions and child documents for counting, with the same lexer as the editor.
use super::*;
use crate::{
    service::files,
    tex_syntax::{self, Kind},
};
use std::{borrow::Cow, io::Read};

const MAX: usize = 32 << 20;

struct Inputs {
    dir: PathBuf,
    stack: BTreeSet<String>,
    hashes: BTreeMap<String, String>,
    count: usize,
    remaining: usize,
}

pub(super) fn expand<'a>(path: &Path, raw: &'a [u8]) -> Result<(Cow<'a, [u8]>, Vec<Value>)> {
    if extension(path) != "tex" {
        return Ok((Cow::Borrowed(raw), Vec::new()));
    }
    let path = path.canonicalize()?;
    let mut project = Inputs {
        dir: path.parent().context("missing TeX directory")?.to_owned(),
        stack: BTreeSet::from([path
            .file_name()
            .and_then(|s| s.to_str())
            .context("invalid TeX file")?
            .to_lowercase()]),
        hashes: BTreeMap::new(),
        count: 0,
        remaining: MAX,
    };
    let mut out = String::new();
    project.append(raw, false, &mut out, &mut tex_syntax::Macros::default())?;
    let manifest = project
        .hashes
        .into_iter()
        .map(|(path, sha)| json!({"path":path,"sha256":sha}))
        .collect();
    Ok((Cow::Owned(out.into_bytes()), manifest))
}

impl Inputs {
    fn append(
        &mut self,
        raw: &[u8],
        subfile: bool,
        out: &mut String,
        macros: &mut tex_syntax::Macros,
    ) -> Result<()> {
        self.remaining = self
            .remaining
            .checked_sub(raw.len())
            .context("TeX input expansion exceeds 32 MiB")?;
        let text = std::str::from_utf8(raw)?.trim_start_matches('\u{feff}');
        let clean = tex_syntax::visible(text)?;
        let text = if subfile {
            let start = regex::Regex::new(r"\\begin\s*\{document\}")?
                .find(&clean)
                .context("missing subfile document")?
                .end();
            let end = regex::Regex::new(r"\\end\s*\{document\}")?
                .find(&clean[start..])
                .context("unterminated subfile")?
                .start();
            &clean[start..start + end]
        } else {
            &clean
        };
        let mut children = Vec::new();
        let text = macros.expand(text, &mut |table, link| {
            let style = matches!(link.kind, Kind::Package | Kind::Class);
            if !style && !matches!(link.kind, Kind::Input | Kind::Include | Kind::Subfile) {
                return Ok(());
            }
            for raw_name in &link.names {
                self.count += 1;
                ensure!(
                    self.count <= 4096 && self.stack.len() <= 32,
                    "excessive TeX inputs"
                );
                let literal = raw_name.trim_start_matches("./");
                ensure!(
                    !literal.is_empty()
                        && !literal.contains([
                            '{', '}', '#', '%', '$', '~', '^', '\\', '|', '*', '?', '<', '>', '"',
                            ':'
                        ])
                        && literal
                            .split('/')
                            .all(|part| !part.is_empty() && !part.starts_with('.')),
                    "dynamic or unsafe TeX input"
                );
                let ext = extension(Path::new(literal));
                let suffix = match link.kind {
                    Kind::Package => "sty",
                    Kind::Class => "cls",
                    _ => "tex",
                };
                let name = if ext == suffix
                    || (link.kind == Kind::Input && matches!(ext.as_str(), "ltx" | "bbl" | "tikz"))
                {
                    literal.to_owned()
                } else {
                    format!("{literal}.{suffix}")
                };
                if style && !name.contains('/') && !self.dir.join(&name).try_exists()? {
                    continue;
                }
                let key = name.to_lowercase();
                ensure!(
                    self.stack.insert(key.clone()),
                    "cyclic TeX dependency: {name}"
                );
                let mut data = Vec::new();
                files::open(&self.dir, &name)
                    .with_context(|| format!("missing or unsafe TeX dependency: {name}"))?
                    .take(self.remaining as u64 + 1)
                    .read_to_end(&mut data)?;
                let hash = digest(&data);
                ensure!(
                    self.hashes
                        .insert(name, hash.clone())
                        .is_none_or(|old| old == hash),
                    "TeX dependency changed during audit"
                );
                let mut child = String::new();
                self.append(&data, link.kind == Kind::Subfile, &mut child, table)?;
                self.stack.remove(&key);
                if !style {
                    children.push((link.span.clone(), child));
                }
            }
            Ok(())
        })?;
        let mut start = 0;
        for (span, child) in children {
            out.push_str(&text[start..span.start]);
            out.push_str(&child);
            out.push('\n');
            start = span.end;
        }
        out.push_str(&text[start..]);
        ensure!(out.len() <= MAX, "expanded TeX exceeds 32 MiB");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn journal_counts_selected_prose_and_binds_active_dependencies_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("main.tex");
        let raw=br"\newif\ifarchive\input{options}\begin{document}\ifarchive\input{methods}\else\input{missing} draft text\fi\end{document}";
        std::fs::write(&path, raw).unwrap();
        std::fs::write(dir.path().join("options.tex"), r"\archivetrue").unwrap();
        std::fs::write(
            dir.path().join("methods.tex"),
            r"\ifnum1<2 Verified methods.\else ignored\fi",
        )
        .unwrap();
        let (bytes, manifest) = expand(&path, raw).unwrap();
        let text = std::str::from_utf8(&bytes).unwrap();
        assert_eq!(manifest.len(), 2);
        assert!(text.contains("Verified methods."));
        assert!(!text.contains("ignored") && !text.contains("draft text"));
        std::fs::write(dir.path().join("options.tex"), r"\archivefalse").unwrap();
        assert!(expand(&path, raw).is_err());
    }
    #[test]
    fn journal_resolves_macro_inputs_and_tracks_local_styles() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("manuscript.tex");
        let raw = br"\usepackage{paths}\begin{document}\Chapter{intro}\end{document}";
        std::fs::write(&path, raw).unwrap();
        std::fs::write(
            dir.path().join("paths.sty"),
            r"\newcommand{\Chapter}[1]{\input{#1}}",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("intro.tex"),
            r"\section{Results} Verified child text.",
        )
        .unwrap();
        let (expanded, manifest) = expand(&path, raw).unwrap();
        assert!(
            std::str::from_utf8(&expanded)
                .unwrap()
                .contains("Verified child text.")
        );
        assert_eq!(manifest.len(), 2);
        std::fs::write(
            dir.path().join("paths.sty"),
            r"\newcommand{\Chapter}[1]{\input{../#1}}",
        )
        .unwrap();
        assert!(expand(&path, raw).is_err());
    }
}
