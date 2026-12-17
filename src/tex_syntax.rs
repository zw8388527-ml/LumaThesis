//! Bounded TeX macro expansion shared by manuscript builds and journal audits.
//! Reference offsets index the expanded document. Original files stay untouched.
use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use std::ops::Range;
use std::sync::LazyLock;

mod condition;

static COMMAND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\([A-Za-z@]+|.)").unwrap());
static VERBATIM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\\begin\s*\{(verbatim\*?|Verbatim|lstlisting|minted|comment)\}").unwrap()
});

pub(super) fn visible(source: &str) -> Result<String> {
    let mut text = source.as_bytes().to_vec();
    let mut i = 0;
    while i < text.len() {
        let len = match text[i] {
            b'%' => source[i..].find(['\r', '\n']).unwrap_or(text.len() - i),
            b'\\' => {
                let rest = &source[i..];
                if let Some(m) = VERBATIM.captures(rest) {
                    let end = format!("\\end{{{}}}", &m[1]);
                    rest.find(&end).context("unterminated verbatim block")? + end.len()
                } else if let Some(s) = rest
                    .strip_prefix("\\verb")
                    .map(|t| t.strip_prefix('*').unwrap_or(t))
                    && let Some(delim) = s.chars().next()
                    && !delim.is_alphabetic()
                    && !delim.is_whitespace()
                {
                    let data = &s[delim.len_utf8()..];
                    rest.len() - data.len()
                        + data.find(delim).context("unterminated verb")?
                        + delim.len_utf8()
                } else {
                    // A control symbol such as \% consumes both characters.
                    i += 2;
                    continue;
                }
            }
            _ => {
                i += 1;
                continue;
            }
        };
        for ch in &mut text[i..i + len] {
            if !matches!(*ch, b'\r' | b'\n') {
                *ch = b' ';
            }
        }
        i += len;
    }
    Ok(String::from_utf8(text)?)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Kind {
    Input,
    Include,
    Subfile,
    Package,
    Class,
    Bib,
    BibStyle,
    Graphic,
    GraphicPath,
}

pub(super) struct Reference {
    pub kind: Kind,
    pub span: Range<usize>,
    pub names: Vec<String>,
    pub page: u32,
    pub biber: bool,
}

fn space(bytes: &[u8], pos: &mut usize) {
    while bytes.get(*pos).is_some_and(u8::is_ascii_whitespace) {
        *pos += 1;
    }
}

fn block(bytes: &[u8], pos: &mut usize, open: u8, close: u8) -> Result<Range<usize>> {
    ensure!(
        bytes.get(*pos) == Some(&open),
        "literal braced path required"
    );
    *pos += 1;
    let start = *pos;
    let mut depth = 1;
    while let Some(&c) = bytes.get(*pos) {
        *pos += 1;
        if c == b'\\' {
            *pos += 1;
        } else if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return Ok(start..*pos - 1);
            }
        }
    }
    bail!("unclosed TeX argument")
}

pub(crate) fn kind(command: &str) -> Result<Option<Kind>> {
    use Kind::*;
    let kind = match command {
        "input" => Input,
        "include" => Include,
        "subfile" => Subfile,
        "usepackage" | "RequirePackage" | "RequirePackageWithOptions" => Package,
        "documentclass" | "LoadClass" | "LoadClassWithOptions" => Class,
        "bibliography" | "addbibresource" => Bib,
        "bibliographystyle" => BibStyle,
        "includegraphics" => Graphic,
        "graphicspath" => GraphicPath,
        "openin" | "openout" | "read" | "readline" | "write" | "immediatewrite" | "directlua"
        | "latelua" | "special" | "ShellEscape" | "DelayedShellEscape" | "includesvg"
        | "inputminted" | "lstinputlisting" | "verbatiminput" | "import" | "subimport"
        | "includeonly" | "scantokens" | "catcode" | "csname" | "pdfobj" | "pdfximage"
        | "pdfxform" | "pdfextension" | "XeTeXpicfile" | "XeTeXpdffile" | "addglobalbib"
        | "addsectionbib" => {
            bail!("unsupported I/O or conditional TeX command: \\{command}")
        }
        "logrequest" | "ltxrequest" | "DeclareSourcemap" | "DeclareStyleSourcemap" => {
            bail!("unsupported build or bibliography override")
        }
        _ => return Ok(None),
    };

    Ok(Some(kind))
}
pub(crate) fn arg_range(
    bytes: &[u8],
    command: &str,
    kind: Kind,
    pos: &mut usize,
) -> Result<Range<usize>> {
    use Kind::*;
    let mut pos0 = *pos;
    if bytes.get(pos0) == Some(&b'*') {
        pos0 += 1;
    }
    space(bytes, &mut pos0);
    while bytes.get(pos0) == Some(&b'[') {
        block(bytes, &mut pos0, b'[', b']')?;
        space(bytes, &mut pos0);
    }
    let body = if kind == Input && bytes.get(pos0) != Some(&b'{') {
        let start = pos0;
        while bytes
            .get(pos0)
            .is_some_and(|&c| !c.is_ascii_whitespace() && !matches!(c, b'\\' | b'}' | b'{'))
        {
            pos0 += 1;
        }
        start..pos0
    } else {
        block(bytes, &mut pos0, b'{', b'}')
            .with_context(|| format!("static path required for \\{command}"))?
    };

    *pos = pos0;
    Ok(body)
}
fn reference(
    clean: &str,
    command: &str,
    kind: Kind,
    command_end: usize,
    offset: usize,
) -> Result<Reference> {
    use Kind::*;
    let mut pos = command_end;
    let body = arg_range(clean.as_bytes(), command, kind, &mut pos)?;
    let raw = clean[body.clone()].trim();
    ensure!(
        !raw.is_empty() && raw.len() <= 4096,
        "missing or oversized TeX path"
    );
    let names = match kind {
        GraphicPath => {
            let mut names = Vec::new();
            let mut start = 0;
            while start < raw.len() {
                let range = block(raw.as_bytes(), &mut start, b'{', b'}')?;
                names.push(raw[range].trim().to_owned());
                space(raw.as_bytes(), &mut start);
            }
            names
        }
        Package | Bib => raw.split(',').map(|s| s.trim().to_owned()).collect(),
        _ => vec![raw.to_owned()],
    };
    ensure!(names.len() <= 64, "too many files in one TeX declaration");
    let mut page = 1;
    let span = if kind == Graphic {
        let options = &clean[command_end..body.start - 1];
        for item in options.split([',', '[', ']']) {
            if let Some((key, value)) = item.split_once('=')
                && key.trim() == "page"
            {
                page = value
                    .trim()
                    .parse()
                    .context("numeric graphic page required")?;
                ensure!(page > 0 && page <= 100_000, "invalid PDF page");
            }
        }
        body.clone()
    } else {
        0..pos
    };

    if command == "addbibresource" {
        let opts = clean[..body.start].split_whitespace().collect::<String>();
        ensure!(
            !opts.contains("location=remote") && !opts.contains("glob=true"),
            "Biber requires literal local files"
        );
    }
    let biber = command == "addbibresource"
        || (kind == Package
            && names.iter().any(|s| s == "biblatex")
            && !clean
                .split_whitespace()
                .collect::<String>()
                .contains("backend=bibtex"));
    Ok(Reference {
        kind,
        span: offset + span.start..offset + span.end,
        names,
        page,
        biber,
    })
}

#[derive(PartialEq)]
pub(crate) struct Definition {
    long: bool,
    pub(crate) body: String,
    parameters: usize,
    default: Option<String>,
}

impl Definition {
    pub(crate) fn read(text: &str, command: &str, pos: &mut usize) -> Result<(String, Self)> {
        let bytes = text.as_bytes();
        let long =
            !matches!(command, "def" | "gdef" | "edef" | "xdef") && bytes.get(*pos) != Some(&b'*');
        if bytes.get(*pos) == Some(&b'*') {
            *pos += 1;
        }
        space(bytes, pos);
        let symbol = if bytes.get(*pos) == Some(&b'{') {
            text[block(bytes, pos, b'{', b'}')?].trim()
        } else {
            let start = *pos;
            ensure!(bytes.get(*pos) == Some(&b'\\'), "expected macro name");
            *pos += 1;
            while bytes
                .get(*pos)
                .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'@')
            {
                *pos += 1;
            }
            &text[start..*pos]
        };
        let name = symbol
            .strip_prefix('\\')
            .context("expected TeX command name")?;
        ensure!(
            condition::valid_name(name) && kind(name)?.is_none(),
            "invalid or reserved macro name: {name}"
        );
        space(bytes, pos);
        let mut default = None;
        let mut parameters = 0;
        if matches!(command, "def" | "gdef" | "edef" | "xdef") {
            while bytes.get(*pos) == Some(&b'#') {
                parameters += 1;
                ensure!(
                    parameters <= 9 && bytes.get(*pos + 1) == Some(&(b'0' + parameters as u8)),
                    "only consecutive macro parameters are supported"
                );
                *pos += 2;
            }
        } else if bytes.get(*pos) == Some(&b'[') {
            let range = block(bytes, pos, b'[', b']')?;
            parameters = text[range].trim().parse()?;
            ensure!(parameters <= 9, "too many TeX macro parameters");
            space(bytes, pos);
            if bytes.get(*pos) == Some(&b'[') {
                ensure!(parameters != 0, "default without argument");
                default = Some(text[block(bytes, pos, b'[', b']')?].to_owned());
            }
        }
        space(bytes, pos);
        let range = block(bytes, pos, b'{', b'}')?;
        ensure!(range.len() <= 65536, "TeX macro definition too long");
        let body = &text[range];
        for token in COMMAND.captures_iter(body) {
            kind(&token[1])?;
        }
        Ok((
            name.to_owned(),
            Self {
                long,
                body: body.to_owned(),
                parameters,
                default,
            },
        ))
    }

    pub(crate) fn apply(&self, text: &str, pos: &mut usize) -> Result<String> {
        self.substitute(text, pos, false)
    }

    // Runtime expansion serializes a token stream back to TeX. Joining
    // \directory and "name" must never create a new control \directoryname.
    pub(crate) fn apply_runtime(&self, text: &str, pos: &mut usize) -> Result<String> {
        self.substitute(text, pos, true)
    }

    fn substitute(&self, text: &str, pos: &mut usize, runtime: bool) -> Result<String> {
        fn separate(out: &mut String, right: &str) {
            if !right.starts_with(|c: char| c.is_ascii_alphabetic() || c == '@') {
                return;
            }
            let mut suffix = out.bytes().rev().take(257).peekable();
            let mut letters = 0;
            while suffix
                .next_if(|b| b.is_ascii_alphabetic() || *b == b'@')
                .is_some()
            {
                letters += 1;
            }
            if letters > 0 && suffix.next() == Some(b'\\') {
                out.push(' ');
            }
        }
        let bytes = text.as_bytes();
        let mut args = Vec::new();
        if let Some(default) = self.default.as_ref() {
            space(bytes, pos);
            args.push(if bytes.get(*pos) == Some(&b'[') {
                &text[block(bytes, pos, b'[', b']')?]
            } else {
                default.as_str()
            });
        }
        while args.len() < self.parameters {
            space(bytes, pos);
            args.push(
                &text[block(bytes, pos, b'{', b'}').context("braced macro argument required")?],
            );
        }
        let mut out = String::new();
        let mut body = self.body.chars();
        while let Some(ch) = body.next() {
            if ch == '#' {
                let index = body
                    .next()
                    .and_then(|n| n.to_digit(10))
                    .context("invalid parameter marker")?;
                ensure!(
                    index > 0 && index as usize <= args.len(),
                    "invalid TeX parameter number"
                );
                let value = args[index as usize - 1];
                if runtime {
                    separate(&mut out, value);
                }
                out.push_str(value);
                if runtime {
                    separate(&mut out, body.as_str());
                }
            } else if ch == '\\' {
                out.push(ch);
                if let Some(c) = body.next() {
                    out.push(c);
                }
            } else {
                out.push(ch);
            }
            ensure!(out.len() <= (2 << 20), "oversized TeX macro expansion");
        }
        Ok(out)
    }
}

// A single table follows the source order across includes and local classes.
// The caller opens only the literal references produced after substitution.
#[derive(Default)]
pub(super) struct Macros {
    base: condition::Scope,
    counters: std::collections::BTreeMap<String, i32>,
    groups: Vec<condition::Scope>,
    steps: usize,
    generated: std::cell::Cell<usize>,
    input_depth: usize,
}

type Visit<'a> = dyn FnMut(&mut Macros, Reference) -> Result<()> + 'a;
impl Macros {
    fn charge(&self, n: usize) -> Result<()> {
        let total = self.generated.get() + n;
        ensure!(total <= 32 << 20, "TeX macro expansion exceeds 32 MiB");
        self.generated.set(total);
        Ok(())
    }

    fn definition(&self, name: &str) -> Option<&Definition> {
        self.groups
            .iter()
            .rev()
            .chain([&self.base])
            .find_map(|s| s.defs.get(name))
    }

    fn scope_mut(&mut self) -> &mut condition::Scope {
        self.groups.last_mut().unwrap_or(&mut self.base)
    }

    fn braces(&mut self, plain: &str) -> Result<()> {
        for c in plain.bytes() {
            match c {
                b'{' => {
                    ensure!(self.groups.len() < 128, "too many nested TeX groups");
                    self.groups.push(condition::Scope::default());
                }
                b'}' => {
                    self.groups.pop().context("unexpected end of TeX group")?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub fn expand(&mut self, text: &str, visit: &mut Visit<'_>) -> Result<String> {
        let mut out = String::new();
        self.emit(text, visit, &mut out, 0, false)?;
        Ok(out)
    }
    fn emit(
        &mut self,
        text: &str,
        visit: &mut Visit<'_>,
        out: &mut String,
        depth: usize,
        argument: bool,
    ) -> Result<()> {
        ensure!(
            depth + self.input_depth <= 48,
            "cyclic or deeply nested TeX macro"
        );
        let clean = visible(text)?;
        let mut branches = condition::Branches::default();
        let mut start = 0;
        for token in COMMAND.captures_iter(&clean) {
            let m = token.get(0).context("invalid TeX command")?;
            if m.start() < start {
                continue;
            }
            let cmd = &token[1];
            let mut pos = m.end();
            let reference_kind = kind(cmd)?;
            let active = branches.active();
            if active {
                if !argument {
                    self.braces(&clean[start..m.start()])?;
                }
                out.push_str(&text[start..m.start()]);
            }
            if matches!(cmd, "fi" | "else" | "or") {
                branches.delimiter(cmd)?;
                space(clean.as_bytes(), &mut pos);
                start = pos;
                continue;
            }
            if !active {
                branches.skip(self, cmd)?;
                start = pos;
                continue;
            }
            let declaration = matches!(
                cmd,
                "newcommand"
                    | "renewcommand"
                    | "providecommand"
                    | "DeclareRobustCommand"
                    | "def"
                    | "gdef"
                    | "edef"
                    | "xdef"
            );
            self.steps += 1;
            ensure!(self.steps <= 65_536, "excessive TeX expansion");
            if declaration {
                ensure!(!argument, "definition in TeX path");
                let (name, def) = Definition::read(&clean, cmd, &mut pos)?;
                ensure!(
                    !self.primitive(&name)
                        && self.setter(&name).is_none()
                        && !matches!(name.as_str(), "else" | "or" | "fi" | "unless"),
                    "reserved TeX conditional name"
                );
                if cmd != "providecommand" || self.definition(&name).is_none() {
                    if matches!(cmd, "gdef" | "xdef") {
                        for group in &mut self.groups {
                            group.defs.remove(&name);
                        }
                        self.base.defs.insert(name, def);
                    } else {
                        self.scope_mut().defs.insert(name, def);
                    }
                    self.check_size()?;
                }
            } else if matches!(
                cmd,
                "newif" | "newboolean" | "provideboolean" | "setboolean"
            ) || self.setter(cmd).is_some()
            {
                ensure!(!argument, "assignment in TeX path");
                self.assign(cmd, &clean, &mut pos)?;
            } else if matches!(
                cmd,
                "newcounter"
                    | "setcounter"
                    | "addtocounter"
                    | "stepcounter"
                    | "refstepcounter"
                    | "arabic"
                    | "value"
            ) {
                self.counter(cmd, &clean, &mut pos, argument, out)?;
            } else if self.primitive(cmd) || cmd == "unless" {
                branches.test(self, cmd, &clean, &mut pos)?;
                space(clean.as_bytes(), &mut pos);
            } else if matches!(cmd, "begingroup" | "bgroup" | "endgroup" | "egroup") {
                ensure!(!argument, "group in TeX path");
                let group = if matches!(cmd, "begingroup" | "bgroup") {
                    "{"
                } else {
                    "}"
                };
                self.braces(group)?;
                out.push_str(group);
            } else if let Some(k) = reference_kind {
                ensure!(!argument, "nested file operation in TeX path");
                arg_range(clean.as_bytes(), cmd, k, &mut pos)?;
                let mut resolved = m.as_str().to_owned();
                self.emit(&clean[m.end()..pos], visit, &mut resolved, depth + 1, true)?;
                let r = reference(&resolved, cmd, k, m.len(), out.len())?;
                ensure!(
                    r.names.iter().all(|v| !v.contains(['\\', '#', '$', '^'])),
                    "unresolved TeX path macro"
                );
                self.input_depth += depth + 1;
                visit(self, r)?;
                self.input_depth -= depth + 1;
                out.push_str(&resolved);
            } else if let Some(def) = self.definition(cmd) {
                let expanded = def.apply(&clean, &mut pos)?;
                self.charge(expanded.len())?;
                self.emit(&expanded, visit, out, depth + 1, argument)?;
            } else if cmd.starts_with("if") || cmd.starts_with("If") || cmd.starts_with("@if") {
                let choice = self.choose(cmd, &clean, &mut pos)?;
                // Preserve the I/O deny list even for the dormant argument.
                for token in COMMAND.captures_iter(&clean[m.end()..pos]) {
                    kind(&token[1])?;
                }
                self.emit(&text[choice], visit, out, depth + 1, argument)?;
            } else {
                out.push_str(m.as_str());
            }
            start = pos;
            ensure!(out.len() <= 32 << 20, "expanded TeX too long");
        }
        branches.end()?;
        if !argument {
            self.braces(&clean[start..])?;
        }
        out.push_str(&text[start..]);
        ensure!(out.len() <= 32 << 20, "expanded TeX too long");
        Ok(())
    }
}

// Bibliography fields are typeset as TeX too. Do not let an entry load
// extra files after the source dependency graph has already been verified.
pub(super) fn check_bibliography(text: &str) -> Result<()> {
    for token in COMMAND.captures_iter(text) {
        ensure!(kind(&token[1])?.is_none(), "file operation in bibliography");
    }
    Ok(())
}

pub(super) fn references(text: &str) -> Result<Vec<Reference>> {
    let mut result = Vec::new();
    Macros::default().expand(text, &mut |_, link| {
        ensure!(result.len() < 4096, "too many TeX references");
        result.push(link);
        Ok(())
    })?;
    Ok(result)
}

// Before resolving a dynamic condition, inspect both alternatives without
// executing definitions. Only literal file operations can reach the probe.
pub(crate) fn runtime_inputs(clean: &str) -> Result<Vec<Reference>> {
    let mut result = Vec::new();
    let mut tested = 0;
    for token in COMMAND.captures_iter(clean) {
        let cmd = &token[1];
        let k = kind(cmd)?;
        ensure!(
            !matches!(
                cmd,
                "endlinechar"
                    | "escapechar"
                    | "tracingonline"
                    | "batchmode"
                    | "scrollmode"
                    | "message"
                    | "errmessage"
                    | "typeout"
                    | "inputlineno"
                    | "readfile"
                    | "inputfile"
                    | "InputIfFileExists"
                    | "openout"
                    | "verbatiminput"
                    | "directlua"
                    | "write18"
                    | "CatchFileDef"
                    | "CatchFileEdef"
                    | "filecontents"
                    | "newread"
                    | "newwrite"
                    | "includeonly"
                    | "lstinputlisting"
                    | "endinput"
                    | "font"
                    | "fontspec"
                    | "setmainfont"
                    | "setsansfont"
                    | "setmonofont"
                    | "pdfmdfivesum"
                    | "pdffilesize"
                    | "pdffiledump"
                    | "pdffilemoddate"
                    | "inputencoding"
            ),
            "unsupported runtime TeX command: \\{cmd}"
        );
        if tested > 0 {
            tested -= 1;
            continue;
        }
        if cmd == "ifdefined" {
            let tail = &clean[token.get(0).unwrap().end()..];
            ensure!(
                tail.trim_start().starts_with('\\'),
                "expected a command after \\ifdefined"
            );
            tested = 1;
            continue;
        }
        if let Some(kind) = k {
            let start = token.get(0).unwrap().start();
            let mut pos = cmd.len() + 1;
            let tail = &clean[start..];
            arg_range(tail.as_bytes(), cmd, kind, &mut pos)?;
            ensure!(
                pos <= 8192 && result.len() < 4096,
                "excessive runtime references"
            );
            let link = reference(&tail[..pos], cmd, kind, cmd.len() + 1, start)?;
            result.push(link);
        }
    }
    Ok(result)
}
