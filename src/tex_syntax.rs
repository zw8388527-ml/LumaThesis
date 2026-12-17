//! Extract literal file references without expanding user macros. Offsets always
//! refer to the original UTF-8 document, even where comments have been masked.
use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use std::ops::Range;
use std::sync::LazyLock;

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

pub(super) fn references(source: &str) -> Result<Vec<Reference>> {
    use Kind::*;
    let clean = visible(source)?;
    let bytes = clean.as_bytes();
    let mut result = Vec::new();
    let mut last = 0;
    for cap in COMMAND.captures_iter(&clean) {
        let token = cap.get(0).context("missing TeX command")?;
        if token.start() < last {
            continue;
        }
        let command = &cap[1];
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
            "openin" | "openout" | "read" | "readline" | "write" | "immediatewrite"
            | "directlua" | "latelua" | "special" | "ShellEscape" | "DelayedShellEscape"
            | "includesvg" | "inputminted" | "lstinputlisting" | "verbatiminput" | "import"
            | "subimport" | "includeonly" | "scantokens" => {
                bail!("unsupported I/O or conditional TeX command: \\{command}")
            }
            _ => continue,
        };
        ensure!(result.len() < 4096, "too many TeX references");
        let mut pos = token.end();
        if bytes.get(pos) == Some(&b'*') {
            pos += 1;
        }
        space(bytes, &mut pos);
        while bytes.get(pos) == Some(&b'[') {
            block(bytes, &mut pos, b'[', b']')?;
            space(bytes, &mut pos);
        }
        let body = if kind == Input && bytes.get(pos) != Some(&b'{') {
            let start = pos;
            while bytes
                .get(pos)
                .is_some_and(|&c| !c.is_ascii_whitespace() && !matches!(c, b'\\' | b'}' | b'{'))
            {
                pos += 1;
            }
            start..pos
        } else {
            block(bytes, &mut pos, b'{', b'}')
                .with_context(|| format!("static path required for \\{command}"))?
        };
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
            let options = &clean[token.end()..body.start - 1];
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
            body
        } else {
            token.start()..pos
        };
        result.push(Reference {
            kind,
            span,
            names,
            page,
        });
        last = pos;
    }
    Ok(result)
}

// Pandoc's sandbox does not load custom packages. Preserve simple macro
// declarations that its LaTeX reader understands, without copying package I/O.
pub(super) fn definitions(source: &str) -> Result<String> {
    let clean = visible(source)?;
    let mut defs = String::new();
    let bytes = clean.as_bytes();
    let mut last = 0;
    for cap in COMMAND.captures_iter(&clean) {
        if !matches!(
            &cap[1],
            "newcommand" | "renewcommand" | "providecommand" | "DeclareMathOperator"
        ) {
            continue;
        }
        let token = cap.get(0).context("missing TeX definition")?;
        if token.start() < last {
            continue;
        }
        let mut pos = token.end();
        if bytes.get(pos) == Some(&b'*') {
            pos += 1;
        }
        space(bytes, &mut pos);
        if bytes.get(pos) == Some(&b'{') {
            block(bytes, &mut pos, b'{', b'}')?;
        } else if bytes.get(pos) == Some(&b'\\') {
            pos += 1;
            while bytes.get(pos).is_some_and(u8::is_ascii_alphabetic) {
                pos += 1;
            }
        } else {
            continue;
        }
        space(bytes, &mut pos);
        while bytes.get(pos) == Some(&b'[') {
            block(bytes, &mut pos, b'[', b']')?;
            space(bytes, &mut pos);
        }
        if bytes.get(pos) != Some(&b'{') {
            continue;
        }
        block(bytes, &mut pos, b'{', b'}')?;
        defs.push_str(&source[token.start()..pos]);
        defs.push('\n');
        last = pos;
    }
    Ok(defs)
}
