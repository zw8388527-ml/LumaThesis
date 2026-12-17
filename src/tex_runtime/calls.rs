//! Give each textual invocation of a conditional macro its own probe sites.
//! Keep the declaration (and its arity) so TeX can still test for its existence.
//! Nothing here decides which alternative is true. Both probe runs must match
//! the original document, including calls in sections that are never reached.
use super::*;
use recursion::Guard;
use regex::Regex;
use std::sync::LazyLock;
use tex_syntax::Definition;

static TOKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\([A-Za-z@]+|.)").unwrap());
pub(super) fn declaration(cmd: &str) -> bool {
    matches!(
        cmd,
        "newcommand"
            | "renewcommand"
            | "providecommand"
            | "DeclareRobustCommand"
            | "def"
            | "gdef"
            | "edef"
            | "xdef"
    )
}

#[derive(Default)]
struct Table {
    defs: BTreeMap<String, Definition>,
    active: BTreeSet<String>,
    candidates: BTreeSet<String>,
    recursive: BTreeSet<String>,
    duplicate: BTreeSet<String>,
    callers: BTreeMap<String, Vec<String>>,
    count: usize,
    bytes: usize,
    calls: BTreeMap<String, usize>,
}

// Test operands naming a command aren't calls to that command.
fn after_test(src: &str, cmd: &str, mut pos: usize) -> usize {
    for _ in 0..branches::controls(cmd) {
        if branches::control_arg(src, &mut pos).is_err() {
            break;
        }
    }
    let n = match cmd {
        "ifdefined" | "newif" => 1,
        "ifx" => 2,
        _ => 0,
    };
    for _ in 0..n {
        pos = src.len() - src[pos..].trim_start().len();
        if let Some(t) = TOKEN.find_at(src, pos).filter(|t| t.start() == pos) {
            pos = t.end();
        } else if let Some(ch) = src[pos..].chars().next() {
            pos += ch.len_utf8();
        }
    }
    pos
}
impl Table {
    fn register(&mut self, src: &str) -> Result<()> {
        let clean = tex_syntax::visible(src)?;
        let mut pos = 0;
        while let Some(t) = TOKEN.captures_at(&clean, pos) {
            let cmd = &t[1];
            pos = after_test(&clean, cmd, t.get(0).unwrap().end());
            if !declaration(cmd) {
                continue;
            }
            let (name, mut def) = Definition::read(&clean, cmd, &mut pos)?;
            self.count += 1;
            ensure!(self.count <= 4096, "too many runtime macro definitions");
            for dep in TOKEN.captures_iter(&def.body) {
                let d = &dep[1];
                if d.starts_with("if")
                    || d.starts_with("If")
                    || d.starts_with("@if")
                    || d == "loop"
                    || matches!(
                        d,
                        "input"
                            | "include"
                            | "subfile"
                            | "graphicspath"
                            | "includegraphics"
                            | "addbibresource"
                            | "bibliography"
                    )
                {
                    self.active.insert(name.clone());
                }
                self.bytes += d.len() + name.len() + 32;
                ensure!(self.bytes <= 16 << 20, "runtime macro dependency limit");
                self.callers
                    .entry(d.to_owned())
                    .or_default()
                    .push(name.clone());
            }
            // Preserve percent-newline joins and all opaque text on substitution.
            def.body = src[pos - 1 - def.body.len()..pos - 1].to_owned();
            if self.defs.insert(name.clone(), def).is_some() {
                self.duplicate.insert(name);
            }
        }
        Ok(())
    }

    fn select(&mut self) -> Result<()> {
        self.candidates = recursion::candidates(&self.defs, &self.callers);
        self.active.extend(self.candidates.iter().cloned());
        let mut todo: Vec<_> = self.active.iter().cloned().collect();
        while let Some(item) = todo.pop() {
            ensure!(
                !self.duplicate.contains(&item),
                "ambiguous repeated definition of conditional macro \\{item}"
            );
            for parent in self.callers.remove(&item).unwrap_or_default() {
                if self.active.insert(parent.clone()) {
                    todo.push(parent);
                }
            }
        }
        self.bytes = 0;
        self.count = 0;
        Ok(())
    }

    fn emit(
        &mut self,
        src: &str,
        stack: &mut Vec<(String, Guard)>,
        out: &mut String,
    ) -> Result<()> {
        let clean = tex_syntax::visible(src)?;
        let mut pos = 0;
        let mut start = 0;
        let mut guards = vec![];
        if stack
            .last()
            .is_some_and(|(name, _)| self.candidates.contains(name))
        {
            branches::collect("recursive macro", &clean, &BTreeSet::new(), &mut guards)?;
        }
        while let Some(t) = TOKEN.captures_at(&clean, pos) {
            let token = t.get(0).unwrap();
            let cmd = &t[1];
            pos = after_test(&clean, cmd, token.end());
            if declaration(cmd) {
                let (name, def) = Definition::read(&clean, cmd, &mut pos)?;
                if self.active.contains(&name) {
                    out.push_str(&src[start..pos - 1 - def.body.len()]);
                    start = pos - 1;
                }
            } else if self.active.contains(cmd) {
                let guard = recursion::guard(&clean, &guards, token.start())?;
                let cycle = stack.iter().rposition(|(s, _)| s == cmd);
                if let Some(i) = cycle {
                    ensure!(
                        guard != Guard::None
                            || stack[i + 1..].iter().any(|(_, g)| *g != Guard::None),
                        "unguarded recursive runtime macro \\{cmd}"
                    );
                    self.recursive
                        .extend(stack[i..].iter().map(|(n, _)| n.clone()));
                }
                let mut body = self.defs[cmd].apply_runtime(src, &mut pos)?;
                let has_argument = pos != token.end();
                if pos == token.end() {
                    pos = super::branches::skip(src, pos);
                }
                if (stack.len() >= recursion::DEPTH || guard == Guard::Boundary)
                    && self.candidates.contains(cmd)
                {
                    out.push_str(&src[start..token.start()]);
                    out.push_str(recursion::TRAP);
                    out.push(' ');
                    start = pos;
                    continue;
                }
                ensure!(
                    stack.len() < recursion::DEPTH,
                    "runtime macro nesting exceeds {}",
                    recursion::DEPTH
                );
                if self.candidates.contains(cmd) {
                    body = recursion::fold(&body, &self.candidates)?;
                }
                // Avoid fusing the last control word of the expansion with
                // letters in the calling source. The inserted space is eaten.
                if body.rsplit_once('\\').is_some_and(|(_, s)| {
                    !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphabetic() || c == b'@')
                }) {
                    let next = &src[pos..];
                    if next.starts_with(|ch: char| ch.is_ascii_alphabetic() || ch == '@') {
                        body.push(' ');
                    } else if next.starts_with(char::is_whitespace) && has_argument {
                        // A real space after a braced argument would disappear
                        // if pasted directly after the last control word.
                        body.push_str("{}");
                    }
                }
                self.bytes += body.len();
                self.count += 1;
                ensure!(
                    self.bytes <= 32 << 20 && self.count <= 16384,
                    "runtime macro expansion limit"
                );
                *self.calls.entry(cmd.into()).or_default() += 1;
                out.push_str(&src[start..token.start()]);
                stack.push((cmd.into(), guard));
                self.emit(&body, stack, out)?;
                stack.pop();
                start = pos;
            }
        }
        out.push_str(&src[start..]);
        ensure!(out.len() <= 8 << 20, "expanded runtime file exceeds 8 MiB");
        Ok(())
    }
}

pub(super) fn expand(
    sources: &mut BTreeMap<String, String>,
) -> Result<(BTreeMap<String, usize>, BTreeSet<String>)> {
    let mut table = Table::default();
    for src in sources.values() {
        table.register(src)?;
    }
    table.select()?;
    if !table.active.is_empty() {
        for src in sources.values_mut() {
            let mut output = String::new();
            table.emit(src, &mut Vec::new(), &mut output)?;
            *src = output;
        }
    }
    Ok((table.calls, table.recursive))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn specialize_transitive_calls_and_skip_comments_and_test_tokens() -> Result<()> {
        let mut sources = BTreeMap::from([
            (
                "main.tex".into(),
                r"\newcommand{\row}[1]{\leaf{#1}}\ifdefined\leaf\row{3}\fi\row{4}% \row{1}".into(),
            ),
            (
                "other.tex".into(),
                r"\def\leaf#1{\ifodd#1 odd\else even\fi}".into(),
            ),
        ]);
        assert_eq!(expand(&mut sources)?.0["leaf"], 2);
        assert_eq!(
            sources["main.tex"],
            r"\newcommand{\row}[1]{}\ifdefined\leaf\ifodd3 odd\else even\fi\fi\ifodd4 odd\else even\fi% \row{1}"
        );
        Ok(())
    }
    #[test]
    fn ambiguous_or_unbounded_substitution_is_rejected() {
        for s in [
            r"\def\R{\iftrue\R\fi}\R",
            r"\def\R{\iftrue A\fi}\def\R{B}\R",
        ] {
            assert!(expand(&mut BTreeMap::from([("test.tex".into(), s.into())])).is_err());
        }
    }
}
