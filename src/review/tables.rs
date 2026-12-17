use super::*;
use chrono::Datelike;
use std::sync::LazyLock;

pub(super) type Row = Vec<String>;

// Keep leading/trailing empty cells. Escaped pipes belong to a cell.
fn cells(line: &str) -> Option<Row> {
    let text = line.trim().strip_prefix('|')?.strip_suffix('|')?;
    let mut row = vec![];
    let mut buf = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => buf.push(chars.next().unwrap()),
            '|' => {
                row.push(buf.trim().to_string());
                buf.clear();
            }
            _ => buf.push(c),
        }
    }
    row.push(buf.trim().to_string());
    Some(row)
}

pub(super) fn table(text: &str, accept: impl Fn(&Row) -> bool) -> (Row, Vec<Row>) {
    let mut header = None;
    let mut rows = Vec::new();
    let mut in_table = false;
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("\x60\x60\x60") || line.trim_start().starts_with("~~~") {
            fenced = !fenced;
        }
        if fenced {
            continue;
        }
        let Some(row) = cells(line) else {
            if header.is_some() {
                break;
            }
            in_table = false;
            continue;
        };
        if row
            .iter()
            .all(|c| !c.is_empty() && c.chars().all(|v| "-: ".contains(v)))
        {
            continue;
        }
        if !in_table {
            in_table = true;
            if accept(&row) {
                header = Some(row)
            }
        } else if header.is_some() && row.iter().any(|v| !v.is_empty()) {
            rows.push(row)
        }
    }
    (header.unwrap_or_default(), rows)
}
pub(super) fn col(header: &Row, terms: &[&str]) -> Option<usize> {
    terms
        .iter()
        .find_map(|term| header.iter().position(|h| h.to_lowercase().contains(term)))
}
pub(super) fn cell(row: &Row, idx: Option<usize>) -> &str {
    idx.and_then(|i| row.get(i))
        .map(String::as_str)
        .unwrap_or_default()
}
pub(super) fn is_citation(header: &Row) -> bool {
    col(header, &["reference", "citation", "bibtex"]).is_some()
        && col(header, &["claim"]).is_some()
        && col(header, &["sentence"]).is_some()
}

pub(super) fn results(dir: &Path) -> Value {
    let path = dir.join("results_validation.md");
    let mut findings = vec![];
    let mut warnings = vec![];
    let text = read_or_note(&path, &mut findings);
    let (h, rows) = table(&text, |_| true);
    let unit = col(&h, &["results unit", "unit"]);
    let claim = col(&h, &["contribution claim", "claim tested", "contribution"]);
    let evidence = col(&h, &["result/evidence", "result / evidence", "evidence"]).or_else(|| {
        h.iter()
            .position(|title| title.eq_ignore_ascii_case("result"))
    });
    let allowed = col(&h, &["allowed interpretation"]);
    let forbidden = col(&h, &["not allowed", "interpretation not"]);
    if h.is_empty() {
        findings.push("results_validation.md must contain a Markdown table.".into());
    }
    if claim.is_none() {
        findings.push("Missing Contribution Claim Tested column.".into());
    }
    if evidence.is_none() {
        findings.push("Missing Result/Evidence column.".into());
    }
    if rows.is_empty() {
        findings.push("results_validation.md has no data rows.".into());
    }
    let mut mapped = 0;
    for (i, row) in rows.iter().enumerate() {
        let label = match cell(row, unit) {
            "" => format!("row {}", i + 1),
            v => v.to_owned(),
        };
        let before = findings.len();
        for (idx, key) in [
            (claim, "Contribution Claim Tested"),
            (evidence, "Result/Evidence"),
        ] {
            if cell(row, idx).is_empty() {
                findings.push(format!("{label}: empty {key}"));
            }
        }
        if before == findings.len() {
            mapped += 1;
        }
        for (idx, key) in [
            (allowed, "Allowed Interpretation"),
            (forbidden, "Interpretation NOT Allowed"),
        ] {
            if idx.is_some() && cell(row, idx).is_empty() {
                warnings.push(format!("{label}: empty {key}"));
            }
        }
    }
    json!({"path":path,"ok":findings.is_empty(),"row_count":rows.len(),"mapped_rows":mapped,"findings":findings,"warnings":warnings})
}

pub(super) static DOI: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?i)\b10\.\d{4,9}/[-._;()/:a-z0-9]+"));
pub(super) static ARXIV: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?i)(?:arxiv\s*:\s*|arxiv\.org/(?:abs|pdf)/)([a-z-]+/\d{7}|\d{4}\.\d{4,5})(?:v\d+)?")
});
pub(super) static URL: LazyLock<Regex> = LazyLock::new(|| re(r"https?://[^\s|}]+"));
pub(super) static YEAR: LazyLock<Regex> = LazyLock::new(|| re(r"\b(19|20)\d\d\b"));
pub(super) fn doi(text: &str) -> &str {
    let Some(m) = DOI.find(text) else { return "" };
    let mut raw = m.as_str().trim_end_matches(['.', ',', ';']);
    if raw.ends_with(')') && raw.matches(')').count() > raw.matches('(').count() {
        raw = raw.trim_end_matches(')');
    }
    raw
}
fn identity(reference: &str, source_id: &str) -> String {
    static PMID: LazyLock<Regex> =
        LazyLock::new(|| re(r"(?:pmid\s*:?\s*|pubmed\.ncbi\.nlm\.nih\.gov/)(\d+)"));
    static BIB: LazyLock<Regex> = LazyLock::new(|| re(r"@\w+\s*\{\s*([^,\s]+)"));
    let r = reference.to_lowercase();
    let value = doi(&r);
    if !value.is_empty() {
        return format!("doi:{value}");
    }
    for (label, pattern) in [("arxiv", &ARXIV), ("pmid", &PMID), ("bib", &BIB)] {
        if let Some(c) = pattern.captures(&r) {
            return format!("{label}:{}", &c[1]);
        }
    }
    if let Some(m) = URL.find(&r) {
        return format!(
            "url:{}",
            m.as_str().trim_end_matches(['.', ',', ';', ')', ']'])
        );
    }
    let id = source_id.to_lowercase();
    if !matches!(id.as_str(), "" | "-" | "n/a" | "na" | "unknown") {
        return format!("source:{id}");
    }
    format!(
        "text:{}",
        r.split(|c: char| !c.is_alphanumeric())
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    )
}

pub(super) fn bank(a: &Bank) -> Result<Value> {
    ensure!(
        a.multiplier > 0 && (0.0..=1.0).contains(&a.recent_ratio),
        "multiplier must be positive and recent-ratio between 0 and 1"
    );
    let mut findings = vec![];
    let mut warnings = vec![];
    let closed = a.scope == "closed_corpus";
    let required = a
        .target_count
        .checked_mul(if closed { 1 } else { a.multiplier })
        .context("candidate count overflow")?;
    let recent_required = (required as f64 * a.recent_ratio).ceil() as usize;
    let year = chrono::Utc::now().year() - i32::from(a.recent_years);
    let text = read_or_note(&a.path, &mut findings);
    let exhaustive = closed && text.contains("CLOSED_CORPUS_EXHAUSTIVE");
    let (h, rows) = table(&text, is_citation);
    if h.is_empty() {
        findings.push("Expected a Markdown table with reference and claim sentence columns".into());
    }
    if rows.is_empty() {
        findings.push("citation support bank has no source rows".into());
    }
    let reference = col(&h, &["reference", "bibtex", "citation"]);
    let source = col(&h, &["source id"]);
    let sentence = col(&h, &["sentence"]);
    let mut unique = HashSet::new();
    let mut recent = HashSet::new();
    let mut recent_count = 0;
    for (i, row) in rows.iter().enumerate() {
        let line = row.join(" ");
        let reftext = cell(row, reference);
        let id = identity(reftext, cell(row, source));
        if reftext.is_empty()
            || cell(row, sentence).is_empty()
            || line.chars().count() < 80
            || !line.contains(['.', '!', '?', '。', '！', '？'])
            || !["@", "doi", "http", "arxiv", "proceedings", "journal"]
                .iter()
                .any(|p| line.to_lowercase().contains(p))
        {
            findings.push(format!(
                "Row {} needs a reference and a usable claim-support sentence.",
                i + 1
            ));
        }
        if YEAR
            .find_iter(&line)
            .any(|m| m.as_str().parse::<i32>().unwrap_or(0) >= year)
        {
            recent_count += 1;
            recent.insert(id.clone());
        }
        unique.insert(id);
    }
    if a.target_count == 0 {
        warnings.push("Bibliography target not supplied. Coverage was not assessed.".into());
    }
    if closed {
        warnings.push("Closed corpus. Recency is advisory.".into());
    }
    if unique.len() < required {
        let msg = format!(
            "Only {} unique sources across {} claim-use rows. Expected at least {required} unique sources.",
            unique.len(),
            rows.len()
        );
        if exhaustive {
            warnings.push(msg)
        } else {
            findings.push(msg)
        }
    }
    if recent.len() < recent_required {
        let msg = format!(
            "Only {} unique recent sources since {year}. Expected at least {recent_required}.",
            recent.len()
        );
        if closed {
            warnings.push(msg)
        } else {
            findings.push(msg)
        }
    }
    Ok(json!({
        "path": a.path,
        "ok": findings.is_empty(),
        "scope": a.scope,
        "target_count": a.target_count,
        "required_candidates": required,
        "row_count": rows.len(),
        "unique_source_count": unique.len(),
        "recent_count": recent_count,
        "unique_recent_source_count": recent.len(),
        "required_recent_count": recent_required,
        "duplicated_source_uses": rows.len()-unique.len(),
        "findings": findings,
        "warnings": warnings
    }))
}
