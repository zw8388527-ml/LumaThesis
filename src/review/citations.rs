use super::{tables::*, *};
use chrono::Datelike;
use std::{collections::BTreeMap, process::Command, sync::LazyLock, thread, time::Duration};

#[derive(Args)]
pub struct Verify {
    #[arg(default_value = "paper_rewriting_output/citation_support_bank.md")]
    bank_path: PathBuf,
    #[arg(long, default_value_t = 30)]
    max_checks: usize,
    #[command(flatten)]
    client: Client,
    #[command(flatten)]
    format: Format,
}
#[derive(Args)]
pub struct VerifyZh {
    #[command(flatten)]
    dir: Directory,
    #[arg(long, default_value_t = 30)]
    max_checks: usize,
    #[command(flatten)]
    client: Client,
}
#[derive(Args)]
pub struct Audit {
    #[command(flatten)]
    dir: Directory,
    #[arg(long, default_value_t = 30)]
    max_dois: usize,
    #[arg(long, default_value_t = 60)]
    min_score: u8,
    #[arg(long, default_value_t = 0.3)]
    max_error_ratio: f64,
    #[arg(long, default_value_t = 0.5)]
    max_pending_ratio: f64,
    #[command(flatten)]
    client: Client,
}
#[derive(Args)]
struct Client {
    /// Allow sending nonlocal DOIs or citation titles to Crossref via curl.
    #[arg(long, conflicts_with = "no_api")]
    online: bool,
    /// Never contact Crossref (default).
    #[arg(long)]
    no_api: bool,
    /// Delay in seconds between requests.
    #[arg(long, default_value_t = 1.0)]
    delay: f64,
    /// Timeout per lookup, in seconds.
    #[arg(long, default_value_t = 30)]
    timeout: u32,
}
fn quote(text: &str) -> String {
    text.bytes()
        .map(|c| {
            if c.is_ascii_alphanumeric() || b"-_.~".contains(&c) {
                char::from(c).to_string()
            } else {
                format!("%{c:02X}")
            }
        })
        .collect()
}
impl Client {
    fn validate(&self) -> Result<()> {
        ensure!(
            (0.0..=3600.).contains(&self.delay) && self.timeout > 0,
            "delay must be 0..3600 and timeout positive"
        );
        Ok(())
    }
    fn lookup(&self, doi: &str, title: &str, n: &mut usize) -> Result<Vec<Value>> {
        ensure!(self.online && !self.no_api, "network disabled");
        let suffix = if doi.is_empty() {
            format!(
                "?query.bibliographic={}&rows=3",
                quote(&title.chars().take(200).collect::<String>())
            )
        } else {
            format!("/{}", quote(doi))
        };
        if *n != 0 {
            thread::sleep(Duration::from_secs_f64(self.delay));
        }
        *n += 1;
        let out = Command::new("curl")
            .args([
                "-q",
                "--silent",
                "--show-error",
                "--fail",
                "--proto",
                "=https",
                "--max-filesize",
                "4194304",
                "--max-time",
                &self.timeout.to_string(),
                "--user-agent",
                "PaperSpine-RS/0.1",
                &format!("https://api.crossref.org/works{suffix}"),
            ])
            .output()
            .context("curl unavailable")?;
        ensure!(
            out.status.success(),
            "Crossref lookup failed (curl {})",
            out.status
        );
        let mut data: Value = serde_json::from_slice(&out.stdout)?;
        ensure!(
            data["status"] == "ok" && data["message"].is_object(),
            "Unexpected Crossref response"
        );
        Ok(if doi.is_empty() {
            arr(&data["message"]["items"]).to_vec()
        } else {
            vec![data["message"].take()]
        })
    }
}

fn title_of(text: &str) -> String {
    static QUOTED: LazyLock<Regex> =
        LazyLock::new(|| re(r#"(?i)title\s*=\s*[\{"]([^{}"]+)[\}"]|["“]([^"”]{5,})["”]"#));
    static APA: LazyLock<Regex> = LazyLock::new(|| re(r"\((?:19|20)\d{2}\)\.\s*"));
    static SEP: LazyLock<Regex> = LazyLock::new(|| re(r"[.!?]\s+"));
    if let Some(c) = QUOTED.captures(text) {
        return c
            .get(1)
            .or_else(|| c.get(2))
            .unwrap()
            .as_str()
            .trim()
            .to_string();
    }
    let cleaned = URL.replace_all(text, "");
    let cleaned = DOI.replace_all(&cleaned, "");
    let cleaned = cleaned.trim_end().trim_end_matches("doi:").trim();
    let mut parts = SEP.split(cleaned);
    let title = if let Some(m) = APA.find(cleaned) {
        SEP.split(&cleaned[m.end()..]).next()
    } else {
        parts.by_ref().max_by_key(|s| s.trim().chars().count())
    };
    title
        .unwrap_or_default()
        .trim_matches(['.', ',', ' '])
        .to_string()
}
fn similarity(a: &str, b: &str) -> f64 {
    fn norm(s: &str) -> String {
        s.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .take(150)
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(512)
            .collect()
    }
    let a = norm(a);
    let b = norm(b);
    if a.is_empty() || b.is_empty() {
        return 0.;
    }
    let x = a.split_whitespace().collect::<HashSet<_>>();
    let y = b.split_whitespace().collect::<HashSet<_>>();
    let overlap = x.intersection(&y).count() as f64 / x.union(&y).count() as f64;
    (overlap + strsim::normalized_levenshtein(&a, &b)) / 2.
}
fn crossref_year(record: &Value) -> Option<i64> {
    [
        "issued",
        "published-print",
        "published-online",
        "published",
        "created",
    ]
    .iter()
    .find_map(|k| record[*k]["date-parts"][0][0].as_i64())
}
fn comparable_years(year: Option<i64>, record: &Value) -> bool {
    year.zip(crossref_year(record))
        .is_none_or(|(a, b)| a.abs_diff(b) <= 1)
}
fn status_count(entries: &[Value], status: &str) -> usize {
    entries.iter().filter(|e| e["status"] == status).count()
}

fn is_local(header: &Row, row: &Row) -> bool {
    header.iter().enumerate().any(|(i, label)| {
        let key = label.trim_matches(['*', '_', '\x60']).trim().to_lowercase();
        let value = cell(row, Some(i))
            .trim_matches(['*', '_', '\x60'])
            .trim()
            .to_lowercase();
        matches!(key.as_str(), "source" | "source channel")
            && matches!(
                value.as_str(),
                "local" | "local only" | "local_only" | "本地"
            )
    })
}

impl VerifyZh {
    pub(super) fn run(&self) -> Result<bool> {
        self.client.validate()?;
        let path = self.dir.output_dir.join("citation_support_bank.md");
        let mut findings = vec![];
        let raw = read_or_note(&path, &mut findings);
        let columns = ["reference", "citation", "bibtex", "文献", "引用"];
        let (mut header, mut rows) = table(&raw, |h| col(h, &columns).is_some());
        if header.is_empty() {
            (header, rows) = table(&raw, |_| true);
        }
        let reference = col(&header, &columns);
        let source = col(&header, &["来源渠道", "来源"]);
        let author = re(r"\p{Han}{2,4}");
        let journal = re(r"《[^》]+》");
        let year = re(r"\d{4}");
        let mut entries = Vec::new();
        let mut checked = 0;
        for row in &rows {
            let all = row.join(" ");
            let r = reference
                .and_then(|i| row.get(i))
                .map_or(all.as_str(), String::as_str);
            let (has_author, has_journal, has_year) =
                (author.is_match(r), journal.is_match(r), year.is_match(r));
            let doi = doi(r);
            let incomplete =
                r.trim().chars().count() < 20 || !has_author || !has_journal || !has_year;
            let local = is_local(&header, row)
                || matches!(
                    cell(row, source).trim().to_lowercase().as_str(),
                    "本地" | "仅本地" | "local" | "local only" | "local_only"
                );
            let (lookup, note) = if incomplete {
                (
                    "skipped",
                    "Inspect full metadata including author, journal and year.",
                )
            } else if doi.is_empty() {
                (
                    "no_doi",
                    "No DOI supplied. Check the original paper or an authoritative index.",
                )
            } else if local {
                ("local", "Local source. No lookup performed.")
            } else if !self.client.online {
                (
                    "offline",
                    "Offline diagnosis. DOI availability remains unknown.",
                )
            } else if checked >= self.max_checks {
                ("limit", "Check limit reached.")
            } else {
                match self.client.lookup(doi, "", &mut checked) {
                    Ok(records)
                        if records
                            .iter()
                            .any(|v| s(&v["DOI"]).eq_ignore_ascii_case(doi)) =>
                    {
                        (
                            "resolved",
                            "DOI resolves. Check identity and claim support against the source.",
                        )
                    }
                    Ok(_) => (
                        "unmatched",
                        "Crossref did not return a matching DOI. Check the original paper.",
                    ),
                    Err(_) => (
                        "failed",
                        "Crossref lookup failed. Identity remains unverified.",
                    ),
                }
            };
            entries.push(json!({
                "candidate_id":cell(row,Some(0)), "reference_text":r.chars().take(120).collect::<String>(),
                "status":if incomplete{"INCOMPLETE"}else{"SUSPICIOUS"},
                "has_author":has_author,"has_journal":has_journal,"has_year":has_year,
                "doi":doi,"has_doi":!doi.is_empty(),"doi_resolves":lookup=="resolved",
                "lookup":lookup,"note":note
            }));
        }
        let ok = !entries.is_empty();
        if !ok {
            findings.push("No citation rows to diagnose.".into());
        }
        let status = if ok { "WARN" } else { "FAIL" };
        self.dir.report("citation_verification_zh",json!({
            "ok":ok,"status":status,"diagnostic_status":status,"complete_verification":false,
            "scope":"format_and_doi_availability_only","total":entries.len(),"verified":0,
            "suspicious":status_count(&entries,"SUSPICIOUS"),"incomplete":status_count(&entries,"INCOMPLETE"),
            "fake":0,"checked_count":checked,"findings":findings,"entries":entries
        }))
    }
}

impl Verify {
    pub(super) fn run(&self) -> Result<bool> {
        self.client.validate()?;
        let mut findings = vec![];
        let text = read_or_note(&self.bank_path, &mut findings);
        let (h, rows) = table(&text, |h| {
            col(h, &["reference", "bibtex", "citation"]).is_some()
        });
        let id = col(&h, &["candidate id", "id"]);
        let reference = col(&h, &["reference", "bibtex", "citation"]);
        if id.is_none() || rows.is_empty() {
            findings.push("Missing Candidate ID or empty citation table".into());
        }
        let mut entries = vec![];
        let mut checked = 0;
        for row in &rows {
            let r = cell(row, reference);
            let doi = doi(r);
            let title = title_of(r);
            let year = YEAR.find(r).and_then(|m| m.as_str().parse::<i64>().ok());
            let mut entry = json!({"candidate_id":cell(row,id),"reference_text":r,"doi":doi,"status":"skipped","crossref_title":"","crossref_year":"","crossref_doi":""});
            if is_local(&h, row) {
                entry["note"] = json!("Local source");
            } else if !self.client.online {
                entry["note"] = json!("API disabled. No Crossref verification.");
            } else if checked >= self.max_checks {
                entry["note"] = json!("Check limit reached");
            } else if doi.is_empty() && title.chars().count() < 10 {
                entry["note"] = json!("Insufficient metadata");
            } else {
                match self.client.lookup(doi, &title, &mut checked) {
                    Err(err) => {
                        entry["status"] = json!("warning");
                        entry["note"] = json!(err.to_string());
                    }
                    Ok(items) => {
                        let matched = items.iter().find(|v| {
                            let book = s(&v["title"][0]);
                            !book.is_empty()
                                && !title.is_empty()
                                && similarity(&title, book) >= 0.60
                                && (!doi.is_empty() || comparable_years(year, v))
                        });
                        let mut note = if matched.is_some() {
                            "Title matched".to_string()
                        } else {
                            "No matching title and metadata".to_string()
                        };
                        entry["status"] = json!(if matched.is_some() {
                            "matched"
                        } else {
                            "unmatched"
                        });
                        if let Some(rec) = matched.or_else(|| items.first()) {
                            entry["crossref_title"] = rec["title"][0].clone();
                            entry["crossref_year"] = json!(
                                crossref_year(rec)
                                    .map(|y| y.to_string())
                                    .unwrap_or_default()
                            );
                            entry["crossref_doi"] = rec["DOI"].clone();
                            if !comparable_years(year, rec) {
                                note.push_str(". Publication year differs. Check registration and publication dates.");
                            }
                        }
                        entry["note"] = json!(note);
                    }
                }
            }
            entries.push(entry);
        }
        let matched = status_count(&entries, "matched");
        let unmatched = status_count(&entries, "unmatched");
        let skipped = entries.len() - matched - unmatched;
        if unmatched > 0 {
            findings.push(format!(
                "{unmatched} citations could not be matched in Crossref."
            ));
        }
        if matched * 2 < checked {
            findings.push(format!("Low match rate: {matched}/{checked}"));
        }
        let ok = findings.is_empty();
        if checked == 0 {
            findings.push("No citations checked. Skipped entries remain unverified.".into());
        }
        self.format.report(
            self.bank_path.parent().unwrap_or(Path::new(".")),
            "citation_verification_en",
            json!({
                "path": self.bank_path,
                "ok": ok,
                "total_candidates": entries.len(),
                "checked_count": checked,
                "matched_count": matched,
                "unmatched_count": unmatched,
                "skipped_count": skipped,
                "entries": entries,
                "findings": findings
            }),
        )
    }
}

fn classify(text: &str) -> &'static str {
    let lower = text.to_lowercase();
    let classes: &[(&str, &[&str])] = &[
        (
            "survey",
            &["survey", "review", "meta-analysis", "综述", "回顾"],
        ),
        (
            "benchmark",
            &["benchmark", "dataset", "corpus", "evaluation", "数据集"],
        ),
        (
            "critique",
            &["limitation", "robustness", "reproducib", "bias", "fairness"],
        ),
        (
            "application",
            &[
                "application",
                "real-world",
                "deployment",
                "clinical",
                "应用",
            ],
        ),
        (
            "foundational",
            &["foundation", "seminal", "classic", "theory", "theorem"],
        ),
    ];
    classes
        .iter()
        .find(|(_, words)| words.iter().any(|w| lower.contains(w)))
        .map_or("sota", |(name, _)| *name)
}
fn recency(year: &str) -> usize {
    match year
        .parse::<i32>()
        .map(|n| chrono::Utc::now().year().saturating_sub(n))
    {
        Err(_) => 30,
        Ok(..=0) => 100,
        Ok(1 | 2) => 90,
        Ok(3 | 4) => 70,
        Ok(5..=7) => 50,
        _ => 20,
    }
}
fn manual(flag: &str, note: &str, has_identifier: bool) -> bool {
    let note = note.to_lowercase();
    matches!(
        flag.to_ascii_lowercase().as_str(),
        "yes" | "verified" | "pass" | "true"
    ) && note.chars().count() >= 12
        && !["todo", "tbd", "pending", "[verify]", "unknown"]
            .iter()
            .any(|k| note.contains(k))
        && (has_identifier
            || [
                "confirmed",
                "verified",
                "accessed",
                "publisher",
                "official",
                "crossref",
                "pubmed",
                "arxiv",
                "database",
                "metadata",
                "proceedings",
                "repository",
                "website",
            ]
            .iter()
            .any(|k| note.contains(k)))
}

impl Audit {
    pub(super) fn run(&self) -> Result<bool> {
        self.client.validate()?;
        ensure!(
            (0.0..=1.0).contains(&self.max_pending_ratio)
                && (0.0..=1.0).contains(&self.max_error_ratio)
                && self.min_score <= 100,
            "ratios must be in 0..1 and score in 0..100"
        );
        let dir = &self.dir.output_dir;
        let mut failures = vec![];
        let config_path = dir.join("paper_spine_config.json");
        let config = if config_path.exists() {
            load(&config_path)?
        } else {
            json!({})
        };
        let scene = config["scene"].as_str().unwrap_or("journal");
        let text = read_or_note(&dir.join("citation_support_bank.md"), &mut failures);
        let (h, rows) = table(&text, is_citation);
        if rows.is_empty() {
            failures.push("No citation support rows found.".into());
        }
        let mut entries = vec![];
        let mut checked = 0;
        let mut score = 0;
        let mut counts = BTreeMap::new();
        for row in &rows {
            let field = |name: &str| {
                cell(
                    row,
                    h.iter().position(|c| {
                        c.trim_matches(['*', '_', '\x60'])
                            .eq_ignore_ascii_case(name)
                    }),
                )
            };
            let r = cell(row, col(&h, &["reference", "citation", "bibtex"]));
            let year = field("year");
            let channel = field("source channel");
            let note = field("verification note");
            let combined = format!("{r} {} {note}", field("source"));
            let doi = doi(&combined);
            let identifier = ARXIV
                .find(&combined)
                .or_else(|| URL.find(&combined))
                .map(|m| m.as_str())
                .unwrap_or_default();
            let recorded = manual(field("verified"), note, !identifier.is_empty());
            let kind = classify(r);
            *counts.entry(kind).or_insert(0usize) += 1;
            let mut entry = json!({
                "candidate_id": cell(row,col(&h,&["candidate id","id"])),
                "reference": r,
                "doi": doi,
                "year": year,
                "source_channel": channel,
                "manual_identifier": identifier,
                "citation_type": kind,
                "doi_resolves": false,
                "recency_score": recency(year)
            });
            let (status, points, comment) = if doi.is_empty() {
                if !recorded {
                    ("error", 0, "Missing DOI or adequate verification note")
                } else if identifier.is_empty() {
                    ("pending", 35, "No stable identifier")
                } else {
                    (
                        "pending",
                        80,
                        "Recorded check needs independent verification",
                    )
                }
            } else if !self.client.online || is_local(&h, row) {
                (
                    "pending",
                    if recorded { 80 } else { 50 },
                    "No network lookup",
                )
            } else if checked >= self.max_dois {
                ("pending", 0, "Lookup limit reached")
            } else {
                match self.client.lookup(doi, "", &mut checked) {
                    Err(err) => {
                        entry["error"] = json!(err.to_string());
                        (
                            "error",
                            0,
                            "Lookup unavailable. Retry or check the publisher.",
                        )
                    }
                    Ok(items) => {
                        let rec = &items[0];
                        let title = s(&rec["title"][0]);
                        let local = title_of(r);
                        let sim = similarity(title, &local);
                        entry["doi_resolves"] = json!(true);
                        entry["title_similarity"] = json!(sim);
                        entry["crossref_title"] = json!(title);
                        entry["api_year"] = json!(crossref_year(rec));
                        entry["year_matches"] = json!(
                            crossref_year(rec)
                                .zip(year.parse::<i64>().ok())
                                .map(|(a, b)| a == b)
                        );
                        if title.is_empty() || local.is_empty() {
                            ("pending", 50, "Incomplete title")
                        } else if sim >= 0.75 {
                            ("verified", 100, "DOI and title match")
                        } else {
                            (
                                "mismatched",
                                if sim >= 0.5 { 40 } else { 20 },
                                "Verify DOI and title manually",
                            )
                        }
                    }
                }
            };
            score += points + recency(year);
            entry["status"] = json!(status);
            entry["resolvability_score"] = json!(points);
            entry["teaching_note"] = json!(comment);
            entries.push(entry);
        }
        let n = entries.len().max(1);
        let score = score / (2 * n);
        let errors = status_count(&entries, "error");
        let pending = status_count(&entries, "pending");
        let error_ratio = errors as f64 / n as f64;
        let pending_ratio = pending as f64 / n as f64;
        if score < self.min_score as usize {
            failures.push(format!(
                "Overall score {score} below minimum {}",
                self.min_score
            ));
        }
        if error_ratio > self.max_error_ratio {
            failures.push(format!(
                "Error ratio {error_ratio:.2} exceeds maximum {}",
                self.max_error_ratio
            ));
        }
        if pending_ratio > self.max_pending_ratio {
            failures.push(format!(
                "Pending ratio {pending_ratio:.2} exceeds maximum {}",
                self.max_pending_ratio
            ));
        }
        let mut gaps = BTreeMap::new();
        for k in ["sota", "foundational", "benchmark", "survey", "application"] {
            let count = counts.get(k).copied().unwrap_or_default();
            if count * 20 < n {
                gaps.insert(k,format!("{count} of {n} references. Assess relevance to the {scene} before adding sources."));
            }
        }
        self.dir.report(
            "citation_quality_audit",
            json!({
                "output_dir": dir,
                "scene": scene,
                "verified": status_count(&entries,"verified"),
                "mismatched": status_count(&entries,"mismatched"),
                "dead": 0,
                "overall_score": score,
                "status": if failures.is_empty(){"PASS"}else{"FAIL"},
                "ok": failures.is_empty(),
                "error_count": errors,
                "pending_count": pending,
                "error_ratio": error_ratio,
                "pending_ratio": pending_ratio,
                "failures": failures,
                "gap_analysis": gaps,
                "entries": entries
            }),
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crossref_decisions() {
        assert_eq!(quote("10.5555/abc(123)def"), "10.5555%2Fabc%28123%29def");
        assert_eq!(
            title_of(
                "Smith J. A study of conversion fidelity. Journal of Examples, 2018. doi:10.1234/example.2018"
            ),
            "A study of conversion fidelity"
        );
        assert_eq!(
            crossref_year(
                &json!({"created":{"date-parts":[[2010]]},"issued":{"date-parts":[[2018]]}})
            ),
            Some(2018)
        );
        assert!(similarity("Deep Learning", "Quantum Mechanics") < 0.3);
        assert!(similarity("Deep Learning for NLP", "Deep learning for NLP") > 0.99);
        assert_eq!(
            classify("ImageNet: A Large-Scale Benchmark Dataset"),
            "benchmark"
        );
        assert_eq!(classify("Clinical applications"), "application");
    }
}
