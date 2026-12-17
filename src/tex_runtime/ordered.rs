//! Follow unconditional, literal inputs in TeX reading order. This visitor
//! sees only the caller's approved in-memory sources. It never opens a file.
use super::*;
use regex::Regex;
use std::sync::LazyLock;

pub(super) static TOKENS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\\([A-Za-z@]+|.)|[{}]").unwrap());

// Do not lend a declaration made in a dormant branch or a local group to
// later name expressions. Only split a file at a complete top-level input.
#[derive(Default)]
pub(super) struct Scope {
    groups: usize,
    branches: usize,
    tested: usize,
}

impl Scope {
    pub fn top(&self) -> bool {
        self.groups == 0 && self.branches == 0 && self.tested == 0
    }

    pub fn visit(&mut self, token: &str, tail: &str) {
        if self.tested > 0 {
            self.tested -= 1;
            return;
        }
        match token {
            "{" | "\\begingroup" | "\\bgroup" => self.groups += 1,
            "}" | "\\endgroup" | "\\egroup" => self.groups = self.groups.saturating_sub(1),
            "\\begin" if !tail.trim_start().starts_with("{document}") => self.groups += 1,
            "\\end" if !tail.trim_start().starts_with("{document}") => {
                self.groups = self.groups.saturating_sub(1)
            }
            "\\newif" => self.tested = 1,
            "\\ifdefined" => {
                self.branches += 1;
                self.tested = 1;
            }
            "\\ifx" => {
                self.branches += 1;
                self.tested = 2;
            }
            "\\fi" => self.branches = self.branches.saturating_sub(1),
            "\\repeat" => self.branches = self.branches.saturating_sub(1),
            "\\ifthenelse" | "\\ifdef" | "\\ifundef" | "\\ifblank" | "\\ifboolexpr"
            | "\\ifstrequal" => (),
            _ if token.starts_with("\\if") => self.branches += 1,
            _ => (),
        }
    }
}

struct Ordered<'a, F> {
    sources: &'a BTreeMap<String, String>,
    output: BTreeMap<String, String>,
    pending: BTreeSet<String>,
    bytes: usize,
    visits: usize,
    map: F,
}
impl<F: FnMut(&str, &str) -> Result<String>> Ordered<'_, F> {
    fn visit(&mut self, name: &str) -> Result<()> {
        let source = &self.sources[name];
        self.bytes += source.len();
        self.visits += 1;
        ensure!(
            self.visits <= 128 && self.bytes <= 128 << 20,
            "too many ordered TeX inputs"
        );
        ensure!(
            self.pending.len() < 32 && self.pending.insert(name.to_owned()),
            "cyclic or deeply nested ordered TeX input"
        );
        let clean = tex_syntax::visible(source)?;
        let links: BTreeMap<_, _> =
            tex_syntax::runtime_inputs(&clean.replace("\\csname", "\\QtName"))?
                .into_iter()
                .filter(|r| matches!(r.kind, tex_syntax::Kind::Input | tex_syntax::Kind::Include))
                .map(|r| (r.span.start, r))
                .collect();
        let mut out = String::new();
        let mut scope = Scope::default();
        let mut at = 0;
        if !links.is_empty() {
            for t in TOKENS.find_iter(&clean) {
                if scope.top()
                    && let Some(link) = links.get(&t.start())
                {
                    let path = link.names[0].strip_prefix("./").unwrap_or(&link.names[0]);
                    let file = if path.ends_with(".tex") {
                        path.to_owned()
                    } else {
                        format!("{path}.tex")
                    };
                    if self.sources.contains_key(&file) {
                        ensure!(at <= t.start(), "overlapping TeX inputs");
                        out.push_str(&(self.map)(name, &source[at..link.span.end])?);
                        ensure!(out.len() <= 8 << 20, "ordered TeX source too large");
                        at = link.span.end;
                        self.visit(&file)?;
                    }
                }
                scope.visit(t.as_str(), &clean[t.end()..]);
            }
        }
        out.push_str(&(self.map)(name, &source[at..])?);
        ensure!(out.len() <= 8 << 20, "ordered TeX source too large");
        if let Some(prior) = self.output.insert(name.into(), out) {
            ensure!(
                prior == self.output[name],
                "a repeated TeX input needs different name bindings: {name}"
            );
        }
        self.pending.remove(name);
        Ok(())
    }
}

pub(super) fn transform(
    main: &str,
    sources: &mut BTreeMap<String, String>,
    map: impl FnMut(&str, &str) -> Result<String>,
) -> Result<BTreeSet<String>> {
    let mut tree = Ordered {
        sources,
        output: BTreeMap::new(),
        pending: BTreeSet::new(),
        bytes: 0,
        visits: 0,
        map,
    };
    tree.visit(main)?;
    let output = tree.output;
    let seen = output.keys().cloned().collect();
    sources.extend(output);
    Ok(seen)
}
