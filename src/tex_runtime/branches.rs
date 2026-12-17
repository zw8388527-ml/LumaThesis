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
    pub(super) bodies: Vec<Range<usize>>,
    implicit: bool,
}

pub(super) fn skip(s: &str, pos: usize) -> usize {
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

// Number of operands before the two braced alternatives. Let the actual
// kernel or package evaluate these, including tests nested in \ifboolexpr.
pub(super) fn arguments(cmd: &str) -> usize {
    match cmd {
        "ifthenelse" | "IfFileExists" | "ifdef" | "ifundef" | "ifdefempty" | "ifdefvoid"
        | "ifdefmacro" | "ifdefparam" | "ifdefprotected" | "ifdefltxprotect" | "ifcsdef"
        | "ifcsundef" | "ifcsempty" | "ifcsvoid" | "ifcsmacro" | "ifcsparam" | "ifcsprotected"
        | "ifcsltxprotect" | "ifblank" | "ifstrempty" | "iftoggle" | "ifbool" | "ifboolexpr"
        | "ifnumodd" | "IfBooleanTF" | "IfNoValueTF" | "IfValueTF" | "IfBlankTF"
        | "IfPackageLoadedTF" | "IfClassLoadedTF" | "@ifundefined" | "@ifpackageloaded"
        | "@ifclassloaded" | "IfInteger" | "IfDecimal" | "IfFormatAtLeastTF" | "IfHookExistsTF"
        | "IfHookEmptyTF" | "ifltxcounter" | "ifdefcounter" | "ifcscounter" | "ifdefdimen"
        | "ifcsdimen" | "ifdeflength" | "ifcslength" => 1,
        "ifdefstring"
        | "ifcsstring"
        | "ifstrequal"
        | "ifdefstrequal"
        | "ifcsequal"
        | "ifdefequal"
        | "ifcsstrequal"
        | "ifinlist"
        | "ifinlistcs"
        | "ifnumequal"
        | "ifnumgreater"
        | "ifnumless"
        | "ifdimequal"
        | "ifdimgreater"
        | "ifdimless"
        | "IfStrEq"
        | "IfEq"
        | "IfSubStr"
        | "IfBeginWith"
        | "IfEndWith"
        | "IfPackageLoadedWithOptionsTF"
        | "IfClassLoadedWithOptionsTF"
        | "IfPackageAtLeastTF"
        | "IfClassAtLeastTF"
        | "@ifpackagewith"
        | "@ifclasswith"
        | "@ifpackagelater"
        | "@ifclasslater" => 2,
        "ifnumcomp" | "ifdimcomp" => 3,
        _ => 0,
    }
}

// etoolbox can take a command token directly (e.g. \ifdefmacro\foo).
// Do not mistake a predicate operand for an invocation of that command.
pub(super) fn controls(cmd: &str) -> usize {
    match cmd {
        "ifdefequal" | "ifdefstrequal" => 2,
        "ifdef" | "ifundef" | "ifdefempty" | "ifdefvoid" | "ifdefmacro" | "ifdefparam"
        | "ifdefprotected" | "ifdefltxprotect" | "ifdefstring" | "ifdefcounter" | "ifdefdimen"
        | "ifdeflength" => 1,
        _ => 0,
    }
}

pub(super) fn control_arg(s: &str, pos: &mut usize) -> Result<()> {
    *pos = skip(s, *pos);
    if s[*pos..].starts_with('{') {
        group(s, pos)?;
    } else {
        ensure!(
            s[*pos..].starts_with('\\'),
            "expected a runtime control operand"
        );
        *pos = token(s, *pos)?;
    }
    Ok(())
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
    // A count/dimen register obtained through \value{...} ends at
    // the closing brace. Unlike literal digits, it does not scan for a
    // trailing optional space. That space can be visible in horizontal mode.
    if matches!(cmd, "ifodd" | "ifcase" | "ifnum" | "ifdim")
        && s[start..pos].ends_with('}')
        && s[start..pos]
            .rsplit_once("\\value")
            .is_some_and(|(_, n)| !n.contains('\\'))
    {
        return Ok(pos);
    }
    Ok(skip(s, pos))
}

pub(super) fn group(s: &str, pos: &mut usize) -> Result<Range<usize>> {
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
    max_depth: usize,
}

impl Parser<'_> {
    // Plain TeX's \loop ends with an open test followed by \repeat.
    // Do not try to predict assignments, page numbers, or the trip count.
    fn plain_loop(&mut self, start: usize, at: usize, limit: usize, depth: usize) -> Result<usize> {
        let body_start = skip(self.s, at);
        let mut last = None;
        let mut level = 0;
        for t in COMMAND.captures_iter(&self.s[body_start..limit]) {
            let span = t.get(0).unwrap();
            let off = body_start + span.start();
            let after = body_start + span.end();
            match &t[1] {
                "loop" => level += 1,
                "repeat" if level == 0 => {
                    let after = skip(self.s, after).min(limit);
                    let (body_end, cmd, pos) =
                        last.context("missing final test before \\repeat")?;
                    let end = predicate(cmd, self.s, pos)?;
                    ensure!(
                        end <= off && matches!(self.s[end..off].trim(), "" | "\\relax"),
                        "unsupported final test before \\repeat"
                    );
                    let id = self.nodes.len();
                    ensure!(id < 2048, "too many runtime conditions");
                    self.nodes.push(Test {
                        id,
                        file: self.name.into(),
                        command: "loop".into(),
                        span: start..after,
                        bodies: std::iter::once(body_start..body_end).collect(),
                        implicit: false,
                    });
                    let (_, _, stop) = self.sequence(body_start, body_end, depth + 1)?;
                    ensure!(stop.is_empty(), "unbalanced loop body");
                    return Ok(after);
                }
                "repeat" => level -= 1,
                cmd if level == 0
                    && (matches!(
                        cmd,
                        "ifnum" | "ifdim" | "ifodd" | "ifdefined" | "ifx" | "iftrue" | "iffalse"
                    ) || self.flags.contains(cmd)) =>
                {
                    last = Some((off, t.get(1).unwrap().as_str(), after));
                }
                _ => (),
            }
        }
        bail!("missing \\repeat in {}", self.name)
    }

    // Consume one sequence up to a primitive delimiter at this nesting level.
    fn sequence(
        &mut self,
        mut pos: usize,
        limit: usize,
        depth: usize,
    ) -> Result<(usize, usize, String)> {
        ensure!(
            depth <= self.max_depth,
            "runtime conditions nested too deeply"
        );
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
            if cmd == "loop" {
                pos = self.plain_loop(t.start(), pos, limit, depth)?;
                continue;
            }
            ensure!(cmd != "repeat", "unexpected runtime loop delimiter");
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
            let groups = arguments(cmd);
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
                for _ in 0..controls(cmd) {
                    control_arg(self.s, &mut pos)?;
                }
                for _ in controls(cmd)..groups {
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
    collect_limited(name, s, flags, nodes, 48)
}

pub(super) fn collect_limited(
    name: &str,
    s: &str,
    flags: &BTreeSet<String>,
    nodes: &mut Vec<Test>,
    max_depth: usize,
) -> Result<()> {
    let (_, _, end) = Parser {
        max_depth,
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
        if n.command == "loop" {
            for (i, p) in [n.bodies[0].start, n.span.end].into_iter().enumerate() {
                inserts.push((p, format!("\\message{{^^J{tag}:{}:{i}^^J}}", n.id)));
            }
            continue;
        }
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

pub(super) type Choices = BTreeMap<usize, Vec<usize>>;

pub(super) fn choices(log: &str, tag: &str, nodes: &[Test]) -> Result<Choices> {
    let mut found = Choices::new();
    let mut loops = BTreeMap::<usize, usize>::new();
    let prefix = format!("{tag}:");
    for (event, line) in log
        .lines()
        .filter_map(|line| line.trim().strip_prefix(&prefix))
        .enumerate()
    {
        ensure!(event < 65536, "excessive runtime events");
        let (n, choice) = line.split_once(':').context("invalid runtime trace")?;
        let n: usize = n.parse()?;
        let choice: usize = choice.parse()?;
        let node = nodes.get(n).context("invalid runtime index")?;
        if node.command == "loop" {
            if choice == 0 {
                let count = loops.entry(n).or_default();
                *count += 1;
                ensure!(*count <= 4096, "loop exceeds 4096 iterations");
            } else {
                ensure!(choice == 1, "invalid loop record");
                found
                    .entry(n)
                    .or_default()
                    .push(loops.remove(&n).context("missing loop start")?);
            }
        } else {
            ensure!(choice < node.bodies.len(), "invalid choice index");
            found.entry(n).or_default().push(choice);
        }
    }
    ensure!(loops.is_empty(), "incomplete runtime loop trace");
    Ok(found)
}

struct Replay<'a> {
    src: &'a str,
    choices: &'a Choices,
    used: BTreeMap<usize, usize>,
    out: String,
}

impl Replay<'_> {
    fn append(&mut self, span: Range<usize>) -> Result<()> {
        ensure!(
            self.out.len() + span.len() <= 8 << 20,
            "frozen source exceeds 8 MiB"
        );
        // Removing an intervening conditional must not turn, for example,
        // \par\iftrue Text\fi into the unrelated control word \parText.
        let text = &self.src[span];
        if text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '@') {
            let mut suffix = self.out.bytes().rev().take(257).peekable();
            let mut letters = 0;
            while suffix
                .next_if(|c| c.is_ascii_alphabetic() || *c == b'@')
                .is_some()
            {
                letters += 1;
            }
            if letters > 0 && suffix.next() == Some(b'\\') {
                self.out.push(' ');
            }
        }
        self.out.push_str(text);
        Ok(())
    }

    fn render(&mut self, span: Range<usize>, mut nodes: &[Test], in_loop: bool) -> Result<()> {
        let mut pos = span.start;
        while let Some((n, rest)) = nodes.split_first() {
            ensure!(
                n.span.start >= pos && n.span.end <= span.end,
                "invalid nested runtime range"
            );
            self.append(pos..n.span.start)?;
            let seen = self.used.entry(n.id).or_default();
            let sequence = self.choices.get(&n.id).with_context(|| {
                format!("runtime condition {} in {} did not execute", n.id, n.file)
            })?;
            let v = *sequence.get(*seen).context("incomplete runtime sequence")?;
            *seen += 1;
            if !in_loop && sequence.len() > 1 {
                ensure!(
                    sequence.iter().all(|&x| x == v),
                    "different branches require distinct macro calls or an explicit loop"
                );
                *seen = sequence.len();
            }
            let is_loop = n.command == "loop";
            let body = &n.bodies[if is_loop { 0 } else { v }];
            if !is_loop
                && self.src[body.clone()].starts_with(char::is_whitespace)
                && self.out.ends_with(char::is_whitespace)
            {
                self.out.push_str("{}");
            }
            let left = rest.partition_point(|child| child.span.start < body.start);
            let right = rest.partition_point(|child| child.span.start < body.end);
            for _ in 0..if is_loop { v } else { 1 } {
                self.render(body.clone(), &rest[left..right], in_loop || is_loop)?;
            }
            pos = n.span.end;
            nodes = &rest[rest.partition_point(|child| child.span.start < pos)..];
        }
        self.append(pos..span.end)
    }
}

pub(super) fn freeze(src: &str, nodes: &[Test], choices: &Choices) -> Result<String> {
    let mut replay = Replay {
        src,
        choices,
        used: BTreeMap::new(),
        out: String::new(),
    };
    replay.render(0..src.len(), nodes, false)?;
    for n in nodes {
        ensure!(
            choices.get(&n.id).map(Vec::len) == replay.used.get(&n.id).copied(),
            "inconsistent nested condition trace for {} in {}",
            n.id,
            n.file
        );
    }
    Ok(replay.out)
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
        assert_eq!(selected[&1], [1, 1]);
        assert_eq!(freeze(src, &nodes, &selected)?, "even.");
        assert!(freeze(src, &nodes, &choices("tag:0:0\ntag:0:1", "tag", &nodes)?).is_err());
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
