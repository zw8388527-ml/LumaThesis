//! Structural review gates for PaperSpine artifacts.
//! A pass indicates internal consistency, never independent scientific review.
use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand};
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

mod citations;
mod figures;
mod ledger;
mod legacy;
mod tables;
mod voice;

#[derive(Subcommand)]
pub enum Commands {
    /// Map Results units to claims and evidence in results_validation.md.
    #[command(alias = "results_validation_check")]
    ResultsValidationCheck(Directory),
    /// Validate figure requests, reference plans and final manuscript bindings.
    #[command(alias = "figure_story_check")]
    FigureStoryCheck(Phased),
    /// Check figure reference plans, hashes and independent review receipts.
    #[command(alias = "figure_reference_check")]
    FigureReferenceCheck(Phased),
    /// Count unique candidate references and inspect claim-support rows.
    #[command(alias = "citation_bank_check")]
    CitationBankCheck(Bank),
    /// Match reference metadata against Crossref (requires --online to send queries).
    #[command(alias = "citation_verification_en")]
    CitationVerificationEn(citations::Verify),
    /// Diagnose Chinese citation format and optionally DOI availability.
    #[command(alias = "citation_verification_zh")]
    CitationVerificationZh(citations::VerifyZh),
    /// Audit citation quality, manual evidence and reference coverage.
    #[command(alias = "citation_quality_audit")]
    CitationQualityAudit(citations::Audit),
    /// Check provenance, protected terms and approval of manuscript revisions.
    #[command(alias = "author_voice_check")]
    AuthorVoiceCheck(voice::Voice),
    /// Require all four sections and concrete decisions in confirmed_contribution.md.
    #[command(alias = "contribution_check")]
    ContributionCheck(Directory),
    /// Inspect the six criteria, objections and venue fit in reviewer_audit.md.
    #[command(alias = "reviewer_audit_check")]
    ReviewerAuditCheck(Directory),
    /// Compare the response matrix, letter and change log with reviewer comments.
    #[command(alias = "respond_check")]
    RespondCheck {
        #[arg(default_value = "paper_rewriting_output/review_response")]
        output_dir: PathBuf,
        #[command(flatten)]
        format: Format,
    },
    /// Check evidence links, claim boundaries and verification states.
    #[command(alias = "scientific_evidence_check")]
    ScientificEvidenceCheck(Phased),
    /// Validate declared values and reasons in submission_metadata.json.
    #[command(alias = "metadata_readiness_check")]
    MetadataReadinessCheck(Directory),
    /// Inspect legacy humanize_matrix.md or validate author voice receipts.
    #[command(alias = "humanize_check")]
    HumanizeCheck(Directory),
}

#[derive(Args)]
pub struct Format {
    #[arg(long)]
    json: bool,
    #[arg(long)]
    markdown: bool,
    /// Save a Markdown report next to the checked artifacts.
    #[arg(long)]
    write: bool,
}
#[derive(Args)]
pub struct Directory {
    #[arg(default_value = "paper_rewriting_output")]
    output_dir: PathBuf,
    #[command(flatten)]
    format: Format,
}
#[derive(Args)]
pub struct Phased {
    #[command(flatten)]
    dir: Directory,
    #[arg(long,default_value="planning",value_parser=["planning","final"])]
    phase: String,
}
#[derive(Args)]
pub struct Bank {
    #[arg(default_value = "paper_rewriting_output/citation_support_bank.md")]
    path: PathBuf,
    #[arg(long, default_value_t = 0)]
    target_count: usize,
    #[arg(long, default_value_t = 1)]
    multiplier: usize,
    #[arg(long, default_value_t = 3)]
    recent_years: u16,
    #[arg(long, default_value_t = 0.0)]
    recent_ratio: f64,
    #[arg(long,default_value="open_literature",value_parser=["open_literature","closed_corpus"])]
    scope: String,
    #[command(flatten)]
    format: Format,
}

impl Commands {
    pub fn run(self) -> Result<bool> {
        match self {
            Self::ResultsValidationCheck(d) => {
                d.report("results_validation_check", tables::results(&d.output_dir))
            }
            Self::FigureStoryCheck(a) => a.dir.report(
                "figure_story_check",
                figures::check(&a.dir.output_dir, &a.phase, true),
            ),
            Self::FigureReferenceCheck(a) => a.dir.report(
                "figure_reference_check",
                figures::check(&a.dir.output_dir, &a.phase, false),
            ),
            Self::CitationBankCheck(a) => a.format.report(
                a.path.parent().unwrap_or(Path::new(".")),
                "citation_bank_check",
                tables::bank(&a)?,
            ),
            Self::CitationVerificationEn(a) => a.run(),
            Self::CitationVerificationZh(a) => a.run(),
            Self::CitationQualityAudit(a) => a.run(),
            Self::AuthorVoiceCheck(a) => a.run(),
            Self::ContributionCheck(d) => {
                d.report("contribution_check", legacy::contribution(&d.output_dir))
            }
            Self::ReviewerAuditCheck(d) => {
                d.report("reviewer_audit_check", legacy::reviewer(&d.output_dir))
            }
            Self::RespondCheck { output_dir, format } => {
                format.report(&output_dir, "respond_check", legacy::respond(&output_dir))
            }
            Self::ScientificEvidenceCheck(a) => a.dir.report(
                "scientific_evidence_check",
                ledger::evidence(&a.dir.output_dir, &a.phase),
            ),
            Self::MetadataReadinessCheck(d) => {
                d.report("metadata_readiness_check", ledger::metadata(&d.output_dir))
            }
            Self::HumanizeCheck(d) => legacy::humanize(d),
        }
    }
}

impl Directory {
    fn report(&self, name: &str, data: Value) -> Result<bool> {
        self.format.report(&self.output_dir, name, data)
    }
}
fn title(s: &str) -> String {
    s.split('_')
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|first| first.to_uppercase().to_string() + c.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn inline(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('|', "\\|")
}
fn summarize_entry(item: &Value) -> String {
    if let Some(text) = item.as_str() {
        return inline(text);
    }
    if let Some(message) = item["message"].as_str() {
        return format!("**{}** {}", s(&item["code"]), inline(message));
    }
    if let Some(path) = item["path"].as_str() {
        return format!("{} ({})", inline(path), inline(s(&item["purpose"])));
    }
    if item["hits"].is_array() {
        let locations = arr(&item["hits"])
            .iter()
            .map(|h| h["line"].to_string())
            .collect::<Vec<_>>();
        return format!(
            "{} in {} line(s). See lines {}.",
            title(s(&item["code"])),
            item["count"],
            locations.join(", ")
        );
    }
    item.to_string()
}
fn citation_rows(md: &mut String, items: &[Value]) {
    md.push_str("| Candidate | Status | DOI | Notes |\n|---|---|---|---|\n");
    for item in items {
        let mut note = inline(s(item.get("note").unwrap_or(&item["teaching_note"])));
        if item["year_matches"] == false {
            note.push_str(". Check the publication year.");
        }
        if !s(&item["crossref_title"]).is_empty() {
            note.push_str(&format!(
                " Crossref reported “{}”.",
                inline(s(&item["crossref_title"]))
            ));
        }
        md.push_str(&format!(
            "| {} | {} | {} | {} |\n",
            inline(s(&item["candidate_id"])),
            s(&item["status"]),
            inline(s(&item["doi"])),
            note
        ));
    }
}

fn markdown(name: &str, data: &Value) -> Result<String> {
    let status =
        data["status"]
            .as_str()
            .unwrap_or(if data["ok"] == true { "PASS" } else { "FAIL" });
    let fields = data.as_object().context("internal report schema")?;
    let mut md = format!("# {}\n\n- Status: {status}\n", title(name));
    for (field, value) in fields {
        if matches!(field.as_str(), "status" | "ok") || value.is_array() || value.is_object() {
            continue;
        }
        let label = match field.as_str() {
            "mapped_rows" => "Rows mapping a claim to evidence".into(),
            "row_count" => "Data rows".into(),
            _ => title(field),
        };
        let text = value
            .as_str()
            .map(inline)
            .unwrap_or_else(|| value.to_string());
        md.push_str(&format!("- {label}: {text}\n"));
    }
    if name == "citation_quality_audit" {
        md.push_str("\n## Citation Strategy Principles\n\nCheck source identity, topical relevance and support for each claim separately. A pending source still needs verification.\n");
    }
    if name == "citation_verification_zh" {
        md.push_str("\nA completed diagnostic only examines format and DOI availability. Compare each source and claim with the original paper. SUSPICIOUS means verification is pending.\n");
    }
    if name == "author_voice_report" {
        md.push_str("\nStyle measurements are descriptive. They cannot establish authorship.\n");
    }
    for (field, value) in fields {
        if let Some(items) = value.as_array() {
            if field == "findings" && name == "humanize_report" {
                continue;
            }
            md.push_str(&format!("\n## {}\n\n", title(field)));
            if items.is_empty() {
                md.push_str("- None\n");
                continue;
            }
            if field == "entries" {
                citation_rows(&mut md, items);
                continue;
            }
            for item in items {
                md.push_str(&format!("- {}\n", summarize_entry(item)));
            }
        } else if let Some(details) = value.as_object() {
            if details.is_empty() {
                continue;
            }
            md.push_str(&format!("\n## {}\n\n", title(field)));
            for (key, v) in details {
                let summary = if field == "invariants" {
                    match v["preserved"].as_bool() {
                        Some(true) => "preserved".to_owned(),
                        Some(false) => "changed".to_owned(),
                        None => "not assessed".to_owned(),
                    }
                } else if let Some(t) = v.as_str() {
                    inline(t)
                } else if v.is_object() {
                    continue;
                } else {
                    v.to_string()
                };
                md.push_str(&format!("- {}: {summary}\n", title(key)));
            }
        }
    }
    Ok(md)
}

impl Format {
    fn report(&self, dir: &Path, name: &str, data: Value) -> Result<bool> {
        let ok = data["ok"] == true;
        if self.json {
            println!("{}", serde_json::to_string_pretty(&data)?);
        }
        if self.write || self.markdown || !self.json {
            let md = markdown(name, &data)?;
            if self.write {
                crate::save(&dir.join(format!("{name}.md")), &md)?;
            }
            if self.markdown || !self.json {
                print!("{md}");
            }
        }
        Ok(ok)
    }
}
fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("static regex")
}
fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_default().trim()
}
fn arr(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn blank(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(t) => t.trim().is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        _ => false,
    }
}
fn read(path: &Path) -> Result<String> {
    let data = fs::read(path)
        .with_context(|| format!("{} does not exist or is unreadable", path.display()))?;
    let text = String::from_utf8(data)
        .unwrap_or_else(|e| encoding_rs::GB18030.decode(e.as_bytes()).0.into_owned());
    Ok(text.trim_start_matches('\u{feff}').to_owned())
}
fn load(path: &Path) -> Result<Value> {
    serde_json::from_str(&read(path)?)
        .with_context(|| format!("invalid JSON in {}", path.display()))
}
fn read_or_note(path: &Path, notes: &mut Vec<String>) -> String {
    read(path).unwrap_or_else(|err| {
        notes.push(format!("{err:#}"));
        String::new()
    })
}
fn load_or_note(path: &Path, notes: &mut Vec<String>) -> Value {
    load(path).unwrap_or_else(|err| {
        notes.push(format!("{err:#}"));
        Value::Null
    })
}
