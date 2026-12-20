//! Hash-pinned, local TeX adapters. Applying one never executes manuscript code.
use super::*;
use crate::tex_syntax::{self, Kind};

use regex::Regex;
use serde::Deserialize;
use std::ops::Range;
mod checks;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    path: String,
    sha256: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Spec {
    schema_version: String,
    name: String,
    purpose: String,
    version: String,
    source_url: String,
    checked_at: String,
    source_locator: String,
    template: File,
    #[serde(default)]
    assets: Vec<File>,
    rules: Rules,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Rules {
    document_class: String,
    class_options: Vec<String>,
    #[serde(default)]
    required_packages: Vec<String>,
    #[serde(default)]
    forbidden_packages: Vec<String>,
    columns: Option<u8>,
    font_size_pt: Option<u8>,
    margin_mm: Option<f64>,
    line_spread: Option<f64>,
    #[serde(default)]
    section_order: Vec<String>,
    #[serde(default)]
    abstract_labels: Vec<String>,
    keyword_environment: Option<String>,
    keyword_separator: Option<String>,
    keywords_min: Option<usize>,
    keywords_max: Option<usize>,
    bibliography_style: Option<String>,
    #[serde(default)]
    require_citations: bool,
    #[serde(default)]
    anonymous: bool,
    figure_caption: Option<String>,
    table_caption: Option<String>,
}

impl File {
    fn load(&self, base: &Path) -> Result<Vec<u8>> {
        ensure!(
            bundle::safe_name(&self.path),
            "unsafe layout file name: {}",
            self.path
        );
        let bytes = read(Some(base), &base.join(&self.path), 32 << 20)?;
        let exact = digest(&bytes) == self.sha256;
        // Git may check out text adapters with CRLF on Windows. Only .in
        // accepts its LF digest. Class, style and reference assets stay exact.
        if !exact && extension(Path::new(&self.path)) == "in" {
            let lf = std::str::from_utf8(&bytes)?.replace("\r\n", "\n");
            if digest(lf.as_bytes()) == self.sha256 {
                return Ok(lf.into_bytes());
            }
        }
        ensure!(exact, "layout asset SHA-256 mismatch: {}", self.path);
        Ok(bytes)
    }
}

struct Adapter {
    spec: Spec,
    template: String,
    assets: BTreeMap<String, Vec<u8>>,
}
impl Adapter {
    fn load(path: &Path, data: &Value) -> Result<Self> {
        let spec: Spec = serde_json::from_value(data.clone()).context("invalid layout contract")?;
        ensure!(
            spec.schema_version == "1.0" && matches!(spec.purpose.as_str(), "draft" | "submission"),
            "expected layout version 1.0 and purpose draft or submission"
        );
        ensure!(
            !spec.name.trim().is_empty()
                && !spec.version.trim().is_empty()
                && spec.source_url.starts_with("https://")
                && !spec.source_locator.trim().is_empty(),
            "missing class/template version or source evidence"
        );
        chrono::NaiveDate::parse_from_str(&spec.checked_at, "%Y-%m-%d")?;
        let r = &spec.rules;
        ensure!(
            !r.document_class.is_empty()
                && r.columns.is_none_or(|v| matches!(v, 1 | 2))
                && r.margin_mm.is_none_or(|v| v > 0.)
                && r.line_spread.is_none_or(|v| v > 0.)
                && r.font_size_pt != Some(0)
                && r.keywords_min.unwrap_or(0) <= r.keywords_max.unwrap_or(usize::MAX)
                && r.keyword_separator
                    .as_ref()
                    .is_none_or(|s| !s.trim().is_empty())
                && [r.figure_caption.as_deref(), r.table_caption.as_deref()]
                    .iter()
                    .all(|v| matches!(v, None | Some("before" | "after"))),
            "invalid layout settings"
        );
        let base = path.parent().context("missing profile directory")?;
        let template = String::from_utf8(spec.template.load(base)?)?;
        let mut slots = vec!["title", "preamble", "abstract", "keywords", "body"];
        if !r.anonymous {
            slots.push("author");
        }
        let mut seen = BTreeSet::new();
        let visible = tex_syntax::visible(&template)?;
        for cap in Regex::new(r"\{\{(?:lt|qt):([a-z_]+)\}\}")?.captures_iter(&visible) {
            ensure!(
                slots.contains(&&cap[1]) && seen.insert(cap[1].to_owned()),
                "duplicate or unknown template slot: {}",
                &cap[1]
            );
        }
        ensure!(
            seen.len() == slots.len()
                && (template.matches("{{qt:").count() + template.matches("{{lt:").count())
                    == slots.len(),
            "missing template slot, expected {slots:?}"
        );
        let mut assets = BTreeMap::new();
        let mut names = BTreeSet::new();
        let mut size = 0;
        for file in &spec.assets {
            let ext = extension(Path::new(&file.path));
            ensure!(
                matches!(ext.as_str(), "cls" | "sty" | "bst" | "cfg" | "def" | "clo")
                    && names.insert(file.path.to_lowercase()),
                "unsupported or duplicate class asset: {}",
                file.path
            );
            let bytes = file.load(base)?;
            size += bytes.len();
            ensure!(size <= 64 << 20, "layout assets exceed 64 MiB");
            assets.insert(file.path.clone(), bytes);
        }
        Ok(Self {
            spec,
            template,
            assets,
        })
    }
    fn info(&self) -> Value {
        let s = &self.spec;
        json!({"name":s.name,"version":s.version,"purpose":s.purpose,"source_url":s.source_url,"source_locator":s.source_locator,
            "checked_at":s.checked_at,"template_sha256":s.template.sha256,"assets":self.assets.keys().collect::<Vec<_>>(),
            "rendered_layout_verified":false,"external_action_authorized":false})
    }
}

pub(super) fn profile(path: &Path, p: &Value, a: &mut Audit) {
    let Some(layout) = p["format"].get("layout") else {
        return;
    };
    match Adapter::load(path, layout) {
        Err(e) => a.findings.push(format!("format.layout: {e:#}")),
        Ok(adapter) => {
            if adapter.spec.purpose == "draft" {
                a.warnings.push("Draft layout only. Final submission requires a profile-specific submission adapter.".into());
            } else {
                let cited = strings(&p["format"]["source_ids"]);
                a.require(
                    list(&p["sources"]).iter().any(|s| {
                        s["authority"] == "official"
                            && s["url"] == adapter.spec.source_url
                            && cited.contains(&text(s, "id"))
                    }),
                    "Submission layout must cite its official source URL in format.source_ids.",
                );
            }
        }
    }
}

fn source_parts(raw: &str, anonymous: bool) -> Result<BTreeMap<&'static str, String>> {
    let visible = tex_syntax::visible(raw)?;
    let mut parts = BTreeMap::new();
    let mut ranges = Vec::new();
    let begin = one(&visible, r"\\begin\s*\{document\}")?;
    let end = one(&visible, r"\\end\s*\{document\}")?;
    ensure!(
        begin.end < end.start && visible[end.end..].trim().is_empty(),
        "unexpected text outside document"
    );
    for key in ["title", "author", "keywords"] {
        let args = metrics::arguments(&visible, key);
        if key == "author" && args.is_empty() && anonymous {
            continue;
        }
        ensure!(
            args.len() == 1 && !args[0].0.trim().is_empty(),
            "expected a single nonempty \\{key} argument"
        );
        let (arg, span) = &args[0];
        let start = span.end - 1 - arg.len();
        parts.insert(key, raw[start..span.end - 1].to_owned());
        ranges.push(span.clone());
    }
    let abs_start = one(&visible, r"\\begin\s*\{abstract\}")?;
    let abs_end = one(&visible, r"\\end\s*\{abstract\}")?;
    ensure!(
        begin.end <= abs_start.start && abs_start.end < abs_end.start && abs_end.end <= end.start,
        "invalid abstract placement"
    );
    parts.insert("abstract", raw[abs_start.end..abs_end.start].to_owned());
    ranges.push(abs_start.start..abs_end.end);
    ranges.push(one(
        &visible,
        r"\\documentclass\s*(?:\[[^\]]*\]\s*)?\{[^{}]+\}",
    )?);
    for pattern in [r"\\maketitle\b", r"\\bibliographystyle\s*\{[^{}]+\}"] {
        ranges.extend(Regex::new(pattern)?.find_iter(&visible).map(|m| m.range()));
    }
    ranges.sort_by_key(|r| r.start);
    ensure!(
        ranges.windows(2).all(|w| w[0].end <= w[1].start),
        "overlapping front-matter commands"
    );
    let mut remaining = raw.to_owned();
    for r in ranges.into_iter().rev() {
        ensure!(
            r.end <= begin.start || (r.start >= begin.end && r.end <= end.start),
            "invalid front-matter location"
        );
        remaining.replace_range(r.clone(), &" ".repeat(r.len()));
    }
    parts.insert("preamble", remaining[..begin.start].trim().to_owned());
    parts.insert("body", remaining[begin.end..end.start].trim().to_owned());
    ensure!(!parts["body"].is_empty(), "no manuscript body");
    Ok(parts)
}
fn one(s: &str, pattern: &str) -> Result<Range<usize>> {
    let re = Regex::new(pattern)?;
    let mut matches = re.find_iter(s);
    let item = matches
        .next()
        .with_context(|| format!("expected {pattern}"))?;
    ensure!(matches.next().is_none(), "duplicate {pattern}");
    Ok(item.range())
}

fn render(adapter: &Adapter, source: &str) -> Result<String> {
    let mut parts = source_parts(source, adapter.spec.rules.anonymous)?;
    let sep = adapter
        .spec
        .rules
        .keyword_separator
        .as_deref()
        .unwrap_or(",");
    let keywords = parts["keywords"]
        .split(',')
        .map(str::trim)
        .collect::<Vec<_>>();
    ensure!(keywords.iter().all(|k| !k.is_empty()), "empty keyword");
    let delimiter = if sep.starts_with('\\') {
        format!(" {sep} ")
    } else {
        format!("{sep} ")
    };
    let joined = keywords.join(&delimiter);
    parts.insert("keywords", joined);
    let slots = Regex::new(r"\{\{(?:lt|qt):([a-z_]+)\}\}")?;
    let result = slots
        .replace_all(&adapter.template, |caps: &regex::Captures<'_>| {
            parts[&caps[1]].clone()
        })
        .into_owned();
    ensure!(
        !result.contains("{{qt:") && !result.contains("{{lt:"),
        "unresolved template slot"
    );
    Ok(result)
}

fn dependencies(path: &Path, src: &str) -> Result<BTreeMap<String, Vec<u8>>> {
    let dir = path.parent().context("missing manuscript directory")?;
    let mut files = BTreeMap::new();
    let mut size = 0usize;
    let mut include = |name: String| -> Result<()> {
        ensure!(bundle::safe_name(&name), "unsafe TeX dependency {name}");
        if let std::collections::btree_map::Entry::Vacant(entry) = files.entry(name) {
            let bytes = read(Some(dir), &dir.join(entry.key()), 32 << 20)?;
            size += bytes.len();
            ensure!(size <= 128 << 20, "layout dependencies exceed 128 MiB");
            entry.insert(bytes);
        }
        Ok(())
    };
    for item in tex_syntax::references(src)? {
        for name in item.names {
            let name = name.trim_start_matches("./");
            match item.kind {
                Kind::Bib => include(if name.ends_with(".bib") {
                    name.into()
                } else {
                    format!("{name}.bib")
                })?,
                Kind::Graphic => {
                    ensure!(
                        matches!(
                            extension(Path::new(name)).as_str(),
                            "png" | "jpg" | "jpeg" | "pdf" | "eps"
                        ),
                        "explicit figure extension required for {name}"
                    );
                    include(name.into())?;
                }
                _ => (),
            }
        }
    }
    Ok(files)
}

fn assess(adapter: &Adapter, path: &Path, raw: &[u8]) -> Result<Audit> {
    let mut a = Audit::new("journal_layout", path);
    ensure!(
        extension(path) == "tex",
        "layout checks require a TeX manuscript"
    );
    let (expanded, children) = inputs::expand(path, raw)?;
    let source = std::str::from_utf8(&expanded)?;
    let mut deps = dependencies(path, source)?;
    let base = path.parent().context("missing manuscript directory")?;
    for (name, expected) in &adapter.assets {
        let bytes = read(Some(base), &base.join(name), 32 << 20)?;
        ensure!(&bytes == expected, "changed class asset {name}");
        deps.insert(name.clone(), bytes);
    }
    let mut files = children;
    for (name, bytes) in &deps {
        files.push(json!({"path":name,"sha256":digest(bytes)}));
    }
    let checks = checks::inspect(&adapter.spec.rules, source, &deps)?;
    for check in &checks {
        if check["passed"] != true {
            a.findings.push(format!(
                "Layout {}: expected {}, observed {}",
                text(check, "id"),
                check["expected"],
                check["observed"]
            ));
        }
    }
    a.details = adapter.info();
    a.details["checks"] = json!(checks);
    a.details["manuscript_sha256"] = json!(digest(raw));
    a.details["dependencies"] = json!(files);
    Ok(a)
}

pub(super) fn audit_profile(
    profile: &Input,
    manuscript: &Path,
    raw: &[u8],
    final_phase: bool,
) -> Result<Audit> {
    let adapter = Adapter::load(&profile.path, &profile.value["format"]["layout"])?;
    // Match read()'s canonical dependency paths, including the verbatim
    // Windows drive prefix, before checking containment in the TeX folder.
    let path = manuscript.canonicalize()?;
    let mut a = assess(&adapter, &path, raw)?;
    a.require(
        !final_phase || adapter.spec.purpose == "submission",
        "Draft layout cannot establish submission readiness.",
    );
    Ok(a)
}
pub(crate) fn run(
    config: &Path,
    source: &Path,
    output: Option<&Path>,
    receipt: Option<&Path>,
) -> Result<Audit> {
    let config = Input::read(None, config)?;
    let data = config.value["format"]
        .get("layout")
        .unwrap_or(&config.value);
    let adapter = Adapter::load(&config.path, data)?;
    let path = source.canonicalize()?;
    let raw = read(None, &path, 32 << 20)?;
    if let Some(dest) = output {
        ensure!(extension(&path) == "tex", "expected canonical TeX source");
        let tex = render(
            &adapter,
            std::str::from_utf8(&raw)?.trim_start_matches('\u{feff}'),
        )?;
        let (expanded, children) = inputs::expand(&path, tex.as_bytes())?;
        let mut files = dependencies(&path, std::str::from_utf8(&expanded)?)?;
        for c in children {
            let name = text(&c, "path");
            ensure!(bundle::safe_name(name), "unsafe TeX child {name}");
            let root = path.parent().unwrap();
            let bytes = read(Some(root), &root.join(name), 32 << 20)?;
            ensure!(c["sha256"] == digest(&bytes), "child changed during layout");
            files.insert(name.to_owned(), bytes);
        }
        files.extend(adapter.assets.clone());
        ensure!(
            !files.keys().any(|k| k.eq_ignore_ascii_case("main.tex")),
            "main.tex conflicts with a dependency"
        );
        files.insert("main.tex".into(), tex.into_bytes());
        let temp = tempfile::tempdir()?;
        for (name, bytes) in &files {
            crate::save(&temp.path().join(name), bytes)?;
        }
        let emitted = temp.path().canonicalize()?.join("main.tex");
        let mut report = assess(&adapter, &emitted, &files["main.tex"])?;
        report.subject = dest.join("main.tex");
        report.details["input_sha256"] = json!(digest(raw));
        report.details["layout_sha256"] = json!(config.sha);
        if !report.ok() {
            return Ok(report);
        }
        files.insert(
            "layout_receipt.json".into(),
            bundle::encoded(&report.payload())?,
        );
        let prepared = bundle::Prepared { report, files };
        let out = std::path::absolute(dest)?;
        let parent = out
            .ancestors()
            .skip(1)
            .find(|d| d.is_dir())
            .context("missing output parent")?
            .canonicalize()?;
        bundle::write(&parent, &out, &prepared)?;
        return Ok(prepared.report);
    }
    let mut report = assess(&adapter, &path, &raw)?;
    report.details["layout_sha256"] = json!(config.sha);
    if let Some(file) = receipt {
        let old = Input::read(None, file)?;
        for key in [
            "manuscript_sha256",
            "layout_sha256",
            "template_sha256",
            "dependencies",
        ] {
            report.require(
                old.value["details"][key] == report.details[key],
                format!("layout receipt mismatch: {key}"),
            );
        }
    }
    Ok(report)
}
