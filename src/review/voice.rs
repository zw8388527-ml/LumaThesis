//! Check author-approved revisions against frozen evidence and manuscript files.
use super::*;
use crate::{save_json, sha, within};
use std::collections::BTreeMap;
#[derive(Args)]
pub struct Voice {
    #[command(flatten)]
    dir: Directory,
    #[arg(long)]
    request: Option<PathBuf>,
    #[arg(long)]
    profile: Option<PathBuf>,
}
// English and Chinese markers for optional language review.
const NEGATION_EN: &[&str] = &[
    "not", "no", "never", "neither", "without", "lack", "lacks", "failed", "fails",
];
const NEGATION_ZH: &[&str] = &[
    "不", "未", "无", "没有", "并非", "不能", "不足", "缺乏", "失败",
];
const CAUSAL_EN: &[&str] = &[
    "cause",
    "causes",
    "caused",
    "causal",
    "because",
    "therefore",
    "resulted in",
    "leads to",
    "led to",
    "drives",
    "driven by",
    "due to",
    "attributable to",
    "associated with",
    "correlated with",
];
const CAUSAL_ZH: &[&str] = &[
    "导致",
    "引起",
    "造成",
    "因为",
    "因此",
    "归因于",
    "驱动",
    "因果",
    "相关",
    "关联",
];
const MODAL_EN: &[&str] = &[
    "may",
    "might",
    "could",
    "can",
    "suggest",
    "suggests",
    "suggested",
    "likely",
    "unlikely",
    "possibly",
    "potentially",
    "appears",
    "seems",
    "uncertain",
    "approximately",
    "about",
    "demonstrate",
    "demonstrates",
    "prove",
    "proves",
];
const MODAL_ZH: &[&str] = &[
    "可能",
    "或许",
    "可以",
    "提示",
    "表明",
    "似乎",
    "大约",
    "约",
    "不确定",
    "潜在",
    "倾向",
    "证明",
    "证实",
    "显示",
];
const DIAGNOSTICS: &[(&str, &[&str])] = &[
    (
        "empty_framing",
        &[
            "it is worth noting that",
            "it should be noted that",
            "it is important to note that",
            "值得注意的是",
            "需要指出的是",
            "不容忽视的是",
        ],
    ),
    (
        "generic_importance",
        &[
            "plays an important role",
            "is of great significance",
            "important implications",
            "具有重要意义",
            "具有重要作用",
            "具有广阔前景",
            "产生深远影响",
        ],
    ),
    (
        "mechanical_enumeration",
        &[
            "firstly",
            "secondly",
            "thirdly",
            "in conclusion",
            "to sum up",
            "首先",
            "其次",
            "再次",
            "最后",
            "综上所述",
            "总而言之",
        ],
    ),
    (
        "writing_process_leak",
        &[
            "this section discusses",
            "the following paragraph",
            "we have reorganized",
            "this manuscript has been revised",
            "本节将讨论",
            "下文将",
            "本文重新组织",
        ],
    ),
    (
        "promotional_precision_gap",
        &[
            "groundbreaking",
            "unprecedented",
            "comprehensive solution",
            "highly robust",
            "突破性的",
            "前所未有",
            "全面解决",
            "高度稳健",
        ],
    ),
];
const STYLE_CONNECTORS_EN: &[&str] = &[
    "however",
    "therefore",
    "thus",
    "moreover",
    "furthermore",
    "additionally",
];
const STYLE_CONNECTORS_ZH: &[&str] = &["然而", "因此", "此外", "同时", "进一步", "综上"];
const FIRST_PERSON_EN: &[&str] = &["we", "our", "ours"];
const FIRST_PERSON_ZH: &[&str] = &["我们", "本文", "本研究"];
const HEDGES_EN: &[&str] = &[
    "may",
    "might",
    "could",
    "suggest",
    "likely",
    "possibly",
    "approximately",
];
const HEDGES_ZH: &[&str] = &["可能", "或许", "提示", "大约", "约", "不确定"];

type Counts = BTreeMap<String, usize>;
type Findings = Vec<Value>;
fn issue(notes: &mut Findings, code: &str, message: &str) {
    notes.push(json!({"severity":"BLOCKER","code":code,"message":message,"details":{}}));
}
fn advisory(notes: &mut Findings, code: &str, message: &str) {
    notes.push(json!({"severity":"ADVISORY","code":code,"message":message,"details":{}}));
}
fn checked(
    root: &Path,
    spec: &Value,
    label: &str,
    hard: &mut Findings,
) -> Option<(PathBuf, String)> {
    let relative = s(&spec["path"]);
    if !spec.is_object() || relative.is_empty() {
        issue(
            hard,
            "invalid_file_spec",
            &format!("{label} requires a file path"),
        );
        return None;
    }
    let path = match within(root, relative) {
        Ok(path) => path,
        Err(err) => {
            issue(
                hard,
                "unsafe_path",
                &format!("{label} is missing or outside the workspace: {err:#}"),
            );
            return None;
        }
    };
    let digest = match sha(&path) {
        Ok(digest) => digest,
        Err(err) => {
            issue(hard, "missing_file", &format!("{label}: {err}"));
            return None;
        }
    };
    let declared = s(&spec["sha256"]);
    if declared.len() != 64 || !declared.bytes().all(|b| b.is_ascii_hexdigit()) {
        issue(
            hard,
            "invalid_declared_hash",
            &format!("{label} needs a SHA-256 digest"),
        );
    } else if !digest.eq_ignore_ascii_case(declared) {
        issue(
            hard,
            "hash_mismatch",
            &format!("{label} hash does not match current bytes"),
        );
    }
    Some((path, digest))
}
fn measure(text: &str, terms: &[&str], whole_word: bool) -> Counts {
    let text = text.to_lowercase();
    let mut counts = Counts::new();
    for term in terms {
        let key = term.to_lowercase();
        if key.is_empty() {
            continue;
        }
        let count = if whole_word {
            re(&format!(r"\b{}\b", regex::escape(&key)))
                .find_iter(&text)
                .count()
        } else {
            text.matches(&key).count()
        };
        if count > 0 {
            counts.insert(term.to_string(), count);
        }
    }
    counts
}
fn sample(text: &str, language: &str, terms: &[&str]) -> BTreeMap<&'static str, Counts> {
    let mut numbers = Counts::new();
    let units = re(
        r"(?i)[+\-−]?\d+(?:[.,]\d+)?(?:e[+\-]?\d+)?(?:\s*(?:%|‰|×|°C|(?:pp|bps?|fold|x|mg|g|kg|μg|ug|ng|pg|ml|l|μl|ul|nm|μm|um|mm|cm|m|km|s|ms|min|h|hz|khz|mhz|k|pa|kpa|mol|mmol|μmol|umol)\b))?",
    );
    for m in units.find_iter(text) {
        if text[..m.start()]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
        {
            continue;
        }
        let token = m
            .as_str()
            .to_lowercase()
            .replace('−', "-")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        *numbers.entry(token).or_default() += 1;
    }
    let mut citations = Counts::new();
    for c in re(r"\\cite[a-zA-Z*]*\s*(?:\[[^\]]*\]\s*)*\{([^{}]+)\}").captures_iter(text) {
        for k in c[1].split(',').map(str::trim).filter(|t| !t.is_empty()) {
            *citations.entry(k.to_string()).or_default() += 1;
        }
    }
    for c in re(r"(?:\[|;\s*)@([\w:./\-]+)").captures_iter(text) {
        *citations.entry(c[1].to_string()).or_default() += 1;
    }
    let mut formulas = Counts::new();
    let escaped = text.replace(r"\$", "___dollar___");
    for pat in [
        r"(?s)\$\$(.+?)\$\$|\$([^$]+)\$",
        r"(?s)\\\[(.+?)\\\]|\\\((.+?)\\\)",
        r"(?s)\\begin\{(?:equation|align|gather|multline)\*?\}(.+?)\\end\{(?:equation|align|gather|multline)\*?\}",
    ] {
        for m in re(pat).captures_iter(&escaped) {
            if let Some(group) = m.get(1).or_else(|| m.get(2)) {
                let token = group
                    .as_str()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                *formulas.entry(token).or_default() += 1;
            }
        }
    }
    let mut out = BTreeMap::from([
        ("numbers_units", numbers),
        ("citations", citations),
        ("formulas", formulas),
        ("protected_terms", measure(text, terms, false)),
    ]);
    if !language.is_empty() {
        for (key, en, zh) in [
            ("negation", NEGATION_EN, NEGATION_ZH),
            ("causal_direction", CAUSAL_EN, CAUSAL_ZH),
            ("modality_uncertainty_claim_strength", MODAL_EN, MODAL_ZH),
        ] {
            out.insert(
                key,
                measure(
                    text,
                    if language == "zh" { zh } else { en },
                    language == "en",
                ),
            );
        }
    }
    out
}
fn compare(a: &str, b: &str, language: &str, terms: &[&str], hard: &mut Findings) -> Value {
    let before = sample(a, language, terms);
    let after = sample(b, language, terms);
    let mut result = json!({});
    for (key, first) in &before {
        let second = &after[key];
        let mut diff = json!({});
        for token in first.keys().chain(second.keys()) {
            let x = first.get(token).copied().unwrap_or_default();
            let y = second.get(token).copied().unwrap_or_default();
            if x != y {
                diff[token] = json!({"original":x,"revised":y});
            }
        }
        if first != second {
            hard.push(json!({"code":"semantic_invariant_drift","severity":"BLOCKER","message":format!("{key} changed during revision"),"details":diff}));
        }
        result[*key] = json!({"preserved":first==second,"differences":diff});
    }
    if language.is_empty() {
        for key in [
            "negation",
            "causal_direction",
            "modality_uncertainty_claim_strength",
        ] {
            result[key] = json!({"preserved":null,"status":"not_assessed","reason":"unsupported_or_conflicting_language"});
        }
    }
    result
}

fn features(text: &str, zh: bool) -> BTreeMap<&'static str, f64> {
    let split = re(if zh {
        r"[。！？；\n]+"
    } else {
        r"[.!?;]\s+|\n+"
    });
    let word = re(r"[A-Za-z]+");
    let lengths = split
        .split(text)
        .map(str::trim)
        .filter(|s| s.chars().count() >= if zh { 6 } else { 12 })
        .map(|s| {
            if zh {
                s.chars().filter(|c| !c.is_whitespace()).count() as f64
            } else {
                word.find_iter(s).count() as f64
            }
        })
        .collect::<Vec<_>>();
    let n = lengths.len().max(1) as f64;
    let mean = lengths.iter().sum::<f64>() / n;
    let sd = (lengths.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n).sqrt();
    let count = |en: &[&str], chinese: &[&str]| {
        measure(text, if zh { chinese } else { en }, !zh)
            .values()
            .sum::<usize>() as f64
            * 1000.
            / text.chars().count().max(1) as f64
    };
    BTreeMap::from([
        ("sentence_length_mean", mean),
        ("sentence_length_cv", if mean > 0. { sd / mean } else { 0. }),
        (
            "connector_per_1k_chars",
            count(STYLE_CONNECTORS_EN, STYLE_CONNECTORS_ZH),
        ),
        (
            "first_person_per_1k_chars",
            count(FIRST_PERSON_EN, FIRST_PERSON_ZH),
        ),
        ("hedge_per_1k_chars", count(HEDGES_EN, HEDGES_ZH)),
    ])
}
fn style(corpus: &[String], revision: &str, lang: &str) -> Value {
    if lang.is_empty() {
        return json!({"available":false,"reason":"unsupported_or_conflicting_language"});
    }
    if corpus.is_empty() {
        return json!({"available":false,"reason":"authorized_author_corpus_unavailable"});
    }
    let a = features(&corpus.join("\n\n"), lang == "zh");
    let b = features(revision, lang == "zh");
    let deltas = a
        .iter()
        .map(|(k, x)| (*k, ((x - b[k]).abs() / x.abs().max(1.)).min(5.)))
        .collect::<BTreeMap<_, _>>();
    let distance = (deltas.values().map(|d| d * d).sum::<f64>() / deltas.len() as f64).sqrt();
    json!({"available":true,"interpretation":"descriptive_distance_only_not_authorship_evidence","baseline":a,"revised":b,"normalized_components":deltas,"distance":distance})
}
pub(super) fn diagnostics(text: &str) -> Vec<Value> {
    let mut out = vec![];
    for (name, patterns) in DIAGNOSTICS {
        let mut count = 0;
        let mut hits = vec![];
        for (i, line) in text.lines().enumerate() {
            let line = line.to_lowercase();
            let found = patterns
                .iter()
                .filter(|p| line.contains(**p))
                .collect::<Vec<_>>();
            if !found.is_empty() {
                count += 1;
                if hits.len() < 12 {
                    hits.push(json!({"line":i+1,"patterns":found,"excerpt":line.chars().take(240).collect::<String>()}));
                }
            }
        }
        if count > 0 {
            out.push(json!({"code":name,"count":count,"hits":hits}));
        }
    }
    out
}

fn audit(request: &Value, original: &str, revised: &str, hard: &mut Findings) {
    let audit = &request["semantic_audit"];
    let changes = &request["changes"];
    match s(&request["mode"]) {
        "no_op" => {
            if original != revised {
                issue(hard, "invalid_no_op", "no_op requires byte-identical files");
            }
            if !changes.is_null() && changes != &json!([]) {
                issue(hard, "invalid_no_op_log", "no_op cannot contain changes");
            }
            if !matches!(
                s(&audit["audit_method"]),
                "deterministic_identity" | "independent_agent"
            ) {
                issue(hard, "invalid_audit_method", "Invalid no_op audit method");
            }
        }
        "rewrite" => {
            if original == revised {
                issue(
                    hard,
                    "rewrite_without_change",
                    "Identical files should use no_op",
                );
            }
            if arr(changes).is_empty() {
                issue(
                    hard,
                    "missing_change_log",
                    "rewrite requires an itemized change log",
                );
            }
            for (i, item) in arr(changes).iter().enumerate() {
                if [
                    "change_id",
                    "source_locator",
                    "revised_locator",
                    "reason",
                    "evidence_anchor",
                ]
                .iter()
                .any(|k| s(&item[*k]).is_empty())
                {
                    issue(
                        hard,
                        "invalid_change_log",
                        &format!("Incomplete changes[{i}]"),
                    );
                }
            }
            if audit["audit_method"] != "independent_agent"
                || audit["independent_from_rewriter"] != true
            {
                issue(
                    hard,
                    "non_independent_audit",
                    "Independent semantic audit required",
                );
            }
            if s(&audit["reviewer_id"]).is_empty()
                || s(&request["rewriter_id"]).is_empty()
                || audit["reviewer_id"] == request["rewriter_id"]
            {
                issue(
                    hard,
                    "same_rewriter_reviewer",
                    "Reviewer and rewriter require distinct IDs",
                );
            }
        }
        _ => issue(hard, "invalid_mode", "Expected rewrite or no_op"),
    }
    if !audit.is_object() {
        issue(hard, "missing_semantic_audit", "Missing semantic audit");
    } else {
        if audit["status"] != "pass" {
            issue(hard, "semantic_audit_blocked", "Semantic audit must pass");
        }
        if !s(&audit["original_sha256"]).eq_ignore_ascii_case(original)
            || !s(&audit["revised_sha256"]).eq_ignore_ascii_case(revised)
        {
            issue(
                hard,
                "stale_semantic_audit",
                "Audit hashes do not match current files",
            );
        }
        for key in [
            "unsupported_new_claims",
            "claim_strength_drift",
            "causal_direction_changes",
            "negation_changes",
            "modality_uncertainty_changes",
            "citation_meaning_changes",
        ] {
            if audit[key] != 0 {
                issue(
                    hard,
                    "semantic_audit_drift",
                    &format!("semantic_audit.{key} must equal 0"),
                );
            }
        }
    }
    let confirmation = &request["author_confirmation"];
    if confirmation["status"] != "confirmed" {
        issue(
            hard,
            "author_confirmation_missing",
            "Author confirmation required",
        );
    } else if !s(&confirmation["confirmed_sha256"]).eq_ignore_ascii_case(revised) {
        issue(
            hard,
            "stale_author_confirmation",
            "Confirmation must bind the revised file",
        );
    }
}

fn corpus(
    root: &Path,
    profile: &Value,
    hard: &mut Findings,
    notes: &mut Findings,
) -> Result<Vec<String>> {
    let sources = &profile["authorized_sources"];
    let mut data = vec![];
    match s(&profile["status"]) {
        "available" => {
            if arr(sources).is_empty() {
                issue(
                    hard,
                    "missing_author_voice_source",
                    "Available profile requires authorized_sources",
                );
            }
            for source in arr(sources) {
                if !matches!(
                    s(&source["authorization"]),
                    "author_owned" | "explicitly_authorized"
                ) {
                    issue(
                        hard,
                        "unauthorized_voice_source",
                        "Missing author source authorization",
                    );
                } else if let Some((path, _)) = checked(root, source, "authorized_sources", hard) {
                    data.push(read(&path)?);
                }
            }
        }
        "unavailable" => {
            if !sources.is_null() && sources != &json!([]) {
                issue(
                    hard,
                    "unavailable_profile_has_sources",
                    "Unavailable profile cannot contain unverified sources",
                );
            }
            if s(&profile["unavailable_reason"]).is_empty() {
                issue(
                    hard,
                    "missing_profile_reason",
                    "Explain why the author profile is unavailable",
                );
            }
            advisory(
                notes,
                "voice_baseline_unavailable",
                "No authorized author corpus available",
            );
        }
        _ => issue(
            hard,
            "invalid_profile_status",
            "Expected available or unavailable",
        ),
    }
    Ok(data)
}

impl Voice {
    pub(super) fn legacy(dir: Directory) -> Self {
        Self {
            dir,
            request: None,
            profile: None,
        }
    }
    pub(super) fn run(self) -> Result<bool> {
        let root = &self.dir.output_dir;
        let mut hard = vec![];
        let mut notes = vec![];
        let mut errors = vec![];
        let request = load_or_note(
            &self
                .request
                .unwrap_or_else(|| root.join("author_voice_revision.json")),
            &mut errors,
        );
        let profile = load_or_note(
            &self
                .profile
                .unwrap_or_else(|| root.join("author_voice_profile.json")),
            &mut errors,
        );
        for err in errors {
            issue(&mut hard, "invalid_receipt", &err);
        }
        let contract = "quilltrace.author-voice-restoration";
        for (data, name) in [
            (&request, contract),
            (&profile, "quilltrace.author-voice-profile"),
        ] {
            if !crate::compat::marker(&data["contract"], name) || data["schema_version"] != "1.0" {
                issue(
                    &mut hard,
                    "contract_version",
                    &format!("Expected {name} version 1.0"),
                );
            }
        }
        let declared = s(request
            .get("output_language")
            .unwrap_or(&profile["output_language"]));
        let tag = declared.to_ascii_lowercase();
        let mut lang = if re(r"^(en|zh)(?:-[a-z0-9]{1,8})*$").is_match(&tag) {
            &tag[..2]
        } else {
            ""
        };
        if profile["output_language"].is_string()
            && !s(&profile["output_language"]).eq_ignore_ascii_case(&tag)
        {
            issue(
                &mut hard,
                "language_declaration_mismatch",
                "Profile and revision disagree about language",
            );
            lang = "";
        }
        if lang.is_empty() {
            issue(
                &mut hard,
                "unsupported_language_assessment",
                "Only English and Chinese marker assessments are available",
            );
        }
        let original = checked(root, &request["original"], "original", &mut hard);
        let revised = checked(root, &request["revised"], "revised", &mut hard);
        let hash_a = original
            .as_ref()
            .map(|(_, h)| h.as_str())
            .unwrap_or_default();
        let hash_b = revised
            .as_ref()
            .map(|(_, h)| h.as_str())
            .unwrap_or_default();
        audit(&request, hash_a, hash_b, &mut hard);
        let mut auth = vec![];
        if arr(&request["authority_files"]).is_empty() {
            issue(
                &mut hard,
                "missing_authority_snapshot",
                "Provide at least one frozen evidence file",
            );
        }
        for item in arr(&request["authority_files"]) {
            if s(&item["purpose"]).is_empty() {
                issue(
                    &mut hard,
                    "invalid_authority",
                    "Missing evidence file purpose",
                );
            }
            if let Some((_, digest)) = checked(root, item, "authority_files", &mut hard) {
                auth.push(json!({"purpose":item["purpose"],"path":item["path"],"sha256":digest}));
            }
        }
        let corpus = corpus(root, &profile, &mut hard, &mut notes)?;
        let mut stats = json!({"available":false});
        let mut patterns = vec![];
        let mut invariants = json!({});
        let mut assessment = "not_assessed";
        if let (Some((a, _)), Some((b, _))) = (&original, &revised) {
            let terms = arr(&profile["protected_terms"])
                .iter()
                .chain(arr(&request["protected_terms"]))
                .map(s)
                .collect::<Vec<_>>();
            let after = read(b)?;
            invariants = compare(&read(a)?, &after, lang, &terms, &mut hard);
            stats = style(&corpus, &after, lang);
            if !lang.is_empty() {
                assessment = "assessed_with_heuristics";
                patterns = diagnostics(&after);
                if !patterns.is_empty() {
                    advisory(
                        &mut notes,
                        "template_pattern_diagnostics",
                        "Review these phrases in context. Pattern matches do not establish authorship.",
                    );
                }
            }
        }
        let out = json!({
            "ok": hard.is_empty(),
            "status": if hard.is_empty(){"PASS"}else{"BLOCKED"},
            "contract": contract,
            "schema_version": "1.0",
            "mode": request["mode"],
            "output_language": declared,
            "assessment_language": lang,
            "language_assessment": assessment,
            "original_path": request["original"]["path"],
            "revised_path": request["revised"]["path"],
            "original_sha256": hash_a,
            "revised_sha256": hash_b,
            "hard_findings": hard,
            "advisory_findings": notes,
            "diagnostics": patterns,
            "invariants": invariants,
            "style_deviation": stats,
            "authority_files": auth,
            "author_confirmation": request["author_confirmation"]["status"].as_str().unwrap_or("pending"),
            "semantic_audit": request["semantic_audit"]["status"].as_str().unwrap_or("missing")
        });
        if self.dir.format.write {
            save_json(&root.join("author_voice_receipt.json"), &out)?;
        }
        self.dir.report("author_voice_report", out)
    }
}
