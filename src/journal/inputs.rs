//! Expand literal child documents for counting, with the same lexer as the editor.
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
    project.append(raw, false, &mut out)?;
    let manifest = project
        .hashes
        .into_iter()
        .map(|(path, sha)| json!({"path":path,"sha256":sha}))
        .collect();
    Ok((Cow::Owned(out.into_bytes()), manifest))
}

impl Inputs {
    fn append(&mut self, raw: &[u8], subfile: bool, out: &mut String) -> Result<()> {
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
        let mut start = 0;
        for link in tex_syntax::references(text)? {
            if !matches!(link.kind, Kind::Input | Kind::Include | Kind::Subfile) {
                continue;
            }
            self.count += 1;
            ensure!(
                self.count <= 4096 && self.stack.len() <= 32,
                "excessive TeX inputs"
            );
            out.push_str(&text[start..link.span.start]);
            start = link.span.end;
            let literal = link
                .names
                .first()
                .context("invalid TeX input")?
                .trim_start_matches("./");
            ensure!(
                !literal.is_empty()
                    && !literal.contains([
                        '{', '}', '#', '%', '$', '~', '^', '\\', '|', '*', '?', '<', '>', '"'
                    ]),
                "dynamic or unsafe TeX input"
            );
            let ext = extension(Path::new(literal));
            let name = if ext == "tex"
                || (link.kind == Kind::Input && matches!(ext.as_str(), "ltx" | "bbl" | "tikz"))
            {
                literal.to_owned()
            } else {
                format!("{literal}.tex")
            };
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
            self.append(&data, link.kind == Kind::Subfile, out)?;
            self.stack.remove(&key);
            out.push('\n');
        }
        out.push_str(&text[start..]);
        Ok(())
    }
}
