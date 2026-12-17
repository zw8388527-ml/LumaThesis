use super::{NUMERIC, re, text};
use anyhow::Result;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(clap::Args)]
pub struct Args {
    tex: PathBuf,
    #[arg(long)]
    bib: Option<PathBuf>,
    #[arg(long,default_value="venue",value_parser=["venue","numeric-brackets"])]
    citation_style: String,
    #[arg(long)]
    json: bool,
    #[arg(long)]
    markdown: bool,
}

#[derive(serde::Serialize, Debug)]
pub(super) struct Finding {
    pub severity: &'static str,
    pub check: &'static str,
    pub message: String,
    line: Option<usize>,
}

// Keep byte positions stable when excluding comments, math and citeproc labels.
fn mask(src: &str, ranges: impl Iterator<Item = std::ops::Range<usize>>) -> String {
    let mut out = src.as_bytes().to_vec();
    for range in ranges {
        for c in &mut out[range] {
            if *c != b'\n' {
                *c = b' ';
            }
        }
    }
    String::from_utf8(out).expect("mask covers whole UTF-8 characters")
}
fn escaped(s: &str, at: usize) -> bool {
    s.as_bytes()[..at]
        .iter()
        .rev()
        .take_while(|&&b| b == b'\\')
        .count()
        % 2
        == 1
}
pub(super) fn strip_comments(raw: &str) -> String {
    let mut ranges = Vec::new();
    let mut offset = 0;
    for line in raw.split_inclusive('\n') {
        if let Some((i, _)) = line.match_indices('%').find(|(i, _)| !escaped(line, *i)) {
            ranges.push(offset + i..offset + line.len())
        }
        offset += line.len();
    }
    mask(raw, ranges.into_iter())
}
fn masked_prose(body: &str) -> String {
    let mut ranges =
        re(r"(?s)\\includegraphics\[[^\]]*\]|\$\$.*?\$\$|\\\[.*?\\\]|\\\(.*?\\\)|\$[^$]*?\$")
            .find_iter(body)
            .map(|m| m.range())
            .collect::<Vec<_>>();
    for start in re(r"\\citeproc\{[^{}]+\}\{").find_iter(body) {
        let mut depth = 1;
        for (i, b) in body.as_bytes().iter().enumerate().skip(start.end()) {
            match *b {
                b'{' if !escaped(body, i) => depth += 1,
                b'}' if !escaped(body, i) => depth -= 1,
                _ => continue,
            }
            if depth == 0 {
                ranges.push(start.start()..i + 1);
                break;
            }
        }
    }
    mask(body, ranges.into_iter())
}

struct Report {
    starts: Vec<usize>,
    items: Vec<Finding>,
}
impl Report {
    fn line(&self, p: usize) -> usize {
        self.starts.partition_point(|i| *i <= p)
    }
    fn push(
        &mut self,
        severity: &'static str,
        check: &'static str,
        pos: Option<usize>,
        message: impl Into<String>,
    ) {
        self.items.push(Finding {
            severity,
            check,
            line: pos.map(|p| self.line(p)),
            message: message.into(),
        });
    }
    fn error(&mut self, check: &'static str, p: usize, s: impl Into<String>) {
        self.push("error", check, Some(p), s)
    }
    fn warn(&mut self, check: &'static str, p: usize, s: impl Into<String>) {
        self.push("warning", check, Some(p), s)
    }
}

fn structure(r: &mut Report, s: &str) {
    for (marker, check) in [
        (r"\begin{document}", "document"),
        (r"\end{document}", "document"),
        (r"\title{", "title"),
        (r"\maketitle", "title"),
    ] {
        if !s.contains(marker) {
            r.push("error", check, None, format!("Missing {marker}"));
        }
    }
    for m in re(r"(?m)^[ \t]*\\\\(?:documentclass|usepackage|RequirePackage|begin|end|section|subsection|title|author|date|maketitle)\b").find_iter(s){
        r.error("serialized-command",m.start(),"Serialized LaTeX command. Use one leading backslash.")
    }
    for m in re(r"<<<<<<<|=======|>>>>>>>").find_iter(s) {
        r.error(
            "merge-marker",
            m.start(),
            format!("Conflict marker {}", m.as_str()),
        );
    }
    for m in re(r"(?i)\[NEED (?:DATA|CITATION):[^\]]*\]|TODO|FIXME").find_iter(s) {
        r.warn(
            "placeholder",
            m.start(),
            format!("Placeholder remains: {}", m.as_str()),
        );
    }
    let mut braces = Vec::new();
    let mut envs = Vec::new();
    let mut align = 0;
    let alignment = |e: &str| {
        matches!(
            e.trim_end_matches('*'),
            "align"
                | "aligned"
                | "array"
                | "tabular"
                | "tabularx"
                | "longtable"
                | "matrix"
                | "pmatrix"
                | "bmatrix"
                | "cases"
                | "split"
                | "alignat"
        )
    };
    for c in re(r"\\(begin|end)\{([^{}]+)\}|[{}&]").captures_iter(s) {
        let p = c.get(0).unwrap().start();
        if escaped(s, p) {
            continue;
        }
        match &c[0] {
            "{" => braces.push(p),
            "}" => {
                if braces.pop().is_none() {
                    r.error("braces", p, "Unmatched closing brace.")
                }
            }
            "&" => {
                if align == 0 {
                    r.warn("special-char", p, "Unescaped & outside tables/math.")
                }
            }
            _ if &c[1] == "begin" => {
                let e = c.get(2).unwrap().as_str();
                align += i32::from(alignment(e));
                envs.push((e, p))
            }
            _ => match envs.pop() {
                Some((e, prev)) => {
                    align -= i32::from(alignment(e));
                    if e != &c[2] {
                        r.error(
                            "environment",
                            p,
                            format!("{} closes {} from line {}.", &c[0], e, r.line(prev)),
                        )
                    }
                }
                None => r.error(
                    "environment",
                    p,
                    format!("{} has no matching begin.", &c[0]),
                ),
            },
        }
    }
    for p in braces.into_iter().rev().take(10) {
        r.error("braces", p, "Unmatched opening brace.");
    }
    for (e, p) in envs.into_iter().rev().take(10) {
        r.error("environment", p, format!("Unclosed {e}."));
    }
}
fn keys(group: &str) -> impl Iterator<Item = &str> {
    group
        .split(',')
        .map(str::trim)
        .filter(|k| !k.is_empty() && !k.contains('#'))
}
fn collect<'a>(s: &'a str, pat: &str) -> BTreeSet<&'a str> {
    re(pat)
        .captures_iter(s)
        .map(|c| c.get(1).unwrap().as_str())
        .collect()
}
fn references(r: &mut Report, s: &str, bib: Option<&str>, numeric: bool) {
    let mut labels = BTreeMap::new();
    for c in re(r"\\label\{([^{}]+)\}").captures_iter(s) {
        let key = c.get(1).unwrap().as_str();
        let p = c.get(0).unwrap().start();
        if let Some(line) = labels.get(key) {
            r.error(
                "label",
                p,
                format!("Duplicate label {key} also defined at line {line}."),
            );
        }
        labels.entry(key).or_insert(r.line(p));
    }
    for c in re(r"\\(?:ref|autoref|cref|Cref|eqref|pageref)\*?\{([^{}]+)\}").captures_iter(s) {
        for key in keys(&c[1]) {
            if !labels.contains_key(key) {
                r.warn(
                    "reference",
                    c.get(0).unwrap().start(),
                    format!("Reference {key} has no matching label."),
                );
            }
        }
    }
    for c in re(r"\b(Figure|Table)(?:~|\s)+\\ref\{((?:fig|tbl):[^{}]+)\}").captures_iter(s) {
        if (&c[1] == "Figure") != c[2].starts_with("fig:") {
            r.error(
                "link-destination",
                c.get(0).unwrap().start(),
                format!("Wrong-kind destination for {}: {}", &c[1], &c[2]),
            );
        }
    }
    let bibitems = collect(s, r"\\bibitem(?:\[[^\]]*\])?\{([^{}]+)\}");
    let targets = collect(s, r"\\hypertarget\{([^{}]+)\}");
    let bibkeys = collect(bib.unwrap_or(""), r"@\w+\s*[\{(]\s*([^,\s]+)");
    let mut used = BTreeSet::new();
    for c in
        re(r"\\(cite\w*|parencite|textcite|autocite|hyperlink)\*?(?:\[[^\]]*\]){0,2}\{([^{}]+)\}")
            .captures_iter(s)
    {
        let p = c.get(0).unwrap().start();
        if s[..p].trim_end().ends_with("DocumentCommand") {
            continue;
        }
        let kind = &c[1];
        for key in keys(c.get(2).unwrap().as_str()) {
            if (kind == "citeproc" && !bibitems.contains(key))
                || (kind == "hyperlink" && !targets.contains(key))
            {
                r.error(
                    "link-destination",
                    p,
                    format!("Missing {kind} destination {key}."),
                );
            }
            if kind == "hyperlink" {
                continue;
            }
            used.insert(key);
            let key = if kind == "citeproc" {
                key.trim_start_matches("ref-")
            } else {
                key
            };
            if bib.is_some() && !bibkeys.contains(key) {
                r.error(
                    "citation",
                    p,
                    format!("Citation key {key} not found in BibTeX file."),
                );
            }
        }
    }
    if !used.is_empty() && bib.is_none() {
        r.push(
            "warning",
            "citation",
            None,
            "Citations found, but no --bib file was provided.",
        );
    }
    let Some(offset) = s.find(r"\begin{document}") else {
        return;
    };
    let body = masked_prose(&s[offset..]);
    if numeric {
        for (pat, label) in [
            (r"\(\[\d+(?:\s*[,–-]\s*\d+)*\]\)", "Parenthesized citation"),
            (
                r"\(\s*[A-Z][A-Za-z.'’\-]+(?:\s+et\s+al\.?|\s+and\s+[A-Z][A-Za-z.'’\-]+|\s*&\s*[A-Z][A-Za-z.'’\-]+)?,\s*\d{4}[a-z]?\s*\)",
                "Author-year citation",
            ),
        ] {
            for m in re(pat).find_iter(&body) {
                r.error(
                    "citation-format",
                    offset + m.start(),
                    format!("{label} {} should use numeric square brackets.", m.as_str()),
                );
            }
        }
    }
    if used.is_empty() {
        let end = re(r"\\begin\{thebibliography\}|\\bibliography\b")
            .find(&body)
            .map_or(body.len(), |m| m.start());
        let marks = re(NUMERIC)
            .find_iter(&body[..end])
            .filter(|m| !body[..m.start()].ends_with(|c: char| c.is_alphanumeric() || c == '_'))
            .collect::<Vec<_>>();
        if let Some(m) = marks.first() {
            r.error(
                "citation-linkage",
                offset + m.start(),
                format!(
                    "In-text citations use literal bracket numbers ({}) with no \\cite command.",
                    m.as_str()
                ),
            );
            let nums = re(r"\d+");
            let max = marks
                .iter()
                .flat_map(|m| nums.find_iter(m.as_str()))
                .filter_map(|n| n.as_str().parse::<usize>().ok())
                .max()
                .unwrap_or(0);
            let count = if bibitems.is_empty() {
                bibkeys.len()
            } else {
                bibitems.len()
            };
            if count > 0 && max > count {
                r.push(
                    "error",
                    "citation-linkage",
                    None,
                    format!("Citation [{max}] exceeds {count} entries. Numbering is out of sync."),
                );
            }
        }
    } else {
        let missing: Vec<_> = bibitems.difference(&used).copied().take(5).collect();
        if !missing.is_empty() {
            r.push(
                "warning",
                "citation-linkage",
                None,
                format!("Uncited bibliography items include {}", missing.join(", ")),
            );
        }
    }
}
pub(super) fn check(path: &Path, src: &str, bib: Option<&str>, numeric: bool) -> Vec<Finding> {
    let s = strip_comments(src);
    let mut r = Report {
        starts: std::iter::once(0)
            .chain(s.match_indices('\n').map(|(i, _)| i + 1))
            .collect(),
        items: Vec::new(),
    };
    structure(&mut r, &s);
    references(&mut r, &s, bib, numeric);
    let base = path.parent().unwrap_or(Path::new("."));
    let mut roots = vec![base.to_owned()];
    let subdir = re(r"\{([^{}]+)\}");
    for c in re(r"\\graphicspath\{((?:\{[^{}]+\}\s*)+)\}").captures_iter(&s) {
        roots.extend(
            subdir
                .captures_iter(&c[1])
                .map(|inner| base.join(&inner[1])),
        );
    }
    for c in re(r"\\includegraphics(?:\[[^\]]*\])?\s*\{([^{}]+)\}").captures_iter(&s) {
        let name = &c[1];
        if !roots.iter().any(|root| {
            let p = root.join(name);
            p.is_file()
                || (p.extension().is_none()
                    && ["pdf", "png", "jpg", "jpeg", "eps", "tif", "tiff"]
                        .iter()
                        .any(|e| p.with_extension(e).is_file()))
        }) {
            r.warn(
                "graphics",
                c.get(0).unwrap().start(),
                format!("Graphic {name} was not found."),
            );
        }
    }
    r.items
}
pub(super) fn run(a: Args) -> Result<bool> {
    let findings = check(
        &a.tex,
        &text(&a.tex)?,
        a.bib.as_deref().map(text).transpose()?.as_deref(),
        a.citation_style == "numeric-brackets",
    );
    let errors = findings.iter().filter(|i| i.severity == "error").count();
    if a.json {
        println!("{}", serde_json::to_string_pretty(&findings)?);
    } else {
        println!(
            "# LaTeX Guard Report\n\n- TeX file: {}\n- BibTeX file: {}\n- Errors: {errors}\n- Warnings: {}\n",
            a.tex.display(),
            a.bib
                .map_or("not provided".into(), |p| p.display().to_string()),
            findings.len() - errors
        );
        if findings.is_empty() {
            println!("No guard issues found.");
        } else {
            println!("| Severity | Check | Line | Message |\n|---|---|---:|---|");
            for f in findings {
                println!(
                    "| {} | {} | {} | {} |",
                    f.severity,
                    f.check,
                    f.line.map_or_else(String::new, |i| i.to_string()),
                    f.message.replace('|', "\\|")
                );
            }
        }
    }
    Ok(errors == 0)
}
