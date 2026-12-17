//! Locate conditional bodies. The engine, not a Rust approximation of page
//! layout or macro meaning, chooses the active body in each run.
use super::*;
use regex::Regex;
use std::{ops::Range, sync::LazyLock};

static COMMAND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\([A-Za-z@]+|.)").unwrap());
static OPERAND: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?x)^\s*[+-]?\s*(?:\\(?:numexpr|dimexpr)\b[^<>=]{1,512}?\\relax\b|\\(?:value|arabic)\s*\{[A-Za-z@]+\}|(?:\d+(?:[.,]\d*)?|[.,]\d+)\s*\\(?:linewidth|textwidth|columnwidth|paperwidth|paperheight|baselineskip|textheight|hsize|vsize)\b|\\[A-Za-z@]+|(?:\d+(?:[.,]\d*)?|[.,]\d+)(?:\s*(?:pt|cm|mm|bp|sp|pc|in|em|ex|cc|dd))?)"
).unwrap()
});

#[derive(Debug)]
pub(super) struct Test {
    pub id: usize,
    pub file: String,
    pub command: String,
    pub span: Range<usize>,
    bodies: Vec<Range<usize>>,
    implicit: bool,
}

fn skip(s: &str, pos: usize) -> usize {
    // A control word consumes trailing blanks and its first end-of-line.
    // A blank paragraph remains significant.
    let rest = s[pos..].trim_start_matches([' ', '\t']);
    let rest = rest
        .strip_prefix("\r\n")
        .or_else(|| rest.strip_prefix('\n'))
        .unwrap_or(rest);
    s.len() - rest.trim_start_matches([' ', '\t']).len()
}
fn operand(s: &str, pos: usize) -> Result<usize> {
    Ok(pos
        + OPERAND
            .find(&s[pos..])
            .context(
                "unsupported runtime operand; use a register or an expression ending in \\relax",
            )?
            .end())
}

fn token(s: &str, pos: usize) -> Result<usize> {
    let pos = skip(s, pos);
    let m = COMMAND.find_at(s, pos).filter(|m| m.start() == pos);
    match m {
        Some(t) => Ok(t.end()),
        None => Ok(pos
            + s[pos..]
                .chars()
                .next()
                .context("missing comparison token")?
                .len_utf8()),
    }
}

fn predicate(cmd: &str, s: &str, start: usize) -> Result<usize> {
    let pos = match cmd {
        "ifnum" | "ifdim" => {
            let rel = skip(s, operand(s, start)?);
            ensure!(
                matches!(s.as_bytes().get(rel), Some(b'<' | b'=' | b'>')),
                "expected a comparison for \\{cmd}"
            );
            operand(s, rel + 1)?
        }
        "ifcase" | "ifodd" => operand(s, start)?,
        "ifdefined" => token(s, start)?,
        "ifx" | "if" | "ifcat" => token(s, token(s, start)?)?,
        "ifcsname" => {
            start
                + s[start..]
                    .find("\\endcsname")
                    .context("missing \\endcsname")?
                + 10
        }
        "ifvoid" | "ifhbox" | "ifvbox" => operand(s, start)?,
        _ => start,
    };
    Ok(skip(s, pos))
}

fn group(s: &str, pos: &mut usize) -> Result<Range<usize>> {
    *pos = skip(s, *pos);
    ensure!(
        s.as_bytes().get(*pos) == Some(&b'{'),
        "expected a braced runtime argument"
    );
    let start = *pos + 1;
    let mut depth = 1;
    let mut escaped = false;
    for (i, &ch) in s.as_bytes()[start..].iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            b'\\' => escaped = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    *pos = start + i + 1;
                    return Ok(start..start + i);
                }
            }
            _ => (),
        }
    }
    bail!("unclosed runtime argument")
}

struct Parser<'a> {
    s: &'a str,
    name: &'a str,
    nodes: &'a mut Vec<Test>,
    flags: &'a BTreeSet<String>,
}

impl Parser<'_> {
    // Consume one sequence up to a primitive delimiter at this nesting level.
    fn sequence(
        &mut self,
        mut pos: usize,
        limit: usize,
        depth: usize,
    ) -> Result<(usize, usize, String)> {
        ensure!(depth <= 48, "runtime conditions nested too deeply");
        while let Some(cap) = COMMAND.captures_at(self.s, pos) {
            let t = cap.get(0).unwrap();
            if t.start() >= limit {
                break;
            }
            let mut cmd = &cap[1];
            pos = t.end();
            if matches!(cmd, "else" | "or" | "fi") {
                return Ok((t.start(), skip(self.s, pos).min(limit), cmd.into()));
            }
            if cmd == "newif" {
                pos = token(self.s, pos)?;
                continue;
            }
            let invert = cmd == "unless";
            if invert {
                let p = skip(self.s, pos);
                pos = token(self.s, p)?;
                cmd = self.s[p..pos]
                    .strip_prefix('\\')
                    .context("expected predicate after \\unless")?;
            }
            let groups = match cmd {
                "ifthenelse" | "IfFileExists" | "ifdef" | "ifundef" | "ifdefempty"
                | "ifdefvoid" | "ifcsdef" | "ifcsundef" | "@ifundefined" | "ifblank"
                | "ifstrempty" | "iftoggle" => 1,
                "ifdefstring" | "ifstrequal" | "ifdefstrequal" | "ifcsequal" => 2,
                "ifboolexpr" => 1,
                _ => 0,
            };
            let primitive = matches!(
                cmd,
                "if" | "ifcat"
                    | "ifx"
                    | "ifnum"
                    | "ifdim"
                    | "ifodd"
                    | "ifcase"
                    | "ifdefined"
                    | "ifcsname"
                    | "iftrue"
                    | "iffalse"
                    | "ifvmode"
                    | "ifhmode"
                    | "ifmmode"
                    | "ifinner"
                    | "ifvoid"
                    | "ifhbox"
                    | "ifvbox"
                    | "if@twocolumn"
                    | "if@twoside"
                    | "if@firstcolumn"
                    | "ifXeTeX"
                    | "ifLuaTeX"
                    | "ifPDFTeX"
            ) || self.flags.contains(cmd);
            ensure!(
                !invert || primitive && cmd != "ifcase",
                "unsupported \\unless condition"
            );
            if groups == 0 && !primitive {
                ensure!(
                    !(cmd.starts_with("if") || cmd.starts_with("If") || cmd.starts_with("@if")),
                    "unsupported runtime predicate \\{cmd}"
                );
                continue;
            }
            let id = self.nodes.len();
            ensure!(id < 2048, "too many runtime conditions");
            self.nodes.push(Test {
                id,
                file: self.name.into(),
                command: cmd.into(),
                span: t.start()..0,
                bodies: vec![],
                implicit: false,
            });
            let mut bodies = Vec::new();
            let mut implicit = false;
            if groups > 0 {
                for _ in 0..groups {
                    let arg = group(self.s, &mut pos)?;
                    if cmd == "IfFileExists" {
                        safe_name(self.s[arg].trim())?;
                    }
                }
                for _ in 0..2 {
                    let part = group(self.s, &mut pos)?;
                    let (_, _, end) = self.sequence(part.start, part.end, depth + 1)?;
                    ensure!(end.is_empty(), "unmatched delimiter in \\{cmd}");
                    bodies.push(part);
                }
            } else {
                pos = predicate(cmd, self.s, pos)?;
                let mut had_else = false;
                loop {
                    ensure!(
                        bodies.len() < 128 && pos <= limit,
                        "invalid or excessive runtime alternatives"
                    );
                    let (end, next, delimiter) = self.sequence(pos, limit, depth + 1)?;
                    bodies.push(pos..end);
                    pos = next;
                    match delimiter.as_str() {
                        "else" if !had_else => had_else = true,
                        "or" if cmd == "ifcase" && !had_else => (),
                        "fi" => {
                            implicit = !had_else;
                            if implicit {
                                bodies.push(end..end);
                            }
                            break;
                        }
                        _ => bail!("unbalanced runtime condition \\{cmd} in {}", self.name),
                    }
                }
            }
            ensure!(pos <= limit, "conditional out of bounds");
            let node = &mut self.nodes[id];
            node.span.end = pos;
            node.bodies = bodies;
            node.implicit = implicit;
        }
        Ok((limit, limit, String::new()))
    }
}

pub(super) fn collect(
    name: &str,
    s: &str,
    flags: &BTreeSet<String>,
    nodes: &mut Vec<Test>,
) -> Result<()> {
    let (_, _, end) = Parser {
        s,
        name,
        nodes,
        flags,
    }
    .sequence(0, s.len(), 0)?;
    ensure!(end.is_empty(), "unexpected \\{end} in {name}");
    Ok(())
}

pub(super) fn trace(src: &str, nodes: &[Test], tag: &str) -> String {
    let mut inserts = Vec::new();
    for n in nodes {
        for (i, body) in n.bodies.iter().enumerate() {
            let start = if n.implicit && i + 1 == n.bodies.len() {
                "\\else"
            } else {
                ""
            };
            inserts.push((
                body.end,
                format!("{start}\\message{{^^J{tag}:{}:{i}^^J}}", n.id),
            ));
        }
    }
    inserts.sort_by_key(|(k, _)| *k);
    let mut text = String::new();
    let mut at = 0;
    for (p, v) in inserts {
        text.push_str(&src[at..p]);
        text.push_str(&v);
        at = p;
    }
    text.push_str(&src[at..]);
    text
}

pub(super) type Choices = BTreeMap<usize, (usize, usize)>;

pub(super) fn choices(log: &str, tag: &str, nodes: &[Test]) -> Result<Choices> {
    let mut found = Choices::new();
    let prefix = format!("{tag}:");
    for line in log
        .lines()
        .filter_map(|line| line.trim().strip_prefix(&prefix))
    {
        let (n, choice) = line.split_once(':').context("invalid runtime trace")?;
        let n: usize = n.parse()?;
        let choice: usize = choice.parse()?;
        ensure!(
            nodes.get(n).is_some_and(|t| choice < t.bodies.len()),
            "invalid choice index"
        );
        let entry = found.entry(n).or_insert((choice, 0));
        ensure!(
            entry.0 == choice,
            "condition {} in {} chose different branches on repeated use",
            n,
            nodes[n].file
        );
        entry.1 += 1;
    }
    Ok(found)
}

pub(super) fn freeze(src: &str, nodes: &[Test], choices: &Choices) -> Result<String> {
    let mut out = String::new();
    let mut pos = 0;
    let mut close: Vec<(usize, usize)> = vec![];
    for n in nodes {
        while let Some(&(end, next)) = close.last() {
            if n.span.start < end {
                break;
            }
            close.pop();
            out.push_str(&src[pos..end]);
            pos = next;
        }
        if n.span.start < pos {
            ensure!(
                !choices.contains_key(&n.id),
                "inconsistent nested condition trace"
            );
            continue;
        }
        let (choice, _) = choices
            .get(&n.id)
            .with_context(|| format!("runtime condition {} in {} did not execute", n.id, n.file))?;
        let body = &n.bodies[*choice];
        out.push_str(&src[pos..n.span.start]);
        close.push((body.end, n.span.end));
        pos = body.start;
    }
    for (end, next) in close.into_iter().rev() {
        out.push_str(&src[pos..end]);
        pos = next;
    }
    out.push_str(&src[pos..]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn witnesses_preserve_only_observed_nested_selections() -> Result<()> {
        let src = r"\ifnum\value{page}=2
                    \ifodd\value{page}odd\else even\fi
                  \else\ifdefined\hidden wrong\fi\fi.";
        let mut nodes = vec![];
        collect("a.tex", src, &BTreeSet::new(), &mut nodes)?;
        assert_eq!(nodes.len(), 3);
        let selected = choices("tag:0:0\ntag:1:1\ntag:1:1\n", "tag", &nodes)?;
        assert_eq!(selected[&1], (1, 2));
        assert_eq!(freeze(src, &nodes, &selected)?, "even.");
        assert!(choices("tag:0:0\ntag:0:1", "tag", &nodes).is_err());
        assert!(choices("tag:99:0", "tag", &nodes).is_err());
        assert!(freeze(src, &nodes, &Choices::new()).is_err());
        Ok(())
    }

    #[test]
    fn exact_token_boundaries_for_dynamic_operands() -> Result<()> {
        for (src, choice, expected) in [
            (
                r"\ifdim\dimexpr\linewidth-10pt\relax>0.4\textwidth wide\else narrow\fi",
                0,
                "wide",
            ),
            (r"\ifcsname chapter\endcsname yes\fi", 0, "yes"),
            (r"\unless\ifx\undefined\known yes\else no\fi", 1, "no"),
            (
                r"\ifnum\numexpr\value{page}+1\relax=2 yes\else no\fi",
                0,
                "yes",
            ),
            (r"\iftrue X\fi", 1, ""),
            (r"\ifcase\value{page} Zero\or One\or Two\fi", 2, "Two"),
            (r"\ifthenelse{\isodd{\value{page}}}{Odd}{Even}", 1, "Even"),
            (
                r"\IfFileExists{note.tex}{\input{note}}{absent}",
                0,
                r"\input{note}",
            ),
        ] {
            let mut nodes = vec![];
            collect("a.tex", src, &BTreeSet::new(), &mut nodes)?;
            assert_eq!(nodes.len(), 1);
            let selected = choices(&format!("tag:0:{choice}"), "tag", &nodes)?;
            assert_eq!(freeze(src, &nodes, &selected)?, expected, "{src}");
        }
        Ok(())
    }
}
