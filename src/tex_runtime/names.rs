//! Resolve an explicitly declared, project-local subset of TeX control names.
//! This is not a general expander. In particular, a name expression cannot
//! invoke an arbitrary control sequence and a call cannot target an unknown
//! name. Tectonic still builds the unmodified manuscript as the PDF oracle.
use crate::tex_syntax;
use anyhow::{Context, Result, ensure};
use regex::Regex;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

static COMMAND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\([A-Za-z@]+|.)").unwrap());
static DECLARATION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\\(?:[gx]?def|edef|(?:newcommand|renewcommand)\*?)\s*(?:\{\s*\\([A-Za-z]+)\s*\}|\\([A-Za-z]+))").unwrap()
});
static INDIRECT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^\\expandafter\s*\\([gx]?def|edef|newcommand|renewcommand|ifx|ifdefined)\s*(\\expandafter\s*\{\s*)?\\csname\b",
    )
    .unwrap()
});
static LITERAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*(?:\[0\]\s*)?\{([A-Za-z0-9]{1,96})\}").unwrap());
static SELECTOR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:#1|\[1\])\s*\{(\\csname\s*([A-Za-z0-9#\\ \t]{1,256}?)\\endcsname)\}")
        .unwrap()
});
static ARG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*\{([A-Za-z0-9]{1,96})\}").unwrap());
const ALIAS: &str = "QtGeneratedName";

#[derive(Default)]
struct Table {
    // A nonliteral definition may be a target, never part of a name.
    definitions: BTreeMap<String, Option<String>>,
    selectors: BTreeMap<String, String>,
    seen: BTreeSet<String>,
}

fn permitted(name: &str) -> Result<()> {
    ensure!(
        !name.starts_with("if")
            && !name.starts_with("If")
            && !matches!(
                name,
                "unless"
                    | "else"
                    | "or"
                    | "fi"
                    | "relax"
                    | "expandafter"
                    | "noexpand"
                    | "let"
                    | "futurelet"
                    | "newif"
                    | "def"
                    | "edef"
                    | "gdef"
                    | "xdef"
                    | "newcommand"
                    | "renewcommand"
                    | "providecommand"
                    | "global"
                    | "begin"
                    | "end"
                    | "begingroup"
                    | "endgroup"
                    | "endcsname"
                    | "number"
                    | "the"
                    | "string"
                    | "primitive"
            ),
        "reserved generated TeX control name: {name}"
    );
    // Reuse both the document I/O deny list and the stricter runtime gate.
    // A bare file command also fails here, since it has no literal path.
    ensure!(
        tex_syntax::runtime_inputs(&format!("\\{name}"))?.is_empty(),
        "generated file operations are unsupported"
    );
    Ok(())
}

// Only literal ASCII constituents and previously declared strings can enter
// a name. Never recursively evaluate the body of a control or a selector.
impl Table {
    fn name(&self, expr: &str, argument: Option<&str>) -> Result<String> {
        ensure!(expr.len() <= 1024, "oversized TeX name expression");
        let mut name = String::new();
        let mut rest = expr.trim_start();
        while !rest.is_empty() {
            if let Some(s) = rest.strip_prefix("#1") {
                // Substitute tokens, not text. In e.g. \prefix#1, #1 must
                // never become part of the control word \prefix.
                name.push_str(argument.context("TeX name parameter outside a selector")?);
                rest = s;
            } else if let Some(s) = rest.strip_prefix('\\') {
                let end = s
                    .find(|ch: char| !ch.is_ascii_alphabetic())
                    .unwrap_or(s.len());
                let part = self
                    .definitions
                    .get(&s[..end])
                    .and_then(Option::as_deref)
                    .context("expected a previously defined literal TeX name component")?;
                name.push_str(part);
                rest = s[end..].trim_start();
            } else {
                let end = rest
                    .find(|ch: char| !ch.is_ascii_alphanumeric())
                    .unwrap_or(rest.len());
                ensure!(end > 0, "unsupported character in generated TeX name");
                name.push_str(&rest[..end]);
                rest = &rest[end..];
            }
            ensure!(name.len() <= 96, "oversized generated TeX name");
        }
        ensure!(
            name.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                && !name.starts_with(ALIAS),
            "invalid or reserved generated TeX name"
        );
        Ok(name)
    }

    fn spelling(&self, name: &str, check: bool) -> Result<String> {
        if !check {
            ensure!(
                self.definitions.contains_key(name) && !self.selectors.contains_key(name),
                "generated TeX control has no preceding local declaration: {name}"
            );
            permitted(name)?;
        }
        if name.bytes().all(|c| c.is_ascii_alphabetic()) {
            return Ok(name.into());
        }
        // Control words cannot contain digits. Encode the entire name with
        // two letters per byte, reserving this prefix throughout the file.
        let mut encoded = String::from(ALIAS);
        for byte in name.bytes() {
            encoded.push((b'A' + byte / 16) as char);
            encoded.push((b'A' + byte % 16) as char);
        }
        Ok(encoded)
    }
}

pub(super) fn project(main: &str, sources: &mut BTreeMap<String, String>) -> Result<Vec<String>> {
    if !sources.values().any(|s| s.contains("\\csname")) {
        return Ok(Vec::new());
    }
    let mut table = Table::default();
    let mut changed = BTreeSet::new();
    let reached = super::ordered::transform(main, sources, |file, src| {
        let out = part(src, &mut table)?;
        if out != src {
            changed.insert(file.to_owned());
        }
        Ok(out)
    })?;
    for (file, src) in sources.iter_mut() {
        if !reached.contains(file) {
            let local = normalize(src)?;
            if local != *src {
                changed.insert(file.to_owned());
            }
            *src = local;
        }
    }
    Ok(changed.into_iter().collect())
}

fn normalize(src: &str) -> Result<String> {
    if !src.contains("\\csname") {
        return Ok(src.to_owned());
    }
    part(src, &mut Table::default())
}

fn part(src: &str, table: &mut Table) -> Result<String> {
    let clean = tex_syntax::visible(src)?;
    ensure!(!clean.contains(ALIAS), "reserved generated control prefix");
    tex_syntax::runtime_inputs(&clean.replace("\\csname", "\\QtName"))?;
    let mut output = String::new();
    let mut copied = 0;
    let mut skip = 0;
    let mut level = 0i32;
    let mut conditional = 0usize;
    let mut last = 0;
    for cap in COMMAND.captures_iter(&clean) {
        let t = cap.get(0).unwrap();
        let start = t.start();
        if start < skip {
            continue;
        }
        for b in clean[last..start].bytes() {
            match b {
                b'{' => level += 1,
                b'}' => level -= 1,
                _ => (),
            }
        }
        last = t.end();
        let cmd = cap.get(1).unwrap().as_str();
        let rest = &clean[t.end()..];
        let end;
        let replacement;
        table.seen.insert(cmd.to_owned());
        ensure!(
            table.definitions.len() < 4096 && table.seen.len() <= 65_536,
            "too many TeX controls"
        );
        if let Some(def) = DECLARATION.captures(&clean[start..]) {
            let name = def.get(1).or_else(|| def.get(2)).unwrap().as_str();
            let p = start + def.get(0).unwrap().end();
            let tail = &clean[p..];
            ensure!(
                !table.selectors.contains_key(name),
                "redefined TeX selector"
            );
            if level == 0 && conditional == 0 {
                let literal = LITERAL
                    .captures(tail)
                    .and_then(|c| c.get(1))
                    .map(|m| m.as_str().to_owned());
                table
                    .definitions
                    .entry(name.to_owned())
                    .and_modify(|s| *s = None)
                    .or_insert(literal);
            } else {
                table.definitions.remove(name);
            }
            skip = p;
            let Some(selector) = SELECTOR.captures(tail) else {
                continue;
            };
            let pattern = selector.get(2).unwrap().as_str();
            ensure!(
                level == 0
                    && conditional == 0
                    && pattern.contains("#1")
                    && !table.seen.contains(name),
                "unsupported TeX name selector"
            );
            permitted(name)?;
            table.selectors.insert(name.to_owned(), pattern.to_owned());
            // Keep a definition for existence tests. Every use must be a
            // direct call with a literal argument, which we specialize below.
            end = p + selector.get(0).unwrap().end();
            replacement = format!("{}}}", &src[start..p + selector.get(1).unwrap().start()]);
        } else if let Some(pattern) = table.selectors.get(cmd) {
            let arg = ARG
                .captures(rest)
                .context("expected a literal braced TeX name selector")?;
            end = t.end() + arg.get(0).unwrap().end();
            let name = table.name(pattern, Some(&arg[1]))?;
            let suffix = match src.as_bytes().get(end) {
                Some(c) if c.is_ascii_alphabetic() => " ",
                Some(c)
                    if c.is_ascii_whitespace()
                        && !src[end..].trim_start().starts_with(['{', '[']) =>
                {
                    "{}"
                }
                _ => "",
            };
            replacement = format!("\\{}{suffix}", table.spelling(&name, false)?);
        } else {
            let indirect = (cmd == "expandafter")
                .then(|| INDIRECT.captures(&clean[start..]))
                .flatten();
            let (prefix, from, declare, braced) = if let Some(c) = indirect {
                let op = &c[1];
                let braced = c.get(2).is_some();
                ensure!(
                    !braced || matches!(op, "newcommand" | "renewcommand"),
                    "unexpected braced generated TeX declaration"
                );
                if op.starts_with("if") {
                    conditional += 1;
                }
                (
                    format!("\\{op}"),
                    start + c.get(0).unwrap().end(),
                    !op.starts_with("if"),
                    braced,
                )
            } else if matches!(cmd, "csname" | "ifcsname") {
                if cmd == "ifcsname" {
                    conditional += 1;
                }
                (String::new(), t.end(), false, false)
            } else {
                match cmd {
                    "begingroup" | "bgroup" => level += 1,
                    "endgroup" | "egroup" => level -= 1,
                    "if" | "ifx" | "ifcat" | "ifnum" | "ifdim" | "ifodd" | "ifcase"
                    | "ifdefined" | "iftrue" | "iffalse" | "ifvmode" | "ifhmode" | "ifmmode"
                    | "ifinner" | "ifvoid" | "ifhbox" | "ifvbox" => conditional += 1,
                    "fi" => conditional = conditional.saturating_sub(1),
                    "endcsname" | "let" | "futurelet" | "chardef" | "mathchardef" => anyhow::bail!(
                        "unsupported assignment or delimiter with generated names: \\{cmd}"
                    ),
                    _ => (),
                }
                continue;
            };
            let tail = &clean[from..];
            let n = tail.find("\\endcsname").context("missing \\endcsname")?;
            let stop = from + n + "\\endcsname".len();
            ensure!(
                !clean
                    .as_bytes()
                    .get(stop)
                    .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'@'),
                "invalid \\endcsname token"
            );
            end = if braced {
                let suffix = clean[stop..]
                    .trim_start()
                    .strip_prefix('}')
                    .context("unclosed generated TeX declaration")?;
                clean.len() - suffix.len()
            } else {
                stop
            };
            let name = table.name(&tail[..n], None)?;
            if declare {
                ensure!(
                    level == 0 && conditional == 0 && !table.selectors.contains_key(name.as_str()),
                    "nested generated TeX declaration or selector redefinition"
                );
                let value = LITERAL
                    .captures(&clean[end..])
                    .and_then(|c| c.get(1))
                    .map(|m| m.as_str().to_owned());
                table
                    .definitions
                    .entry(name.clone())
                    .and_modify(|s| *s = None)
                    .or_insert(value);
            }
            replacement = if cmd == "ifcsname" {
                format!("\\ifcsname {}\\endcsname", table.spelling(&name, true)?)
            } else if braced {
                format!("{prefix}{{\\{}}}", table.spelling(&name, false)?)
            } else {
                format!("{prefix}\\{}", table.spelling(&name, false)?)
            };
        }
        ensure!(
            src[start..end] == clean[start..end],
            "comment or verbatim in generated TeX name"
        );
        output.push_str(&src[copied..start]);
        output.push_str(&replacement);
        ensure!(output.len() <= 8 << 20, "normalized TeX exceeds 8 MiB");
        last = end;
        skip = end;
        copied = end;
    }
    output.push_str(&src[copied..]);
    ensure!(output.len() <= 8 << 20, "normalized TeX exceeds 8 MiB");
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn braced_definition_and_selector_component_boundaries() -> Result<()> {
        let source = r"\def\prefix{leaf}
\expandafter\newcommand\expandafter{\csname leafA\endcsname}[1]{\ifodd#1 Odd\else Even\fi}
\def\pick#1{\csname \prefix#1\endcsname}\pick{A} {2}";
        assert_eq!(
            normalize(source)?,
            r"\def\prefix{leaf}
\newcommand{\leafA}[1]{\ifodd#1 Odd\else Even\fi}
\def\pick#1{}\leafA {2}"
        );
        Ok(())
    }

    #[test]
    fn concatenated_definitions_calls_and_tests() -> Result<()> {
        let source = r"\def\prefix{leaf}\newcommand{\suffix}{Alpha}
\expandafter\def\csname \prefix\suffix\endcsname#1{\ifodd#1 Odd\else Even\fi}
\ifcsname leaf\suffix\endcsname\csname leafAlpha\endcsname{3}\fi
\expandafter\ifx\csname leaf\suffix\endcsname\relax Missing\fi";
        assert_eq!(
            normalize(source)?,
            r"\def\prefix{leaf}\newcommand{\suffix}{Alpha}
\def\leafAlpha#1{\ifodd#1 Odd\else Even\fi}
\ifcsname leafAlpha\endcsname\leafAlpha{3}\fi
\ifx\leafAlpha\relax Missing\fi"
        );
        Ok(())
    }

    #[test]
    fn selectors_and_distinct_numeric_aliases() -> Result<()> {
        let source = r"\expandafter\def\csname row1\endcsname#1{\ifodd#1 Odd\else Even\fi}
\expandafter\gdef\csname row10\endcsname{Ten}
\newcommand{\pick}[1]{\csname row#1\endcsname}
\ifcsname row1\endcsname\pick{1}{3}\else\pick{10}.\fi";
        let text = normalize(source)?;
        let aliases = Regex::new(r"QtGeneratedName[A-P]+")?
            .find_iter(&text)
            .map(|m| m.as_str().to_owned())
            .collect::<Vec<_>>();
        assert_eq!(aliases.len(), 5);
        assert_eq!(aliases[0], aliases[2]);
        assert_eq!(aliases[0], aliases[3]);
        assert_eq!(aliases[1], aliases[4]);
        assert_ne!(aliases[0], aliases[1]);
        assert!(text.contains(r"\newcommand{\pick}[1]{}"));
        tex_syntax::runtime_inputs(&text)?;
        Ok(())
    }

    #[test]
    fn ignore_opaque_source_and_preserve_boundaries() -> Result<()> {
        let source = r"% \csname input\endcsname
\def\leafA{green}\verb|\csname write\endcsname|
\def\pick#1{\csname leaf#1\endcsname}\pick{A}text";
        assert_eq!(
            normalize(source)?,
            r"% \csname input\endcsname
\def\leafA{green}\verb|\csname write\endcsname|
\def\pick#1{}\leafA text"
        );
        assert_eq!(
            normalize(r"\ifcsname \thepage\endcsname")?,
            r"\ifcsname \thepage\endcsname"
        );
        Ok(())
    }

    #[test]
    fn reject_nonlocal_names_generated_operations_and_ambiguous_components() {
        for source in [
            r"\csname input\endcsname{outside}",
            r"\csname undefined\endcsname",
            r"\def\X{put}\expandafter\def\csname in\X\endcsname{Oops}",
            r"\expandafter\def\csname write\endcsname#1{Oops}",
            r"\expandafter\def\csname typeout\endcsname{Oops}",
            r"\expandafter\def\csname newcommand\endcsname{Oops}",
            r"\expandafter\def\csname A\endcsname{\openout}",
            r"\def\selector{a}\def\selector{b}\csname leaf\selector\endcsname",
            r"\def\wrong{\thepage}\csname leaf\wrong\endcsname",
            r"\csname \csname inner\endcsname\endcsname",
            r"\def\pick#1{\csname row#1\endcsname}\pick{\thepage}",
            r"\def\pick#1{\csname row#1\endcsname}\pick{3}",
            r"\def\pick#1{\csname #1\endcsname}\csname pick\endcsname{input}",
            r"\def\outer{\pick{input}}\def\pick#1{\csname #1\endcsname}\outer",
            r"{\def\leaf{hidden}}\csname leaf\endcsname",
            r"\iffalse\def\leaf{hidden}\fi\csname leaf\endcsname",
            r"\def\leaf{ok}\csname leaf\endcsnameoops",
            r"\def\leaf{ok}\csname leaf",
            r"\def\leaf{ok}\csname le% hidden
af\endcsname",
            r"\def\QtGeneratedNameAA{hidden}\csname leaf\endcsname",
        ] {
            assert!(normalize(source).is_err(), "{source}");
        }
    }
}

#[cfg(test)]
mod shared {
    use super::*;
    #[test]
    fn nested_literals_share_names_in_source_order_not_filename_order() -> Result<()> {
        let mut src = BTreeMap::from([
            (
                "main.tex".into(),
                r"\def\prefix{pick}\input{z}\csname pickA\endcsname".into(),
            ),
            ("z.tex".into(), r"\input{parts/a.tex}".into()),
            (
                "parts/a.tex".into(),
                r"\expandafter\def\csname \prefix A\endcsname{Ready}".into(),
            ),
        ]);
        let names = project("main.tex", &mut src)?;
        assert_eq!(names, ["main.tex", "parts/a.tex"]);
        assert_eq!(src["parts/a.tex"], r"\def\pickA{Ready}");
        assert_eq!(src["main.tex"], r"\def\prefix{pick}\input{z}\pickA");
        Ok(())
    }
}
