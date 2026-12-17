//! Compatibility checks for the earlier Markdown workflow.
use super::{tables::*, *};
use std::sync::LazyLock;
struct Section {
    name: &'static str,
    headings: &'static [&'static str],
    fields: &'static [(&'static str, &'static [&'static str])],
}
// Accepted heading and field aliases from the upstream templates.
const SECTIONS: &[Section] = &[
    Section {
        name: "Core Contribution",
        headings: &["core contribution"],
        fields: &[
            (
                "main statement",
                &[
                    "main contribution statement",
                    "main statement",
                    "main contribution",
                    "contribution statement",
                ],
            ),
            (
                "contribution type",
                &["contribution type", "type of contribution"],
            ),
            (
                "reviewer payoff",
                &["reviewer payoff", "one-sentence reviewer payoff", "payoff"],
            ),
        ],
    },
    Section {
        name: "Why This Contribution Is Needed",
        headings: &[
            "why this contribution is needed",
            "why this contribution",
            "why needed",
            "why this is needed",
        ],
        fields: &[
            ("field problem", &["field problem"]),
            ("specific gap", &["specific gap", "gap"]),
            ("concrete challenge", &["concrete challenge", "challenge"]),
            (
                "why prior work leaves it unresolved",
                &["prior work", "unresolved", "why prior"],
            ),
        ],
    },
    Section {
        name: "How This Paper Responds",
        headings: &[
            "how this paper responds",
            "how the paper responds",
            "how this responds",
            "paper responds",
        ],
        fields: &[
            (
                "design response",
                &["design response", "response", "core idea"],
            ),
            ("evidence required", &["evidence required"]),
            ("evidence available", &["evidence available"]),
            (
                "evidence missing",
                &["evidence missing", "missing evidence"],
            ),
        ],
    },
    Section {
        name: "Claim Boundary",
        headings: &["claim boundary", "claim boundaries", "boundary"],
        fields: &[
            (
                "strong claims allowed",
                &["strong claims allowed", "strong claims", "claims allowed"],
            ),
            (
                "claims to soften or avoid",
                &["soften", "avoid", "claims to soften"],
            ),
            ("novelty risk", &["novelty risk", "novelty"]),
            ("significance risk", &["significance risk", "significance"]),
        ],
    },
];
const REQUIRED_CRITERIA: &[&str] = &[
    "novelty",
    "significance",
    "technical soundness",
    "evidence sufficiency",
    "clarity",
    "venue fit",
];
const MATRIX_REQUIRED_COLS: &[&str] = &[
    "comment id",
    "reviewer",
    "original comment",
    "issue type",
    "required action",
    "manuscript change",
    "evidence",
    "response draft",
    "status",
];
const CONNECTORS_ZH: &[&str] = &[
    "首先",
    "其次",
    "再次",
    "最后",
    "综上所述",
    "总而言之",
    "此外",
    "另外",
    "值得注意的是",
    "需要指出的是",
    "因此",
    "与此同时",
];
const CONNECTORS_EN: &[&str] = &[
    "firstly",
    "secondly",
    "thirdly",
    "finally",
    "in conclusion",
    "to sum up",
    "furthermore",
    "moreover",
    "additionally",
    "it is worth noting",
    "therefore",
];

fn normalized(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
fn section(text: &str, terms: &[&str], level: Option<usize>) -> Option<String> {
    static HEADING: LazyLock<Regex> = LazyLock::new(|| re(r"^\s{0,3}(#{1,6})\s+(.+)$"));
    let mut start = None;
    let mut body = String::new();
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("\x60\x60\x60") || line.trim_start().starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        if let Some(captures) = HEADING.captures(line) {
            let depth = captures[1].len();
            if start.is_some_and(|n| depth <= n) {
                break;
            }
            let heading = normalized(&captures[2]);
            if start.is_none()
                && level.is_none_or(|n| n == depth)
                && terms.iter().any(|term| heading.contains(term))
            {
                start = Some(depth);
                continue;
            }
        }
        if start.is_some() {
            body.push_str(line);
            body.push('\n');
        }
    }
    start.map(|_| body)
}
fn placeholder(value: &str, min: usize) -> bool {
    static PLACEHOLDER: LazyLock<Regex> = LazyLock::new(|| {
        re(
            r"(?i)^(?:(?:todo|tbd|fixme|xxx|n/?a)\b|(?:-+|\.{3,}|<[^>]*>|\[[^\]]*\]|（?待填）?|待定|无)$)",
        )
    });
    let clean = value.replace(['\x60', '*', '_', '~'], "");
    let content = clean.trim();
    content.chars().count() < min || PLACEHOLDER.is_match(content)
}

pub(super) fn contribution(dir: &Path) -> Value {
    let path = dir.join("confirmed_contribution.md");
    let mut findings = vec![];
    let text = read_or_note(&path, &mut findings);
    let exists = path.is_file();
    let mut found = vec![];
    let mut missing = vec![];
    for spec in SECTIONS {
        let name = spec.name;
        let Some(body) = section(&text, spec.headings, Some(2)) else {
            missing.push(name);
            if exists {
                findings.push(format!(
                    "Required section '{name}' (## heading) is missing."
                ));
            }
            continue;
        };
        found.push(name);
        let (header, rows) = table(&body, |_| true);
        let fields = std::iter::once(&header)
            .chain(&rows)
            .filter(|row| row.len() >= 2)
            .map(|row| (normalized(&row[0]), row[1..].join(" ")))
            .filter(|(label, _)| !matches!(label.as_str(), "" | "field" | "字段"))
            .collect::<Vec<_>>();
        if fields.is_empty() {
            findings.push(format!(
                "Section '{name}' needs a completed Field and Content table."
            ));
            continue;
        }
        for (field, aliases) in spec.fields {
            let matched = fields
                .iter()
                .find(|(key, _)| aliases.iter().any(|a| key.contains(a)));
            let minimum = if *field == "contribution type" { 4 } else { 12 };
            match matched {
                None => findings.push(format!(
                    "Section '{name}' is missing the required '{field}' row."
                )),
                Some((_, value)) if placeholder(value, minimum) => findings.push(format!(
                    "Section '{name}' field '{field}' is empty or a placeholder."
                )),
                _ => {}
            }
        }
    }
    json!({
        "path":path,"ok":findings.is_empty(),"exists":exists,
        "sections_found":found,"missing_sections":missing,"findings":findings
    })
}

fn scoped_no_objections(body: &str) -> Option<String> {
    let scope =
        re(r"(?im)^\s*(?:[-*]\s*)?(?:review(?:ed)? scope|审阅范围|审查范围)\s*[:：]\s*(.+)$")
            .captures(body)
            .map(|m| m[1].trim().to_owned())
            .or_else(|| section(body, &["review scope"], None).map(|v| v.trim().to_owned()))?;
    let locator = re(
        r"(?i)[\w./\\-]+\.(?:tex|md|pdf|docx|bib|csv|json)\b|\b(?:section|figure|table|appendix)\s+[A-Z0-9]+\b|第[一二三四五六七八九十\d]+[章节]|[图表]\s*\d+",
    );
    let outcome = re(
        r"(?im)^\s*(?:[-*]\s*)?(?:outcome\s*:\s*)?(?:no (?:genuine )?objections(?: found| identified)?|zero (?:genuine )?objections|未发现(?:真实)?异议|无(?:真实)?异议)(?:[.。;；]|\s+(?:within|after|in|for)\b|\s*$)",
    );
    (locator.is_match(&scope) && outcome.is_match(body)).then_some(scope)
}

pub(super) fn reviewer(dir: &Path) -> Value {
    let path = dir.join("reviewer_audit.md");
    let mut findings = vec![];
    let text = read_or_note(&path, &mut findings);
    let value = section(&text, &["reviewer value map"], None).unwrap_or_default();
    let (_, criteria) = table(&value, |_| true);
    let (found, missing): (Vec<_>, Vec<_>) = REQUIRED_CRITERIA.iter().copied().partition(|name| {
        criteria
            .iter()
            .any(|row| normalized(cell(row, Some(0))).contains(name))
    });
    if !missing.is_empty() {
        findings.push(format!(
            "Reviewer Value Map is missing required criterion rows: {}.",
            missing.join(", ")
        ));
    }
    let objections = section(&text, &["reviewer objection register"], None);
    let body = objections.as_deref().unwrap_or_default();
    let (h, rows) = table(body, |_| true);
    let mut scope = None;
    let before = findings.len();
    if objections.is_none() {
        findings.push("Missing 'Reviewer Objection Register' section.".into());
    } else if rows.is_empty() {
        scope = scoped_no_objections(body);
        if scope.is_none() {
            findings.push("Reviewer Objection Register has no objection rows. Record an explicit review scope and outcome.".into());
        }
    } else {
        let severity = col(&h, &["severity"]);
        let fix = col(&h, &["preemptive", "fix"]);
        if severity.is_none() {
            findings.push("Reviewer Objection Register needs a Severity column.".into());
        }
        if fix.is_none() {
            findings.push("Reviewer Objection Register needs a Preemptive fix column.".into());
        }
        if !rows
            .iter()
            .any(|r| !cell(r, severity).is_empty() && !cell(r, fix).is_empty())
        {
            findings.push("A complete objection needs both Severity and Preemptive fix.".into());
        }
    }
    let objections_ok = before == findings.len();
    let editorial = section(&text, &["editorial fit map"], None)
        .is_some_and(|v| v.chars().any(char::is_alphanumeric));
    if !editorial {
        findings.push("Missing or empty Editorial Fit Map.".into());
    }
    json!({
        "path":path,"ok":findings.is_empty(),"value_map_ok":missing.is_empty(),
        "objection_register_ok":objections_ok,"editorial_fit_ok":editorial,"found_criteria":found,
        "missing_criteria":missing,"objection_row_count":rows.len(),"zero_objections_declared":scope.is_some(),
        "review_scope":scope.unwrap_or_default(),"check_kind":"document_structure_only_not_independent_review",
        "findings":findings
    })
}

// Normalize "Reviewer 2 - Comment 8" and "R2.C8" to the same key.
// Compare whole IDs: C1 must not accidentally be covered by C10 or R2.C1.
fn comment_ids(text: &str) -> Vec<String> {
    static ID: LazyLock<Regex> = LazyLock::new(|| {
        re(r"(?i)\b(?:(?:R(\d+)\.C|Reviewer\s*(\d+)\s*[-:]\s*Comment\s*|Comment\s*|C)(\d+))\b")
    });
    let mut seen = HashSet::new();
    ID.captures_iter(text)
        .filter_map(|m| {
            let id = if let Some(v) = m.get(1).or_else(|| m.get(2)) {
                format!("R{}.C{}", v.as_str(), &m[3])
            } else {
                format!("C{}", &m[3])
            };
            seen.insert(id.clone()).then_some(id)
        })
        .collect()
}
fn check_matrix(text: &str, errors: &mut Vec<String>) -> Vec<String> {
    let (h, rows) = table(text, |_| true);
    if h.is_empty() {
        errors.push("response_matrix.md has no parseable table.".into());
        return vec![];
    }
    if rows.is_empty() {
        errors.push("response_matrix.md has no data rows.".into());
    }
    for name in MATRIX_REQUIRED_COLS {
        if col(&h, &[name]).is_none() {
            errors.push(format!(
                "response_matrix.md missing required column: {name}"
            ));
        }
    }
    let id = col(&h, &["comment id"]);
    let response = col(&h, &["response draft", "response"]);
    let status = col(&h, &["status"]);
    let mut ids = vec![];
    for (idx, row) in rows.iter().enumerate() {
        let label = format!("response_matrix.md row {}", idx + 1);
        let row_ids = comment_ids(cell(row, id));
        if row_ids.is_empty() {
            errors.push(format!("{label}: missing Comment ID."));
        }
        ids.extend(row_ids);
        if !cell(row, response).chars().any(char::is_alphanumeric) {
            errors.push(format!("{label}: empty Response Draft cell."));
        }
        let state = cell(row, status)
            .to_ascii_lowercase()
            .replace(['*', '_', '\x60'], "");
        match state.trim() {
            "" => errors.push(format!("{label}: empty Status cell.")),
            "draft" | "final" | "needs-author" => {}
            other => errors.push(format!(
                "{label}: invalid Status '{other}' (expected draft, final or needs-author)."
            )),
        }
    }
    ids
}
pub(super) fn respond(dir: &Path) -> Value {
    let mut findings = vec![];
    let mut warnings = vec![];
    let mut placeholders = vec![];
    let mut missing_comments = vec![];
    let extracted = read_or_note(&dir.join("reviewer_comments_extracted.md"), &mut findings);
    let matrix = read_or_note(&dir.join("response_matrix.md"), &mut findings);
    let letter = read_or_note(&dir.join("response_letter.md"), &mut findings);
    let log = read_or_note(&dir.join("revision_change_log.md"), &mut findings);
    let ids = comment_ids(&extracted);
    if ids.is_empty() {
        findings.push("No comment IDs found in reviewer_comments_extracted.md.".into());
    }
    let words = re("[A-Za-z]+").find_iter(&letter).count();
    let chars = letter.chars().filter(|v| ('一'..='鿿').contains(v)).count();
    if words < 150 && chars < 300 {
        findings.push(format!("response_letter.md is too short: {words} words, {chars} Chinese chars. Minimum 150 words or 300 Chinese chars."));
    }
    let matrix_ids = check_matrix(&matrix, &mut findings);
    let letter_ids = comment_ids(&letter);
    for (file, seen) in [
        ("response_matrix.md", matrix_ids),
        ("response_letter.md", letter_ids),
    ] {
        let set = seen.into_iter().collect::<HashSet<_>>();
        let missing = ids
            .iter()
            .filter(|id| !set.contains(*id))
            .cloned()
            .collect::<Vec<_>>();
        if !missing.is_empty() {
            findings.push(format!(
                "Comments missing from {file}: {}",
                missing.join(", ")
            ));
        }
        for id in missing {
            if !missing_comments.contains(&id) {
                missing_comments.push(id);
            }
        }
    }
    let marker = re(r"(?i)\[(?:NEEDS USER DATA|AUTHOR CONFIRMATION REQUIRED):.*?\]");
    let files = [
        ("response_matrix.md", &matrix),
        ("response_letter.md", &letter),
        ("revision_change_log.md", &log),
    ];
    for (file, text) in files {
        for forbidden in ["TODO", "TBD", "[[", "]]"] {
            if text.contains(forbidden) {
                findings.push(format!("{file} contains forbidden marker {forbidden}"));
            }
        }
        let mut count = 0;
        for m in marker.find_iter(text) {
            count += 1;
            let example = m.as_str();
            if !placeholders.contains(&example) {
                placeholders.push(example);
            }
        }
        if count > 0 {
            warnings.push(format!(
                "{file} has {count} placeholder(s) needing user data."
            ));
        }
    }
    let revised = dir.join("revised_manuscript.md");
    if !read(&revised).is_ok_and(|v| !v.trim().is_empty())
        && !files
            .iter()
            .any(|(_, v)| v.to_lowercase().contains("main.tex"))
    {
        findings.push("Revised manuscript missing. Provide revised_manuscript.md or document the applied revisions to final_paper/main.tex.".into());
    }
    json!({
        "path":dir,"ok":findings.is_empty(),"comment_count":ids.len(),"findings":findings,
        "warnings":warnings,"missing_comments":missing_comments,"placeholders":placeholders
    })
}

pub(super) fn humanize(d: Directory) -> Result<bool> {
    let dir = &d.output_dir;
    if dir.join("author_voice_revision.json").is_file()
        || dir.join("author_voice_profile.json").is_file()
    {
        if d.format.write {
            crate::save(
                &dir.join("humanize_report.md"),
                "# Compatibility Redirect\n\nSee author_voice_report.md for the revision audit.\n",
            )?;
        }
        return voice::Voice::legacy(d).run();
    }
    let path = dir.join("humanize_matrix.md");
    let mut errors = vec![];
    let mut advice = vec![];
    let body = read_or_note(&path, &mut errors);
    let (header, rows) = table(&body, |_| true);
    if !path.is_file() {
        errors =
            vec!["humanize_matrix.md not found. Consider the author-voice-check workflow.".into()];
    } else if header.is_empty() {
        errors.push("humanize_matrix.md has no parseable table.".into());
    } else if rows.is_empty() {
        errors.push("humanize_matrix.md has a header but no data rows.".into());
    }
    let folder = dir.join("final_paper");
    let mut manuscript = String::new();
    if folder.is_dir() {
        let mut paths = fs::read_dir(folder)?.collect::<std::io::Result<Vec<_>>>()?;
        paths.sort_by_key(|p| p.file_name());
        for entry in paths {
            if entry.file_type()?.is_file() && entry.path().extension().is_some_and(|e| e == "tex")
            {
                manuscript.push_str(&read(&entry.path())?);
                manuscript.push('\n');
            }
        }
    }
    let config = crate::config(dir).unwrap_or_default();
    let lang = s(&config["output_language"]).to_lowercase();
    let connectors = if lang.starts_with("zh") {
        CONNECTORS_ZH
    } else {
        CONNECTORS_EN
    };
    let lower = manuscript.to_lowercase();
    let count = connectors
        .iter()
        .map(|c| lower.matches(c).count())
        .sum::<usize>();
    let paragraphs = re(r"\n\s*\n+")
        .split(&manuscript)
        .filter(|p| p.trim().chars().count() > 50)
        .count();
    let coverage = (rows.len() as f64 / paragraphs.max(1) as f64).min(1.);
    let density = count as f64 * 1000. / manuscript.chars().count().max(1) as f64;
    if errors.is_empty() {
        advice.push("These measurements describe the text. They cannot establish authorship or determine readiness.".to_owned());
        if paragraphs != 0 && coverage < 0.5 {
            advice.push(format!(
                "Coverage advisory: matrix addresses {:.0}% of long paragraphs.",
                100. * coverage
            ));
        }
        let fields = rows
            .iter()
            .map(|row| row.join(" ").to_lowercase())
            .collect::<Vec<_>>()
            .join(" ");
        let missing = [
            "sentence structure",
            "paragraph similarity",
            "information density",
            "connector frequency",
            "term-context matching",
        ]
        .into_iter()
        .filter(|term| !fields.contains(*term))
        .collect::<Vec<_>>();
        if !missing.is_empty() {
            advice.push(format!(
                "Legacy diagnostic dimensions not covered: {}",
                missing.join(", ")
            ));
        }
        let diagnostics = voice::diagnostics(&manuscript);
        if !diagnostics.is_empty() {
            advice.push(format!(
                "Review {} groups of template patterns in context.",
                diagnostics.len()
            ));
        }
    }
    let round = |v: f64| (v * 1000.).round() / 1000.;
    d.report("humanize_report",json!({
        "path":path,"ok":errors.is_empty(),"authority":"diagnostic_only","readiness_authority":false,
        "humanize_tier":"compatibility","matrix_rows":rows.len(),"manuscript_paragraphs":paragraphs,
        "coverage_ratio":round(coverage),"sentence_length_stddev":0.0,"connector_density":round(density),
        "dimension_results":{},"findings":if errors.is_empty(){&advice}else{&errors},
        "required_findings":errors,"advisory_findings":advice,"thresholds":{},"threshold_warnings":[]
    }))
}
