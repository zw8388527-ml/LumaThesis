//! Deterministic counts from manuscript source. No TeX commands are executed.
use super::*;
use regex::Regex;
use std::{ops::Range, sync::LazyLock};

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
    static COMMAND: LazyLock<Regex> = LazyLock::new(|| re(r"\\([a-zA-Z@]+)\*?"));
    let mut out = Vec::new();
    let mut skip = 0;
    for cap in COMMAND.captures_iter(s) {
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
    // A manuscript can contain many headings and list items. Compile the
    // text-extraction patterns once rather than once per item.
    static DISPLAY: LazyLock<Regex> = LazyLock::new(|| {
        re(r"(?s)\$\$.*?\$\$|\$.*?\$|\\begin\{(?:figure|table)\*?\}.*?\\end\{(?:figure|table)\*?\}")
    });
    static COMMAND: LazyLock<Regex> =
        LazyLock::new(|| re(r"\\[a-zA-Z@]+\*?(?:\[[^\]]*\])?\{([^{}]*)\}"));
    static FORMAT: LazyLock<Regex> = LazyLock::new(|| re(r"\\[a-zA-Z@]+\*?(?:\[[^\]]*\])?|[{}~]"));
    let mut body = DISPLAY.replace_all(s, " ").into_owned();
    for _ in 0..4 {
        if !COMMAND.is_match(&body) {
            break;
        }
        body = COMMAND.replace_all(&body, "$1").into_owned();
    }
    spaces(&FORMAT.replace_all(&body, " "))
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
fn citations(raw: &str) -> usize {
    // Include common natbib/biblatex commands, numbered citations and Pandoc citations.
    re(r"(?i)\\[a-z]*cite(?:s|p|t|alt|alp|author|year|yearpar|num)?\b\*?(?:\s*\[[^\]]*\]){0,2}|\[\s*(?:\d+(?:\s*[-–,;]\s*\d+)*|@[\w.:/-]+)\s*\]")
        .find_iter(raw).count()
}

fn keywords(raw: &str) -> usize {
    raw.split([',', ';', '|'])
        .filter(|word| !word.trim().is_empty())
        .count()
}

// Return only the count. Avoid copying author identifiers into a diagnostic.
fn orcid_markers(src: &str) -> usize {
    static MARKER: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\b\d{4}-\d{4}-\d{4}-\d{3}[0-9x]\b"));
    MARKER.find_iter(src).count()
}

fn paragraphs(raw: &str) -> usize {
    re(r"\r?\n[ \t\r]*\n|\\par\b")
        .split(raw)
        .filter(|s| !s.trim().is_empty())
        .count()
}

fn urls(raw: &str) -> usize {
    re(r"(?i)\b(?:https?://|www\.)").find_iter(raw).count()
}

fn key_points<'a>(items: impl Iterator<Item = &'a str>, tex: bool) -> (usize, usize) {
    let mut count = 0;
    let mut longest = 0;
    for value in items {
        let plain = if tex { untex(value) } else { spaces(value) };
        if !plain.is_empty() {
            count += 1;
            longest = longest.max(plain.chars().count());
        }
    }
    (count, longest)
}

// A source-level estimate. A composite bitmap can contain multiple panels.
fn figure_panels(src: &str) -> usize {
    let command = re(r"\\(plottwo|plotone|includegraphics|fig|leftfig|rightfig)\b");
    re(r"(?s)\\begin\s*\{figure\*?\}(.*?)\\end\s*\{figure\*?\}")
        .captures_iter(src)
        .map(|figure| {
            command
                .captures_iter(&figure[1])
                .map(|c| if &c[1] == "plottwo" { 2 } else { 1 })
                .sum()
        })
        .max()
        .unwrap_or(0)
}

fn abstract_displays(raw: &str) -> usize {
    re(r"\$\$[\s\S]*?\$\$|\\\[|\\begin\s*\{(?:equation|align|alignat|multline|gather|displaymath|eqnarray|table|tabular)\*?\}")
        .find_iter(raw).count()
}

// A&A supports either one prose argument or five consecutive arguments.
// Preserve empty groups, because their position determines their meaning.
fn abstract_arguments(s: &str, first: Range<usize>) -> (Vec<&str>, Range<usize>) {
    let mut end = first.end;
    let mut more = vec![];
    while more.len() < 5 {
        let i = s.len() - s[end..].trim_start().len();
        let Some((arg, after)) = group(s, i, b'{', b'}') else {
            break;
        };
        more.push(arg);
        end = after;
    }
    (more, first.start..end)
}

// The portal text is not a manuscript section. Count what will be pasted,
// preserving interior spaces, and report only numbers in the audit.
pub(super) fn short_summary(raw: &str, data: &mut Value) {
    let s = raw.trim();
    data["short_summary_paragraphs"] = json!(paragraphs(s));
    data["short_summary_list_items"] = json!(
        re(r"(?m)^[\t ]*(?:[-+*•]|\d+[.)])[\t ]+")
            .find_iter(s)
            .count()
    );
    data["short_summary"] = json!(s);
}

fn template_fields(s: &str, scopes: &BTreeSet<&str>, data: &mut Value) {
    let class = |name| {
        let classes = arguments(s, "documentclass");
        usize::from(classes.len() == 1 && classes[0].0.trim() == name)
    };
    if scopes.contains("aanda_class")
        || scopes.contains("aanda_correspondents")
        || scopes.contains("aanda_author_orcids")
    {
        let authors = arguments(s, "author");
        let mut correspondents = 0;
        let mut orcids = 0;
        for (names, _) in authors {
            correspondents += arguments(names, "corrauth")
                .iter()
                .filter(|(value, _)| !value.trim().is_empty())
                .count();
            orcids += orcid_markers(names);
        }
        data["aanda_class"] = json!(class("aa"));
        data["aanda_correspondents"] = json!(correspondents);
        data["aanda_author_orcids"] = json!(orcids);
    }
    if scopes.iter().any(|name| name.starts_with("jss_")) {
        let nonempty = |name| {
            arguments(s, name)
                .iter()
                .filter(|(v, _)| !untex(v).is_empty())
                .count()
        };
        data["jss_class"] = json!(class("jss"));
        data["jss_addresses"] = json!(nonempty("Address"));
        data["jss_keywords"] = json!(
            arguments(s, "Keywords")
                .iter()
                .map(|(t, _)| keywords(&untex(t)))
                .sum::<usize>()
        );
        // Only require plain alternatives for marked-up titles and terms.
        let plain = [("title", "Plaintitle"), ("Keywords", "Plainkeywords")]
            .iter()
            .all(|(name, alt)| {
                !arguments(s, name).iter().any(|(v, _)| v.contains('\\'))
                    || arguments(s, alt)
                        .iter()
                        .any(|(v, _)| !v.trim().is_empty() && !v.contains('\\'))
            });
        data["jss_plain_metadata"] = json!(usize::from(plain));
    }
    if scopes.contains("invalid_labels") {
        let mut seen = BTreeSet::new();
        data["invalid_labels"] = json!(
            arguments(s, "label")
                .into_iter()
                .filter(|(v, _)| v.is_empty()
                    || v.contains(char::is_whitespace)
                    || !seen.insert(*v))
                .count()
        );
    }
    if scopes.contains("section_depth") {
        data["section_depth"] = json!(
            [
                "section",
                "subsection",
                "subsubsection",
                "paragraph",
                "subparagraph"
            ]
            .iter()
            .rposition(|name| !arguments(s, name).is_empty())
            .map_or(0, |i| i + 1)
        );
    }
}

fn tex(raw: &str, refs: usize, scopes: &BTreeSet<&str>) -> Value {
    let astronomy = scopes.contains("aanda_abstract");
    let jss = scopes.iter().any(|name| name.starts_with("jss_"));
    let comments = re(r"(?m)(^|[^\\])(?:\\\\)*%.*$");
    let s = comments.replace_all(raw, "$1");
    let title = arguments(&s, "title")
        .first()
        .map(|(t, _)| untex(t))
        .unwrap_or_default();
    let short_title = ["shorttitle", "runningtitle", "ShortHeadings", "Shorttitle"]
        .into_iter()
        .find_map(|name| arguments(&s, name).first().map(|(t, _)| untex(t)))
        .or_else(|| {
            re(r"\\title\s*\[([^\]]+)\]")
                .captures(&s)
                .map(|c| untex(&c[1]))
        })
        .unwrap_or_default();
    let abs = re(r"(?s)\\begin\s*\{abstract\}(.*?)\\end\s*\{abstract\}");
    let abstract_command = if jss { "Abstract" } else { "abstract" };
    let args = arguments(&s, abstract_command);
    let mut valid_aanda = false;
    let combined;
    let (raw_summary, summary_pos) = if let Some((t, range)) = args.first() {
        let mut more = if astronomy {
            abstract_arguments(&s, range.clone()).0
        } else {
            Vec::new()
        };
        more.insert(0, t);
        valid_aanda = args.len() == 1
            && match more.as_slice() {
                [only] => !untex(only).is_empty(),
                [_, aims, methods, results, _] => [aims, methods, results]
                    .iter()
                    .all(|a| !untex(a).is_empty()),
                _ => false,
            };
        combined = more.join(" ");
        (combined.as_str(), range.start)
    } else {
        abs.captures(&s)
            .map(|c| (c.get(1).unwrap().as_str(), c.get(0).unwrap().start()))
            .or_else(|| abstract_header(&s).map(|(t, range)| (t, range.start)))
            .unwrap_or_default()
    };
    let summary = untex(raw_summary);
    let headings = arguments(&s, "section");
    let mut ordered = headings
        .iter()
        .map(|(t, range)| (range.start, untex(t)))
        .collect::<Vec<_>>();
    if !summary.is_empty() && !ordered.iter().any(|(pos, _)| *pos == summary_pos) {
        ordered.push((summary_pos, "Abstract".to_owned()));
    }
    if let Some(bib) =
        re(r"\\(?:begin\s*\{thebibliography\}|bibliography\b|printbibliography\b)").find(&s)
    {
        ordered.push((bib.start(), "References".to_owned()));
    }
    if let Some(bio) = re(r"\\begin\s*\{IEEEbiography(?:nophoto)?\}").find(&s) {
        ordered.push((bio.start(), "Biographies".to_owned()));
    }
    let significance_arg = arguments(&s, "significancestatement");
    if let Some((_, r)) = significance_arg.first() {
        ordered.push((r.start, "Significance Statement".to_owned()));
    }
    ordered.sort_by_key(|(n, _)| *n);
    let ordered = ordered.into_iter().map(|(_, t)| t).collect::<Vec<_>>();
    let section = |names: &[&str]| {
        headings
            .iter()
            .enumerate()
            .find(|(_, (t, _))| names.contains(&heading(&untex(t)).as_str()))
            .map(|(i, (_, r))| {
                let mut end = headings.get(i + 1).map_or(s.len(), |(_, next)| next.start);
                if summary_pos >= r.end {
                    end = end.min(summary_pos);
                }
                let value = &s[r.end..end];
                let stop = re(r"\\(?:end\s*\{document\}|begin\s*\{thebibliography\}|bibliography\b|printbibliography\b)")
                    .find(value).map_or(value.len(), |m|m.start());
                untex(&value[..stop])
            })
            .unwrap_or_default()
    };
    let author_summary = section(&["author summary"]);
    let plain_language_summary = section(&["plain language summary"]);
    let methods = section(&["methods", "materials and methods"]);
    let item = re(r"\\item\b(?:\s*\[[^\]]*\])?");
    let (points, longest) = key_points(
        re(r"(?s)\\begin\s*\{keypoints\}(.*?)\\end\s*\{keypoints\}")
            .captures_iter(&s)
            .flat_map(|c| item.split(c.get(1).unwrap().as_str()).skip(1)),
        true,
    );
    let significance = significance_arg
        .first()
        .map(|(t, _)| untex(t))
        .unwrap_or_else(|| section(&["significance", "significance statement"]));
    let env = re(
        r"(?s)\\begin\s*\{(?:IEEEkeywords|keywords)\}(.*?)\\end\s*\{(?:IEEEkeywords|keywords)\}",
    );
    let separators = re(r"\\(?:sep|and)\b");
    let kw = arguments(&s, "keywords")
        .iter()
        .map(|(t, _)| *t)
        .chain(
            env.captures_iter(&s)
                .filter_map(|cap| cap.get(1).map(|v| v.as_str())),
        )
        .map(|t| keywords(&untex(&separators.replace_all(t, ","))))
        .sum::<usize>();
    let aa_sep = re(r"\s+(?:--?|–)\s+|\\(?:sep|and)\b");
    let aa_kw = arguments(&s, "keywords")
        .iter()
        .map(|(t, _)| keywords(&untex(&aa_sep.replace_all(t, ","))))
        .sum::<usize>();
    let n_graphics = |src: &str| {
        re(r"\\includegraphics\b|\\begin\s*\{(?:tikzpicture|picture|axis)\}")
            .find_iter(src)
            .count()
    };
    let mut doc = re(r"(?s)\\begin\{document\}(.*?)\\end\{document\}")
        .captures(&s)
        .map_or_else(|| s.to_string(), |c| c[1].to_owned());
    let embedded_graphics = n_graphics(&doc);
    let footnotes = re(r"\\footnote(?:text|mark)?\b").find_iter(&doc).count();
    let doc_args = arguments(&doc, abstract_command);
    let spans = doc_args
        .iter()
        .map(|(_, range)| {
            if astronomy && doc_args.len() == 1 {
                abstract_arguments(&doc, range.clone()).1
            } else {
                range.clone()
            }
        })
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
    let mut sections = headings.iter().map(|(t, _)| untex(t)).collect::<Vec<_>>();
    if !summary.is_empty() {
        sections.push("Abstract".into());
    }
    let figures = re(r"\\begin\s*\{figure\*?\}").find_iter(&s).count();
    let tables = re(r"\\begin\s*\{(?:(?:deluxe)?table\*?|longtable)\}")
        .find_iter(&s)
        .count();
    let lines = re(r"\\linenumbers\b|\\documentclass\s*\[[^\]]*\blinenumbers\b")
        .find_iter(&s)
        .count();
    let mut data = json!({"title":title,"abstract":summary,"body":body,"full_text":spaces(&format!("{title} {summary} {body}")),
        "abstract_displays":abstract_displays(raw_summary), "aanda_abstract":usize::from(valid_aanda),
        "aanda_keywords":aa_kw,"lay_summary":section(&["lay summary"]),
        "plain_language_summary":plain_language_summary,"methods":methods,
        "key_points":points,"longest_key_point":longest,"max_figure_panels":figure_panels(&s),
        "abstract_paragraphs":paragraphs(raw_summary),"abstract_urls":urls(raw_summary),"line_number_markers":lines,
        "short_title":short_title,"author_summary":author_summary,"ordered_sections":ordered,
        "orcid_markers":orcid_markers(&s),"significance_statement":significance,
        "abstract_citations":citations(raw_summary),"keywords":kw,
        "abstract_graphics":n_graphics(raw_summary),"embedded_graphics":embedded_graphics,
        "abstract_headings":re(r"\\(?:(?:sub)*section|paragraph)\b").find_iter(raw_summary).count(),
        "footnotes":footnotes,
        "sections":sections,"figures":figures,"tables":tables,"display_items":figures+tables,
        "references":refs+re(r"\\bibitem(?:\[[^\]]*\])?\{").find_iter(&s).count(),
        "counting_method":"deterministic TeX plain-text extraction with balanced macro arguments; body excludes abstract, bibliography, figure and table content"});
    template_fields(&s, scopes, &mut data);
    data
}
fn markdown(raw: &str) -> Value {
    let mut sections = vec![];
    let mut body = String::new();
    let mut summary = String::new();
    let mut current = String::new();
    let mut author_summary = String::new();
    let mut plain_language_summary = String::new();
    let mut lay_summary = String::new();
    let mut methods = String::new();
    let mut points_text = String::new();
    let mut method_level = None;
    let mut significance = String::new();
    let mut labelled_summary = String::new();
    let mut short_title = "";
    let mut kw = 0;
    let mut abstract_headings = 0;
    let mut section_depth = 0;
    let mut abstract_level = None;
    let mut references = 0;
    let header = re(r"^(#{1,6})\s+(.+?)\s*$");
    let item = re(r"^\s*(?:[-*]|\d+[.)])\s+");
    for line in raw.lines() {
        if let Some(c) = header.captures(line) {
            let level = c[1].len();
            // Level one is the manuscript title in the Markdown convention.
            section_depth = section_depth.max(level - 1);
            if method_level.is_some_and(|n| level <= n) {
                method_level = None;
            }
            if abstract_level.is_some_and(|n| level > n) {
                abstract_headings += 1;
                labelled_summary.push_str(&c[2]);
                labelled_summary.push_str(": ");
                continue;
            }
            current = c[2].to_lowercase();
            if matches!(current.as_str(), "methods" | "materials and methods") {
                method_level = Some(level);
            }
            sections.push(c[2].to_owned());
            abstract_level = matches!(current.as_str(), "abstract" | "摘要").then_some(level);
        } else if let Some(t) = line.strip_prefix("Short title:") {
            short_title = t.trim();
        } else if let Some(k) = line.strip_prefix("Keywords:") {
            kw += keywords(k);
        } else if abstract_level.is_some() {
            labelled_summary.push_str(line);
            labelled_summary.push('\n');
            summary.push_str(line);
            summary.push('\n');
        } else {
            if current == "lay summary" {
                lay_summary.push_str(line);
                lay_summary.push(' ');
            }
            if current == "plain language summary" {
                plain_language_summary.push_str(line);
                plain_language_summary.push('\n');
            }
            if current == "key points" {
                points_text.push_str(line);
                points_text.push('\n');
            }
            if method_level.is_some() {
                methods.push_str(line);
                methods.push('\n');
            }
            if matches!(current.as_str(), "significance" | "significance statement") {
                significance.push_str(line);
                significance.push('\n');
            }
            if current == "author summary" {
                author_summary.push_str(line);
                author_summary.push('\n');
            }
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
    let images = re(r"!\[[^\]]*\]\([^)]+\)");
    let (points, longest) = key_points(
        re(r"(?m)^[ \t]*(?:[-*+]|\d+[.)])[ \t]+")
            .split(&points_text)
            .skip(1),
        false,
    );
    let figures = images.find_iter(raw).count();
    let tables = raw
        .lines()
        .filter(|l| l.trim().starts_with('|') && l.trim().ends_with('|'))
        .count()
        / 2;
    json!({"title":title,"abstract":summary.trim(),"body":spaces(&body),"full_text":spaces(raw),
        "plain_language_summary":plain_language_summary,"methods":methods,
        "lay_summary":lay_summary,"abstract_displays":abstract_displays(&summary),
        "abstract_paragraphs":paragraphs(&summary),"abstract_urls":urls(&summary),
        "key_points":points,"longest_key_point":longest,
        "short_title":short_title,"author_summary":author_summary,"ordered_sections":sections,
        "orcid_markers":orcid_markers(raw),"significance_statement":significance,
        "labelled_summary":spaces(&labelled_summary.replace("**", "")),
        "abstract_citations":citations(&summary),"keywords":kw,
        "abstract_graphics":images.find_iter(&summary).count(),"embedded_graphics":figures,
        "abstract_headings":abstract_headings,"section_depth":section_depth,"footnotes":re(r"\[\^[^\]]+\]").find_iter(raw).count(),
        "sections":sections,"figures":figures,"tables":tables,"display_items":figures+tables,
        "references":references,"counting_method":"deterministic Markdown heading/plain-text extraction"})
}
pub(super) fn metrics(
    path: &Path,
    data: &[u8],
    refs: usize,
    scopes: &BTreeSet<&str>,
) -> Result<Value> {
    let raw = std::str::from_utf8(data)?.trim_start_matches('\u{feff}');
    match extension(path).as_str() {
        "tex" => Ok(tex(raw, refs, scopes)),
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

// This deliberately checks only the supported JOSS authoring convention.
// It never treats arbitrary YAML tags as instructions or opens its paths.
pub(super) fn software_paper(raw: &str, data: &mut Value) {
    use pulldown_cmark::{Event, Parser, Tag, TagEnd};
    let raw = raw.trim_start_matches('\u{feff}');
    let mut lines = raw.split_inclusive('\n');
    let mut keys = BTreeMap::new();
    let mut closed = false;
    let mut body = raw;
    if lines.next().is_some_and(|s| s.trim_end() == "---") {
        let mut pos = raw.find('\n').map_or(raw.len(), |i| i + 1);
        for line in lines {
            pos += line.len();
            if matches!(line.trim_end(), "---" | "...") {
                closed = true;
                body = &raw[pos..];
                break;
            }
            if let Some((key, value)) = line.split_once(':')
                && matches!(key, "title" | "authors" | "affiliations" | "bibliography")
                && keys
                    .insert(key, value.trim().trim_matches(['\'', '"']))
                    .is_some()
            {
                break;
            }
        }
    }
    data["joss_metadata"] = json!(usize::from(
        closed
            && keys
                .get("title")
                .is_some_and(|v| !v.trim().is_empty() && !v.contains('\x60'))
            && keys.contains_key("authors")
            && keys.contains_key("affiliations")
            && keys.get("bibliography") == Some(&"paper.bib")
    ));
    let mut headings = Vec::new();
    let mut title = String::new();
    let mut in_heading = false;
    let mut in_summary = false;
    let mut summary = String::new();
    // Markdown headings inside fenced code and YAML are not actual sections.
    for event in Parser::new(body) {
        match event {
            Event::Start(Tag::Heading { .. }) => in_heading = true,
            Event::End(TagEnd::Heading(_)) => {
                in_heading = false;
                in_summary = title.trim().eq_ignore_ascii_case("Summary");
                headings.push(std::mem::take(&mut title));
            }
            Event::Text(t) | Event::Code(t) if in_heading => title.push_str(&t),
            Event::Text(t) if in_summary => {
                summary.push_str(&t);
                summary.push(' ');
            }
            _ => (),
        }
    }
    data["sections"] = json!(headings);
    data["joss_summary"] = json!(summary);
    data["body"] = json!(markdown(body)["body"]);
    data["counting_method"] = json!(
        "JOSS front-matter field markers, Markdown headings and estimated body words excluding metadata"
    );
}
