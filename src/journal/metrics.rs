//! Deterministic counts from manuscript source. No TeX commands are executed.
use super::*;
use regex::Regex;
use std::ops::Range;

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("static pattern")
}
fn spaces(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
pub(super) fn heading(s: &str) -> String {
    re(r"[^\w]+")
        .replace_all(&s.to_lowercase(), " ")
        .trim()
        .into()
}

fn group(s: &str, start: usize, open: u8, close: u8) -> Option<(&str, usize)> {
    let bytes = s.as_bytes();
    if bytes.get(start) != Some(&open) {
        return None;
    }
    let mut depth = 1;
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b if b == open => depth += 1,
            b if b == close => {
                depth -= 1;
                if depth == 0 {
                    return Some((&s[start + 1..i], i + 1));
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}
pub(super) fn arguments<'a>(s: &'a str, name: &str) -> Vec<(&'a str, Range<usize>)> {
    let mut out = Vec::new();
    let mut skip = 0;
    for cap in re(r"\\([a-zA-Z@]+)\*?").captures_iter(s) {
        let m = cap.get(0).unwrap();
        if m.start() < skip
            || &cap[1] != name
            || s[..m.start()]
                .bytes()
                .rev()
                .take_while(|&b| b == b'\\')
                .count()
                % 2
                != 0
        {
            continue;
        }
        let mut i = m.end();
        loop {
            i = s.len() - s[i..].trim_start().len();
            if let Some((_, end)) = group(s, i, b'[', b']') {
                i = end;
            } else {
                break;
            }
        }
        if let Some((value, end)) = group(s, i, b'{', b'}') {
            out.push((value, m.start()..end));
            skip = end;
        }
    }
    out
}
fn untex(s: &str) -> String {
    let mut body = re(
        r"(?s)\$\$.*?\$\$|\$.*?\$|\\begin\{(?:figure|table)\*?\}.*?\\end\{(?:figure|table)\*?\}",
    )
    .replace_all(s, " ")
    .into_owned();
    let command = re(r"\\[a-zA-Z@]+\*?(?:\[[^\]]*\])?\{([^{}]*)\}");
    for _ in 0..4 {
        if !command.is_match(&body) {
            break;
        }
        body = command.replace_all(&body, "$1").into_owned();
    }
    spaces(&re(r"\\[a-zA-Z@]+\*?(?:\[[^\]]*\])?|[{}~]").replace_all(&body, " "))
}
fn abstract_header(s: &str) -> Option<(&str, Range<usize>)> {
    let sections = arguments(s, "section");
    for (i, (title, range)) in sections.iter().enumerate() {
        if matches!(heading(&untex(title)).as_str(), "abstract" | "摘要") {
            let end = sections.get(i + 1).map_or(s.len(), |(_, r)| r.start);
            return Some((&s[range.end..end], range.start..end));
        }
    }
    None
}
fn tex(raw: &str, refs: usize) -> Value {
    let comments = re(r"(?m)(^|[^\\])(?:\\\\)*%.*$");
    let s = comments.replace_all(raw, "$1");
    let title = arguments(&s, "title")
        .first()
        .map(|(t, _)| untex(t))
        .unwrap_or_default();
    let abs = re(r"(?s)\\begin\{abstract\}(.*?)\\end\{abstract\}");
    let summary = arguments(&s, "abstract")
        .first()
        .map(|(t, _)| untex(t))
        .or_else(|| abs.captures(&s).map(|c| untex(&c[1])))
        .or_else(|| abstract_header(&s).map(|(t, _)| untex(t)))
        .unwrap_or_default();
    let mut doc = re(r"(?s)\\begin\{document\}(.*?)\\end\{document\}")
        .captures(&s)
        .map_or_else(|| s.to_string(), |c| c[1].to_owned());
    let spans = arguments(&doc, "abstract")
        .into_iter()
        .map(|(_, r)| r)
        .collect::<Vec<_>>();
    for range in spans.into_iter().rev() {
        doc.replace_range(range, " ");
    }
    doc = abs.replace_all(&doc, " ").into_owned();
    if let Some((_, range)) = abstract_header(&doc) {
        doc.replace_range(range, " ");
    }
    let body = untex(
        &re(r"(?s)\\begin\{thebibliography\}.*?\\end\{thebibliography\}").replace_all(&doc, " "),
    );
    let mut sections = arguments(&s, "section")
        .into_iter()
        .map(|(t, _)| untex(t))
        .collect::<Vec<_>>();
    if !summary.is_empty() {
        sections.push("Abstract".into());
    }
    json!({"title":title,"abstract":summary,"body":body,"full_text":spaces(&format!("{title} {summary} {body}")),
        "sections":sections,"figures":re(r"\\begin\{figure\*?\}").find_iter(&s).count(),
        "tables":re(r"\\begin\{table\*?\}").find_iter(&s).count(),
        "references":refs+re(r"\\bibitem(?:\[[^\]]*\])?\{").find_iter(&s).count(),
        "counting_method":"deterministic TeX plain-text extraction with balanced macro arguments; body excludes abstract, bibliography, figure and table content"})
}
fn markdown(raw: &str) -> Value {
    let mut sections = vec![];
    let mut body = String::new();
    let mut summary = String::new();
    let mut current = String::new();
    let mut references = 0;
    let header = re(r"^#{1,6}\s+(.+?)\s*$");
    let item = re(r"^\s*(?:[-*]|\d+[.)])\s+");
    for line in raw.lines() {
        if let Some(c) = header.captures(line) {
            current = c[1].to_lowercase();
            sections.push(c[1].to_owned());
        } else if matches!(current.as_str(), "abstract" | "摘要") {
            summary.push_str(line);
            summary.push('\n');
        } else {
            body.push_str(line);
            body.push('\n');
            if matches!(current.as_str(), "references" | "参考文献") && item.is_match(line) {
                references += 1;
            }
        }
    }
    let title = sections.first().map(String::as_str).unwrap_or_else(|| {
        raw.lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("")
    });
    json!({"title":title,"abstract":summary.trim(),"body":spaces(&body),"full_text":spaces(raw),
        "sections":sections,"figures":re(r"!\[[^\]]*\]\([^)]+\)").find_iter(raw).count(),
        "tables":raw.lines().filter(|l|l.trim().starts_with('|')&&l.trim().ends_with('|')).count()/2,
        "references":references,"counting_method":"deterministic Markdown heading/plain-text extraction"})
}
pub(super) fn metrics(path: &Path, data: &[u8], refs: usize) -> Result<Value> {
    let raw = std::str::from_utf8(data)?.trim_start_matches('\u{feff}');
    match extension(path).as_str() {
        "tex" => Ok(tex(raw, refs)),
        "md" | "txt" => Ok(markdown(raw)),
        _ => anyhow::bail!(
            "Compliance manuscript format is not deterministically analyzable. Supply .tex, .md or .txt source."
        ),
    }
}
pub(super) fn references(data: &[u8]) -> Result<usize> {
    Ok(re(r"(?m)^\s*@\w+\s*\{")
        .find_iter(std::str::from_utf8(data)?)
        .count())
}
pub(super) fn pages(data: &[u8]) -> Result<u32> {
    use std::{io::Write, process::Command};
    ensure!(data.starts_with(b"%PDF-"), "Invalid PDF header.");
    let mut tmp = tempfile::Builder::new().suffix(".pdf").tempfile()?;
    tmp.write_all(data)?;
    let path = std::env::var_os("PATH").context("No PATH for pdfinfo")?;
    let exe = std::env::split_paths(&path)
        .filter(|d| d.is_absolute())
        .map(|d| d.join(format!("pdfinfo{}", std::env::consts::EXE_SUFFIX)))
        .find(|p| p.is_file())
        .context("Install Poppler pdfinfo for accurate page counting.")?;
    let out = Command::new(exe)
        .env("LC_ALL", "C")
        .arg(tmp.path())
        .output()?;
    ensure!(out.status.success(), "Cannot count rendered PDF pages.");
    let report = String::from_utf8_lossy(&out.stdout);
    let number = re(r"(?m)^Pages:\s+(\d+)")
        .captures(&report)
        .context("PDF page count unavailable.")?[1]
        .parse::<u32>()?;
    ensure!(number > 0, "PDF contains no pages.");
    Ok(number)
}
