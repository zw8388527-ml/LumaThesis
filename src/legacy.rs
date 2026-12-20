//! Compatibility checks for earlier releases' output folders.
use crate::{config, documents::text, load, save, save_json, sha};
use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand};
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

mod integrity;
mod structured;
mod style;
mod submission;
mod supplement;
mod translation;

#[derive(Subcommand)]
pub enum Commands {
    /// Verify supplemental evidence and submission inventory against a local JSON index.
    #[command(alias = "supplement_evidence_index")]
    SupplementEvidenceIndex {
        index: PathBuf,
        #[arg(long)]
        write_report: Option<PathBuf>,
    },
    /// Inspect heading count and short sections. Only --enforce blocks on excess sections.
    #[command(alias = "section_economy_check")]
    SectionEconomyCheck {
        target: PathBuf,
        #[arg(long, default_value_t = 6)]
        max_sections: usize,
        #[arg(long)]
        enforce: bool,
        #[command(flatten)]
        format: Format,
    },
    /// Summarize writing style by document and section in text, Markdown and LaTeX.
    #[command(alias = "style_metrics")]
    StyleMetrics {
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        #[command(flatten)]
        format: Format,
    },
    /// Check bilingual highlights, cover letters and Word delivery.
    #[command(alias = "submission_check")]
    SubmissionCheck(submission::Options),
    /// Check Chinese translation coverage, density, structure and readable text.
    #[command(alias = "translate_guard")]
    TranslateGuard(Directory),
    /// Check artifacts, writing rationale, evidence and manuscript language.
    #[command(alias = "integrity_audit")]
    IntegrityAudit(Directory),
    /// Prepare independent review briefs or validate human or agent reviews.
    #[command(alias = "structured_review")]
    StructuredReview(structured::Options),
}

#[derive(Args)]
pub struct Format {
    #[arg(long)]
    json: bool,
    #[arg(long)]
    markdown: bool,
}

impl Format {
    fn report(&self, data: &Value, md: &str, write: Option<&Path>, pass: bool) -> Result<bool> {
        if let Some(p) = write {
            save(p, md)?;
        }
        if self.json {
            println!("{}", serde_json::to_string_pretty(data)?);
        }
        if self.markdown || !self.json {
            println!("{md}");
        }
        Ok(pass)
    }
}

#[derive(Args)]
pub struct Directory {
    #[arg(default_value = "paper_rewriting_output")]
    output_dir: PathBuf,
    #[arg(long)]
    write: bool,
    #[command(flatten)]
    format: Format,
}
impl Directory {
    fn report(&self, name: &str, data: &Value, md: &str, pass: bool) -> Result<bool> {
        self.format.report(
            data,
            md,
            self.write.then(|| self.output_dir.join(name)).as_deref(),
            pass,
        )
    }
}

impl Commands {
    pub fn run(self) -> Result<bool> {
        match self {
            Self::SupplementEvidenceIndex {
                index,
                write_report,
            } => supplement::run(&index, write_report),
            Self::SectionEconomyCheck {
                target,
                max_sections,
                enforce,
                format,
            } => style::economy(target, max_sections, enforce, format),
            Self::StyleMetrics { paths, format } => style::metrics(paths, format),
            Self::SubmissionCheck(a) => submission::run(a),
            Self::TranslateGuard(a) => translation::run(a),
            Self::IntegrityAudit(a) => integrity::run(a),
            Self::StructuredReview(a) => structured::run(a),
        }
    }
}
fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("valid static regex")
}
fn string(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}
fn list(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn optional(path: &Path) -> Result<String> {
    if path.try_exists()? {
        text(path)
    } else {
        Ok(String::new())
    }
}
fn rows(raw: &str) -> Vec<Vec<&str>> {
    raw.lines()
        .map(str::trim)
        .filter(|l| l.starts_with('|') && l.matches('|').count() >= 2)
        .filter(|l| !l.chars().all(|c| "|:- \t".contains(c)))
        .map(|l| l.trim_matches('|').split('|').map(str::trim).collect())
        .collect()
}
/// One catalog drives both the manuscript and the translation checks.
#[derive(serde::Deserialize)]
pub(crate) struct OutputRules {
    pub(crate) sets: BTreeMap<String, Vec<String>>,
    pub(crate) prerequisites: BTreeMap<String, Vec<String>>,
    pub(crate) strict_prerequisites: BTreeMap<String, Vec<String>>,
    pub(crate) min_chars: BTreeMap<String, usize>,
    pub(crate) generator_markers: Vec<String>,
    #[serde(flatten)]
    translations: BTreeMap<String, Vec<String>>,
}

pub(crate) fn artifacts() -> &'static OutputRules {
    static RULES: std::sync::LazyLock<OutputRules> = std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!("artifacts.json")).expect("embedded output catalog")
    });
    &RULES
}

impl OutputRules {
    pub(crate) fn translated(&self, build: bool, with_results: bool) -> impl Iterator<Item = &str> {
        let section = if build {
            "TRANSLATION_BUILD"
        } else {
            "TRANSLATION_REWRITE"
        };
        self.translations["TRANSLATION_COMMON"]
            .iter()
            .chain(&self.translations[section])
            .chain(
                self.translations["TRANSLATION_EVIDENCE_BEARING"]
                    .iter()
                    .filter(move |_| with_results),
            )
            .map(String::as_str)
    }
}

/// Resolve renamed settings only on input. Keep reports on the current vocabulary.
pub(crate) fn input_name<'a>(root: &Path, requested: &'a str) -> std::borrow::Cow<'a, str> {
    let suffix = match requested {
        "lumathesis_config.json" => "json",
        "lumathesis_config.md" => "md",
        "translation_zh/lumathesis_config.zh.md" => "zh.md",
        _ => return requested.into(),
    };
    let current = root.join(requested);
    if current.exists() || current.is_symlink() {
        return requested.into();
    }
    for old in crate::compat::previous_configs() {
        let path = Path::new(&old).with_extension(suffix);
        let Some(file) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let alt = if suffix == "zh.md" {
            format!("translation_zh/{file}")
        } else {
            file.into()
        };
        if !root.join(&alt).is_symlink() && crate::within(root, &alt).is_ok() {
            return alt.into();
        }
    }
    requested.into()
}

#[cfg(test)]
#[test]
fn mixed_version_configuration_names_resolve_independently() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let prior = crate::compat::prior_config();
    let md = prior.replace(".json", ".md");
    let translated = format!("translation_zh/{}", prior.replace(".json", ".zh.md"));
    fs::create_dir(root.join("translation_zh")).unwrap();
    for file in ["lumathesis_config.json", &md, &translated] {
        fs::write(root.join(file), "local").unwrap();
    }
    assert_eq!(input_name(root, "lumathesis_config.md"), md);
    assert_eq!(
        input_name(root, "translation_zh/lumathesis_config.zh.md"),
        translated
    );
    fs::write(root.join("lumathesis_config.md"), "new file").unwrap();
    assert_eq!(
        input_name(root, "lumathesis_config.md"),
        "lumathesis_config.md"
    );
}
