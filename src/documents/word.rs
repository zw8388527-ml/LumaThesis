use super::{NUMERIC, re, text};
use anyhow::{Context, Result, ensure};
use roxmltree::{Document, Node};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};
use zip::ZipArchive;

pub(super) const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
pub(super) const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub(super) const WP: &str =
    "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
pub(super) const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const DOC: &str = "word/document.xml";
const RELS: &str = "word/_rels/document.xml.rels";
const STYLES: &str = "word/styles.xml";
const LIMIT: u64 = 32 * 1024 * 1024;

#[derive(clap::Args)]
pub struct Args {
    docx_path: PathBuf,
    #[arg(long, default_value_t = 200)]
    min_chars: usize,
    /// Advisory effective DPI for simple PNG placements.
    #[arg(long, default_value_t = 300.0)]
    min_figure_dpi: f64,
    #[arg(long)]
    markdown: bool,
    #[arg(long)]
    json: bool,
    #[arg(long)]
    output: Option<PathBuf>,
    #[arg(long)]
    tex: Option<PathBuf>,
    #[arg(long)]
    expected_title: Option<String>,
    #[arg(long,default_value="auto",value_parser=["auto","numeric","author-year","superscript"])]
    citation_style: String,
    #[arg(long,default_value="auto",value_parser=["auto","en","zh"])]
    language: String,
    #[arg(long,default_value="preserve",value_parser=["preserve","fallback"])]
    font_policy: String,
    /// Apply fallback font defaults only when explicitly selected. Creates a .bak_fonts backup.
    #[arg(long)]
    fix_fonts: bool,
}

#[derive(Default, serde::Serialize)]
struct Report {
    path: PathBuf,
    ok: bool,
    text_length: usize,
    paragraph_count: usize,
    findings: Vec<String>,
    title_ok: bool,
    expected_title: String,
    first_paragraph: String,
    font_ok: bool,
    expected_font: &'static str,
    actual_fonts: BTreeSet<String>,
    visible_figure_media_count: usize,
    unsupported_media: Vec<String>,
    figure_placements: Vec<Value>,
    figure_warnings: Vec<String>,
    figure_legibility_status: &'static str,
}

fn xml(zip: &mut ZipArchive<File>, name: &str) -> Result<String> {
    let entry = zip
        .by_name(name)
        .with_context(|| format!("missing {name}"))?;
    ensure!(entry.size() <= LIMIT, "Oversized XML member {name}");
    let mut buf = String::new();
    entry.take(LIMIT + 1).read_to_string(&mut buf)?;
    ensure!(buf.len() as u64 <= LIMIT, "Oversized XML member {name}");
    Ok(buf)
}

fn visible(n: Node<'_, '_>) -> bool {
    !n.ancestors().any(|p| {
        p.has_tag_name((W, "del"))
            || p.has_tag_name((W, "moveFrom"))
            || p.has_tag_name((W, "r"))
                && p.children()
                    .filter(|q| q.has_tag_name((W, "rPr")))
                    .flat_map(|properties| properties.children())
                    .any(|c| {
                        c.has_tag_name((W, "vanish"))
                            && !matches!(c.attribute((W, "val")), Some("false" | "off" | "0"))
                    })
    })
}
fn paragraphs(doc: &Document<'_>, skip_linked: bool) -> Vec<String> {
    let mut lines = Vec::new();
    for p in doc.descendants().filter(|p| p.has_tag_name((W, "p"))) {
        let mut line = String::new();
        for node in p
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().namespace() == Some(W))
        {
            if !matches!(node.tag_name().name(), "t" | "tab" | "br" | "cr")
                || node.ancestors().find(|a| a.has_tag_name((W, "p"))) != Some(p)
                || !visible(node)
            {
                continue;
            }
            if skip_linked
                && node.ancestors().any(|a| {
                    a.has_tag_name((W, "hyperlink"))
                        && a.attribute((W, "anchor"))
                            .is_some_and(|s| s.starts_with("ref-"))
                })
            {
                continue;
            }
            match node.tag_name().name() {
                "t" => line.push_str(node.text().unwrap_or("")),
                "tab" => line.push(' '),
                _ => line.push('\n'),
            }
        }
        lines.push(line.trim().replace('\u{ad}', ""));
    }
    lines
}
pub(super) fn extract(path: &Path) -> Result<String> {
    let mut zip = ZipArchive::new(File::open(path)?)?;
    let raw = xml(&mut zip, DOC)?;
    let doc = Document::parse(&raw)?;
    Ok(paragraphs(&doc, false)
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n"))
}

fn references(doc: &Document<'_>, lines: &[String], findings: &mut Vec<String>) {
    let mut bookmarks = BTreeSet::new();
    for name in doc
        .descendants()
        .filter(|n| n.has_tag_name((W, "bookmarkStart")))
        .filter_map(|n| n.attribute((W, "name")))
    {
        if !bookmarks.insert(name) {
            findings.push(format!("Duplicate Word bookmark destination: {name}"));
        }
    }
    for n in doc
        .descendants()
        .filter(|n| n.has_tag_name((W, "hyperlink")) && n.attribute((R, "id")).is_none())
    {
        if let Some(anchor) = n.attribute((W, "anchor"))
            && !anchor.eq_ignore_ascii_case("_top")
            && !bookmarks.contains(anchor)
        {
            findings.push(format!(
                "Internal Word hyperlink has missing destination: {anchor}"
            ));
        }
    }
    let field = re(r#"(?i)\b(?:PAGE)?REF\s+"?([^\s"\\]+)"#);
    let repeated = re(
        r"(?i)\bfig(?:ure)?s?(?:\.[^\S\r\n]*|[^\S\r\n]+)fig(?:ure)?s?\.?[^\S\r\n]*s?\d+(?:\.\d+)*[a-z]?\b",
    );
    for (i, p) in doc
        .descendants()
        .filter(|p| p.has_tag_name((W, "p")))
        .enumerate()
    {
        for m in repeated.find_iter(&lines[i]) {
            findings.push(format!("Repeated figure marker in Word paragraph {}: '{}'. Check the producing source/export.",i+1,m.as_str()));
        }
        let mut instr = String::new();
        let mut prefix = String::new();
        for n in p.descendants().filter(Node::is_element) {
            if n.has_tag_name((W, "t")) {
                prefix.push_str(n.text().unwrap_or(""));
            }
            if n.has_tag_name((W, "instrText")) {
                instr.push_str(n.text().unwrap_or(""));
            }
            if n.has_tag_name((W, "fldSimple")) {
                let value = n.attribute((W, "instr")).unwrap_or("");
                instr.push(' ');
                instr.push_str(value);
                instr.push(' ');
                if let Some(c) = field.captures(value) {
                    let key = &c[1];
                    if (prefix.trim_end().ends_with("Figure")
                        && (key.starts_with("lt_tbl_")
                            || key.starts_with("qt_tbl_")
                            || key.starts_with("ps_tbl_")))
                        || (prefix.trim_end().ends_with("Table")
                            && (key.starts_with("lt_fig_")
                                || key.starts_with("qt_fig_")
                                || key.starts_with("ps_fig_")))
                    {
                        findings.push(format!("Word REF points to wrong-kind destination: {key}"));
                    }
                }
            }
        }
        for c in field.captures_iter(&instr) {
            if !bookmarks.contains(&c[1]) {
                findings.push(format!("Word REF field has missing destination: {}", &c[1]));
            }
        }
    }
}

pub(super) fn png_size(data: &[u8]) -> Option<(u32, u32)> {
    if !data.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
        return None;
    }
    let w = u32::from_be_bytes(data.get(16..20)?.try_into().ok()?);
    let h = u32::from_be_bytes(data.get(20..24)?.try_into().ok()?);
    (w > 0 && h > 0).then_some((w, h))
}
fn media(
    zip: &mut ZipArchive<File>,
    doc: &Document<'_>,
    source: &str,
    rendered: &str,
    dpi: f64,
    report: &mut Report,
) -> Result<()> {
    let mut links = BTreeMap::new();
    if zip.index_for_name(RELS).is_some() {
        let rels = xml(zip, RELS)?;
        for n in Document::parse(&rels)?
            .descendants()
            .filter(|n| n.has_tag_name("Relationship"))
        {
            if n.attribute("TargetMode") == Some("External")
                || !n.attribute("Type").is_some_and(|t| t.ends_with("/image"))
            {
                continue;
            }
            if let (Some(id), Some(path)) = (n.attribute("Id"), n.attribute("Target")) {
                let name = path
                    .strip_prefix('/')
                    .map_or_else(|| format!("word/{path}"), str::to_owned)
                    .replace("%20", " ");
                links.insert(id.to_owned(), name);
            }
        }
    }
    report.unsupported_media = zip
        .file_names()
        .filter(|n| n.starts_with("word/media/") && n.to_ascii_lowercase().ends_with(".pdf"))
        .map(str::to_owned)
        .collect();
    if !report.unsupported_media.is_empty() {
        report.findings.push(format!(
            "Unsupported PDF objects are embedded in word/media: {}",
            report.unsupported_media.join(", ")
        ));
    }
    let mut seen = BTreeSet::new();
    let mut cache = BTreeMap::new();
    for n in doc
        .descendants()
        .filter(|n| (n.has_tag_name((A, "blip")) || n.has_tag_name("imagedata")) && visible(*n))
    {
        let id = n
            .attribute((R, "embed"))
            .or_else(|| n.attribute((R, "id")))
            .unwrap_or("");
        let path = links.get(id);
        let idx = report.figure_placements.len() + 1;
        let mut row = json!({"placement_index":idx,"relationship_id":id,"media_path":path,
            "min_dpi_reference":dpi,"geometry_status":"unknown","pixel_density_status":"unknown",
            "label_size_status":"unknown","visual_review_required":true});
        if let Some(name) = path
            && zip.index_for_name(name).is_some()
        {
            if !cache.contains_key(name) {
                let mut data = Vec::new();
                let file = zip.by_name(name)?;
                if file.size() <= LIMIT {
                    file.take(LIMIT + 1).read_to_end(&mut data)?;
                    cache.insert(
                        name,
                        (
                            format!("{:x}", Sha256::digest(&data)),
                            png_size(&data),
                            data.starts_with(b"\x89PNG\r\n\x1a\n"),
                        ),
                    );
                }
            }
            if let Some((sha, size, png)) = cache.get(name) {
                row["media_sha256"] = json!(sha);
                if *png {
                    seen.insert(name);
                }
                if let Some((w, h)) = size {
                    row["pixel_width"] = json!(w);
                    row["pixel_height"] = json!(h);
                    if let Some(frame) = n
                        .ancestors()
                        .find(|n| n.has_tag_name((WP, "inline")) || n.has_tag_name((WP, "anchor")))
                        && !frame.descendants().any(|a| {
                            a.has_tag_name((A, "srcRect"))
                                || a.has_tag_name((A, "tile"))
                                || a.has_attribute("rot")
                        })
                        && frame
                            .descendants()
                            .filter(|a| a.has_tag_name((A, "blip")))
                            .count()
                            == 1
                        && let Some(extent) =
                            frame.children().find(|a| a.has_tag_name((WP, "extent")))
                    {
                        let dim = |axis: &str| {
                            extent
                                .attribute(axis)
                                .and_then(|x| x.parse::<u64>().ok())
                                .unwrap_or(0) as f64
                        };
                        let (cx, cy) = (dim("cx"), dim("cy"));
                        if cx > 0. && cy > 0. {
                            let (x, y) = (*w as f64 * 914400. / cx, *h as f64 * 914400. / cy);
                            row["width_cm"] = json!(cx / 360000.);
                            row["height_cm"] = json!(cy / 360000.);
                            row["effective_dpi_x"] = json!(x);
                            row["effective_dpi_y"] = json!(y);
                            row["geometry_status"] = json!("measured");
                            row["pixel_density_status"] = json!(if x.min(y) < dpi {
                                "below_reference"
                            } else {
                                "meets_reference"
                            });
                            row["aspect_ratio_error"] = json!((y / x - 1.).abs());
                            if x.min(y) < dpi {
                                report.figure_warnings.push(format!("Placement {idx}: effective {x:.1} × {y:.1} DPI below advisory {dpi} DPI."));
                            }
                            if (y / x - 1.).abs() > 0.02 {
                                report.figure_warnings.push(format!(
                                    "Placement {idx}: image aspect ratio changed by more than 2%."
                                ));
                            }
                        }
                    }
                }
            }
        } else {
            report.figure_warnings.push(format!(
                "Placement {idx}: missing or external image. No remote files fetched."
            ));
        }
        if row["geometry_status"] == "unknown" {
            report.figure_warnings.push(format!(
                "Placement {idx}: geometry unknown. Inspect manually."
            ));
        }
        report.figure_placements.push(row);
    }
    if !report.figure_placements.is_empty() {
        report.figure_legibility_status = "unknown";
    }
    report.visible_figure_media_count = seen.len();
    let expected = re(r"\\includegraphics(?:\[[^\]]*\])?\s*\{[^{}]+\}")
        .find_iter(source)
        .count();
    if expected > seen.len() {
        report.findings.push(format!(
            "Word image-complete gate failed: {}/{expected} reader-visible PNG figure media.",
            seen.len()
        ));
    }
    if expected > 0
        && !re(r"\b(?i:fig(?:ure)?s?)\.?[^\S\r\n]*(?:[Ss]?\d+(?:\.\d+)*[a-z]?|[A-Z])\b|图\s*\d+")
            .is_match(rendered)
    {
        report
            .findings
            .push("Word figure-reference gate failed: no visible figure reference.".into());
    }
    Ok(())
}

fn surface(s: &str, lines: &[&str], findings: &mut Vec<String>) {
    for (pat, msg) in [
        (
            r"(?i)\b(?:TODO|TBD|FIXME)\b|\?\?|\[\[|\]\]",
            "unresolved placeholder pattern found",
        ),
        (
            r"\\(?:[a-zA-Z]+\s*\{|[%$&#_{}]|(?:cite[a-zA-Z]*|ref|eqref|autoref|[cC]ref|label|textbf|textit|emph|section|subsection|subsubsection|begin|end|includegraphics|caption|footnote|item|hline|toprule|midrule|bottomrule|textsubscript|textsuperscript|textasciitilde|textbackslash|AA|aa|AE|ae|OE|oe|O|o|L|l|SS|ss)\b)",
            "Unrendered LaTeX commands",
        ),
        (r"\[\?\]", "Broken cross-references"),
        (
            r"\[@[\w:.\-]+(?:\s*;\s*@[\w:.\-]+)*\]",
            "Unresolved citation markers",
        ),
        (
            r"\$[^$\n]*\\[a-zA-Z]+[^$\n]*\$|\$[^$\n\s]*[_^][^$\n\s]*\$",
            "Raw inline LaTeX math",
        ),
        (
            r"\*\*[^*\n]+\*\*|(?:^|[^a-zA-Z0-9_])\*[a-zA-Z][^*\n]*[a-zA-Z]\*(?:[^a-zA-Z0-9_]|$)",
            "Raw Markdown emphasis markers found",
        ),
    ] {
        if let Some(m) = re(pat).find(s) {
            findings.push(format!(
                "{msg}: {}",
                m.as_str().chars().take(64).collect::<String>()
            ));
        }
    }
    if re(r"[一-鿿]").is_match(s) && re(r"[\x80-\xFF]{4,}|鍚堛[劧渚佃繚閫嗘]|�").is_match(s)
    {
        findings.push("Possible garbled Chinese text.".into());
    }
    let glued = re(
        r"^[1-9]\d?(?:\.\d+)*(?:Introduction|Background|Methods?|Materials|Results|Discussion|Conclusion|References|Appendix)\b",
    );
    for line in lines {
        if glued.is_match(line) {
            findings.push(format!("Missing space after heading number: {line}"));
        }
    }
}
fn style(citations: &str, tex: &str, style: &str, findings: &mut Vec<String>) {
    let numeric = re(NUMERIC).is_match(citations);
    let author_year =
        re(r"\([A-Z][A-Za-z'’.-]+(?:\s+et al\.?|\s+and\s+[A-Z][A-Za-z'’.-]+)?,?\s+\d{4}[a-z]?\)")
            .is_match(citations);
    let numeric_bib = re(
        r"(?i)\\bibliographystyle\{(?:plain|unsrt|abbrv|ieeetr|ieee|ieeetran|acm|siam|vancouver)\}",
    )
    .is_match(tex);
    if (matches!(style, "numeric" | "superscript") || style == "auto" && numeric_bib)
        && author_year
        && !numeric
        || style == "author-year" && numeric && !author_year
    {
        findings.push(
            "Citation style mismatch. Check the CSL against the source and target venue.".into(),
        );
    }
}

fn tex_title(tex: &str) -> String {
    if let Some(c) = re(r"\\title\{((?:[^{}]|\{[^{}]*\})*)\}").captures(tex) {
        let s = re(r"\\\\\*?(?:\s*\[[^\]]*\])?|\\thanks\s*\{[^{}]*\}").replace_all(&c[1], " ");
        let s = re(r"\\(?:textbf|textit|emph|texttt)\{([^{}]*)\}").replace_all(&s, "$1");
        let s = re(r"\\([&%$#_{}])").replace_all(&s, "$1");
        let s = s
            .replace(r"\textasciitilde{}", "~")
            .replace(r"\textasciicircum{}", "^")
            .replace(r"\textbackslash{}", "\\");
        s.split_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        String::new()
    }
}
fn check_title(lines: &[&str], report: &mut Report) {
    let first = lines.first().copied().unwrap_or("");
    report.first_paragraph = first.to_owned();
    let normalize = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let expected = normalize(&report.expected_title);
    let front = normalize(&lines[..lines.len().min(5)].join(" "));
    let wrapper = re(
        r"(?i)^(?:(?:1|I)\.?\s*)?(?:abstract|keywords|introduction|methods?|materials|results|discussion|conclusion|acknowledg[e]?ments?|references|appendix|supplementary|full chinese translation|摘要|关键词|引言|绪论|介绍|导论|方法|材料|结果|讨论|结论|致谢|参考文献|附录|补充材料|完整中文翻译)",
    );
    if first.is_empty() {
        report
            .findings
            .push("no non-empty paragraphs found. Title is missing.".into());
    } else if !expected.is_empty() && front.contains(&expected) {
        report.title_ok = true;
    } else if wrapper.is_match(first) && first.chars().count() <= 40 {
        report.findings.push(
            "Word output begins with a section/wrapper heading. Place the title first.".into(),
        );
    } else if first.chars().count() < 15 {
        report
            .findings
            .push("Title candidate is too short to be a paper title.".into());
    } else if !expected.is_empty() {
        report
            .findings
            .push("Expected title not found in first 5 paragraphs.".into());
    } else {
        report.title_ok = true;
    }
}
fn inspect(a: &Args, report: &mut Report) -> Result<()> {
    let path = &a.docx_path;
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("docx"))
    {
        report.findings.push("file extension is not .docx".into());
    }
    let mut zip =
        ZipArchive::new(File::open(path).context("file does not exist or cannot be opened")?)
            .context("not a valid zip/docx file")?;
    if zip.index_for_name("[Content_Types].xml").is_none() {
        report.findings.push("missing [Content_Types].xml".into());
    }
    let raw = xml(&mut zip, DOC)?;
    let doc = Document::parse(&raw).context("word/document.xml parse error")?;
    let paras = paragraphs(&doc, false);
    references(&doc, &paras, &mut report.findings);
    let lines = paras
        .iter()
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    let s = lines.join("\n");
    report.text_length = s.chars().count();
    report.paragraph_count = lines.len();
    if report.text_length < a.min_chars {
        report.findings.push(format!(
            "text is too short: {} chars < {}",
            report.text_length, a.min_chars
        ));
    }
    if lines.is_empty() && zip.file_names().any(|n| n.starts_with("word/media/")) {
        report
            .findings
            .push("Images found in DOCX but no text.".into());
    }
    let sibling = path.with_file_name("main.tex");
    let tex = if let Some(p) = &a.tex {
        text(p)?
    } else if sibling.is_file() {
        text(&sibling)?
    } else {
        String::new()
    };
    report.expected_title = a.expected_title.clone().unwrap_or_else(|| tex_title(&tex));
    check_title(&lines, report);
    surface(&s, &lines, &mut report.findings);
    style(
        &paragraphs(&doc, true).join("\n"),
        &tex,
        &a.citation_style,
        &mut report.findings,
    );
    media(&mut zip, &doc, &tex, &s, a.min_figure_dpi, report)?;
    for member in [STYLES, "word/theme/theme1.xml"] {
        if zip.index_for_name(member).is_some() {
            let raw = xml(&mut zip, member)?;
            let styles = Document::parse(&raw).with_context(|| format!("{member} parse error"))?;
            for n in styles.descendants().filter(Node::is_element) {
                if n.has_tag_name((W, "rFonts")) {
                    report
                        .actual_fonts
                        .extend(n.attributes().map(|attr| attr.value().to_owned()));
                } else if matches!(n.tag_name().name(), "latin" | "ea" | "cs")
                    && let Some(f) = n.attribute("typeface")
                    && !f.is_empty()
                {
                    report.actual_fonts.insert(f.to_string());
                }
            }
        }
    }
    report.font_ok = true;
    Ok(())
}

pub(super) fn run(a: Args) -> Result<bool> {
    ensure!(
        a.min_figure_dpi.is_finite() && a.min_figure_dpi > 0.,
        "--min-figure-dpi must be finite and positive"
    );
    if a.fix_fonts && a.font_policy == "fallback" {
        fallback(&a.docx_path, &a.language)?;
    }
    let mut report = Report {
        path: a.docx_path.clone(),
        expected_font: "Document/template fonts",
        figure_legibility_status: "not_assessed",
        ..Default::default()
    };
    if let Err(err) = inspect(&a, &mut report) {
        report.findings.push(format!("{err:#}"));
    }
    report.ok = report.findings.is_empty();
    let status = |ok| if ok { "PASS" } else { "FAIL" };
    let mut md = format!(
        "# Word Guard Report\n\n- Path: {}\n- Structural status: {}\n- Text length: {}\n- Paragraph count: {}\n\n## Title Check\n\n- Status: {}\n- Expected title: {}\n- First non-empty paragraph: {}\n\n## Font Check\n\n- Status: {}\n- Actual fonts: {}\n\n## Figure Media Check\n\n- Visible PNG figure media: {}\n- Figure label legibility: {}\n\n## Findings\n\n",
        report.path.display(),
        status(report.ok),
        report.text_length,
        report.paragraph_count,
        status(report.title_ok),
        report.expected_title,
        report.first_paragraph.chars().take(120).collect::<String>(),
        status(report.font_ok),
        report
            .actual_fonts
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join(", "),
        report.visible_figure_media_count,
        report.figure_legibility_status
    );
    for finding in report.findings.iter().chain(report.figure_warnings.iter()) {
        md.push_str(&format!("- {finding}\n"));
    }
    if let Some(out) = &a.output {
        if out.exists() {
            let dest = out.canonicalize()?;
            let sibling = a.docx_path.with_file_name("main.tex");
            let mut backup = a.docx_path.as_os_str().to_owned();
            backup.push(".bak_fonts");
            for input in [
                &a.docx_path,
                a.tex.as_ref().unwrap_or(&sibling),
                &PathBuf::from(backup),
            ] {
                ensure!(
                    !input.exists() || input.canonicalize()? != dest,
                    "Report would overwrite an input or backup"
                );
            }
        }
        if let Some(dir) = out.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut file = tempfile::NamedTempFile::new_in(out.parent().unwrap_or(Path::new(".")))?;
        std::io::Write::write_all(&mut file, md.as_bytes())?;
        file.persist(out)?;
    }
    if a.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    }
    if a.markdown || !a.json {
        print!("{md}");
    }
    Ok(report.ok)
}

// Change only the insertion points. Re-serializing the tree can silently drop
// namespace bindings required by compatibility attributes such as mc:Ignorable.
fn supply(raw: &str, path: &[&str], attrs: &[(&str, &str)], at_end: bool) -> Result<String> {
    let doc = Document::parse(raw)?;
    let mut n = doc.root_element();
    for (i, tag) in path.iter().enumerate() {
        if let Some(child) = n.children().find(|v| v.has_tag_name((W, *tag))) {
            n = child;
            continue;
        }
        let mut content = String::new();
        for (j, name) in path[i..].iter().enumerate().rev() {
            if i + j == path.len() - 1 {
                let values = attrs
                    .iter()
                    .map(|(k, v)| format!(" w:{k}=\"{v}\""))
                    .collect::<String>();
                content = format!("<w:{name}{values}/>");
            } else {
                content = format!("<w:{name}>{content}</w:{name}>");
            }
        }
        ensure!(
            n.lookup_namespace_uri(Some("w")) == Some(W),
            "Unexpected Word namespace"
        );
        let mut result = raw.to_owned();
        let span = n.range();
        let src = &raw[span.clone()];
        if src.ends_with("/>") {
            let name = src[1..].split([' ', '\t', '\r', '\n', '/']).next().unwrap();
            result.replace_range(span.end - 2..span.end, &format!(">{content}</{name}>"));
        } else {
            let at = if at_end {
                src.rfind("</").context("No closing tag")?
            } else {
                let mut quote = None;
                src.char_indices()
                    .find_map(|(p, c)| {
                        match (quote, c) {
                            (None, '\'' | '"') => quote = Some(c),
                            (Some(x), y) if x == y => quote = None,
                            (None, '>') => return Some(p + 1),
                            _ => (),
                        }
                        None
                    })
                    .context("No start tag")?
            };
            result.insert_str(span.start + at, &content);
        }
        return Ok(result);
    }
    ensure!(
        n.lookup_namespace_uri(Some("w")) == Some(W),
        "Unexpected Word namespace"
    );
    let mut result = raw.to_owned();
    let pos = n.range().start
        + 1
        + raw[n.range()]
            .chars()
            .skip(1)
            .take_while(|c| !c.is_whitespace() && !matches!(c, '>' | '/'))
            .map(char::len_utf8)
            .sum::<usize>();
    for &(k, v) in attrs {
        if !n.attributes().any(|a| {
            a.namespace() == Some(W)
                && (a.name() == k || a.name().eq_ignore_ascii_case(&format!("{k}Theme")))
        }) {
            result.insert_str(pos, &format!(" w:{k}=\"{v}\""));
        }
    }
    Ok(result)
}
// Submission packages explicitly request a per-run override. The general
// word-guard fallback continues to preserve existing styles and geometry.
pub(crate) fn submission_fonts(path: &Path) -> Result<()> {
    ensure!(!path.is_symlink(), "Cannot repair through a symlink");
    let mut zip = ZipArchive::new(File::open(path)?)?;
    let raw = xml(&mut zip, DOC)?;
    let source = geometry(&raw)?;
    let tree = Document::parse(&source)?;
    let mut edits = Vec::new();
    let font = r#"<w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:cs="Times New Roman" w:eastAsia="SimSun"/>"#;
    for run in tree.descendants().filter(|n| n.has_tag_name((W, "r"))) {
        ensure!(
            run.lookup_namespace_uri(Some("w")) == Some(W),
            "Unexpected Word namespace"
        );
        if let Some(pr) = run.children().find(|n| n.has_tag_name((W, "rPr"))) {
            ensure!(
                pr.lookup_namespace_uri(Some("w")) == Some(W),
                "Unexpected properties namespace"
            );
            if let Some(old) = pr.children().find(|n| n.has_tag_name((W, "rFonts"))) {
                edits.push((old.range(), font.to_owned()));
            } else if source[pr.range()].ends_with("/>") {
                edits.push((
                    pr.range().end - 2..pr.range().end,
                    format!(">{font}</w:rPr>"),
                ));
            } else {
                let at = pr
                    .first_child()
                    .map_or_else(
                        || source[pr.range()].rfind("</").map(|p| pr.range().start + p),
                        |n| Some(n.range().start),
                    )
                    .context("No rPr end tag")?;
                edits.push((at..at, font.to_owned()));
            }
        } else if let Some(child) = run.first_child() {
            let at = child.range().start;
            edits.push((at..at, format!("<w:rPr>{font}</w:rPr>")));
        }
    }
    // The upstream submission template uses portrait A4 and one-inch margins.
    if let Some(section) = tree
        .root_element()
        .children()
        .find(|n| n.has_tag_name((W, "body")))
        .and_then(|body| body.children().find(|n| n.has_tag_name((W, "sectPr"))))
    {
        for node in section
            .children()
            .filter(|n| n.has_tag_name((W, "pgMar")) || n.has_tag_name((W, "pgSz")))
        {
            for a in node.attributes().filter(|a| a.namespace() == Some(W)) {
                let value = match (node.tag_name().name(), a.name()) {
                    ("pgSz", "w") => "11906",
                    ("pgSz", "h") => "16838",
                    ("pgSz", "orient") => "portrait",
                    ("pgMar", "left" | "right" | "top" | "bottom") => "1440",
                    ("pgMar", "header" | "footer") => "720",
                    ("pgMar", "gutter") => "0",
                    _ => continue,
                };
                edits.push((a.range_value(), value.to_owned()));
            }
        }
    }
    edits.sort_by_key(|(span, _)| span.start);
    let mut updated = String::with_capacity(source.len());
    let mut cursor = 0;
    for (span, replacement) in edits {
        ensure!(cursor <= span.start, "Overlapping XML edits");
        updated.push_str(&source[cursor..span.start]);
        updated.push_str(&replacement);
        cursor = span.end;
    }
    updated.push_str(&source[cursor..]);
    if raw != updated {
        ensure!(
            paragraphs(&Document::parse(&raw)?, false)
                == paragraphs(&Document::parse(&updated)?, false),
            "Text changed during formatting"
        );
        save_repair(path, zip, &updated, None)?;
    }
    Ok(())
}
fn fallback(path: &Path, lang: &str) -> Result<()> {
    let mut zip = ZipArchive::new(File::open(path)?)?;
    if zip.index_for_name(STYLES).is_none() {
        return Ok(());
    }
    ensure!(!path.is_symlink(), "Cannot repair through a symlink");
    let raw = xml(&mut zip, DOC)?;
    let styles = xml(&mut zip, STYLES)?;
    const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
    let theme = if zip.index_for_name("word/theme/theme1.xml").is_some() {
        xml(&mut zip, "word/theme/theme1.xml")?
    } else {
        "<theme/>".into()
    };
    for input in [&raw, &styles, &theme] {
        for n in Document::parse(input)?
            .descendants()
            .filter(Node::is_element)
        {
            for a in n.attributes().filter(|a| {
                a.namespace() == Some(MC)
                    && matches!(
                        a.name(),
                        "Ignorable"
                            | "MustUnderstand"
                            | "ProcessContent"
                            | "PreserveAttributes"
                            | "PreserveElements"
                    )
                    || n.has_tag_name((MC, "Choice")) && a.name() == "Requires"
            }) {
                for p in a
                    .value()
                    .split_whitespace()
                    .filter_map(|v| v.split(':').next())
                {
                    ensure!(
                        p == "xml" || n.lookup_namespace_uri(Some(p)).is_some(),
                        "Unbound compatibility prefix: {p}"
                    );
                }
            }
        }
    }
    let zh = lang == "zh"
        || lang == "auto"
            && (path.to_string_lossy().ends_with(".zh.docx") || re("[一-鿿]").is_match(&raw));
    let latin = "Times New Roman";
    let new_styles = supply(
        &styles,
        &["docDefaults", "rPrDefault", "rPr", "rFonts"],
        &[
            ("ascii", latin),
            ("hAnsi", latin),
            ("cs", latin),
            ("eastAsia", if zh { "SimSun" } else { latin }),
        ],
        false,
    )?;
    let doc = geometry(&raw)?;
    if raw == doc && styles == new_styles {
        return Ok(());
    }
    Document::parse(&doc)?;
    Document::parse(&new_styles)?;
    save_repair(path, zip, &doc, Some(&new_styles))
}
fn geometry(raw: &str) -> Result<String> {
    let doc = supply(
        raw,
        &["body", "sectPr", "pgMar"],
        &[
            ("top", "1440"),
            ("left", "1440"),
            ("right", "1440"),
            ("bottom", "1440"),
            ("header", "720"),
            ("footer", "720"),
            ("gutter", "0"),
        ],
        true,
    )?;
    supply(
        &doc,
        &["body", "sectPr", "pgSz"],
        &[("w", "11906"), ("h", "16838")],
        false,
    )
}
fn save_repair(
    path: &Path,
    mut zip: ZipArchive<File>,
    doc: &str,
    new_styles: Option<&str>,
) -> Result<()> {
    use std::io::Write;
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    let mut writer = zip::ZipWriter::new(&mut tmp);
    writer.set_raw_comment(zip.comment().into());
    for i in 0..zip.len() {
        let f = zip.by_index(i)?;
        match f.name() {
            DOC | STYLES if f.name() == DOC || new_styles.is_some() => {
                writer.start_file(f.name(), zip::write::SimpleFileOptions::default())?;
                writer.write_all(if f.name() == DOC {
                    doc.as_bytes()
                } else {
                    new_styles.context("Missing updated styles")?.as_bytes()
                })?;
            }
            _ => writer.raw_copy_file(f)?,
        }
    }
    writer.finish()?;
    drop(zip);
    {
        let mut check = ZipArchive::new(File::open(tmp.path())?)?;
        ensure!(xml(&mut check, DOC)? == doc, "DOCX read-back mismatch");
        if let Some(styles) = new_styles {
            ensure!(
                xml(&mut check, STYLES)? == styles,
                "DOCX styles read-back mismatch"
            );
        }
    }
    let mut backup = path.as_os_str().to_owned();
    backup.push(".bak_fonts");
    let mut out = File::create_new(&backup).context("Cannot safely create a new font backup")?;
    std::io::copy(&mut File::open(path)?, &mut out)?;
    out.sync_all()?;
    tmp.persist(path)?;
    Ok(())
}
