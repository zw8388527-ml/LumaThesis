//! Local journal profiles and evidence-bound manuscript checks.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(clap::Subcommand)]
pub enum Commands {
    /// Inspect a journal's structured rules and prepare local publication materials.
    #[command(subcommand, alias = "publication_cycle")]
    PublicationCycle(Action),
}

#[derive(clap::Subcommand)]
pub enum Action {
    /// Apply a pinned TeX adapter and verify its output in a new directory.
    Layout {
        layout: PathBuf,
        manuscript: PathBuf,
        output_dir: PathBuf,
        #[command(flatten)]
        format: Format,
    },
    /// Inspect a formatted TeX project and optionally verify a prior receipt.
    LayoutCheck {
        layout: PathBuf,
        manuscript: PathBuf,
        #[arg(long)]
        receipt: Option<PathBuf>,
        /// Check a final LaTeX log for font problems, overflow and unresolved references.
        #[arg(long)]
        tex_log: Option<PathBuf>,
        #[command(flatten)]
        format: Format,
    },
    /// Print an editable, source-dated initial submission profile as JSON.
    VenueProfile {
        #[arg(value_enum)]
        venue: profile::Venue,
    },
    /// Describe the local JSON interface.
    Describe {
        #[arg(long, hide = true)]
        json: bool,
    },
    /// Execute a publication-cycle request within its declared project.
    Invoke {
        request: PathBuf,
        #[arg(long, hide = true)]
        json: bool,
    },
    /// Validate source citations, package requirements and all nine coverage areas.
    ProfileCheck {
        profile: PathBuf,
        #[command(flatten)]
        format: Format,
    },
    /// Check a manuscript during writing or immediately before packaging.
    RulesCheck {
        profile: PathBuf,
        manuscript: PathBuf,
        #[arg(long)]
        plan: Option<PathBuf>,
        #[arg(long)]
        rendered_pdf: Option<PathBuf>,
        #[arg(long,default_value="writing", value_parser=["writing","final"])]
        phase: String,
        #[command(flatten)]
        format: Format,
    },
    /// Audit a review round against preserved reviewer comments and evidence.
    RebuttalCheck {
        review_round: PathBuf,
        #[command(flatten)]
        format: Format,
    },
    /// Render a verified response letter, response matrix and change log.
    RebuttalRender {
        review_round: PathBuf,
        output_dir: PathBuf,
        #[command(flatten)]
        format: Format,
    },
    /// Compare journal requirements and prepare the local transfer delta.
    TransferPlan {
        origin_profile: PathBuf,
        destination_profile: PathBuf,
        request: PathBuf,
        output_dir: PathBuf,
        #[command(flatten)]
        format: Format,
    },
    /// Revalidate and assemble an immutable local submission bundle.
    Assemble {
        profile: PathBuf,
        plan: PathBuf,
        output_dir: PathBuf,
        #[command(flatten)]
        format: Format,
    },
}
#[derive(clap::Args)]
pub struct Format {
    #[arg(long)]
    json: bool,
    #[arg(long)]
    markdown: bool,
    #[arg(long)]
    write: bool,
}

impl Commands {
    pub fn run(self) -> Result<bool> {
        let Self::PublicationCycle(action) = self;
        match action {
            Action::Layout {
                layout,
                manuscript,
                output_dir,
                mut format,
            } => {
                let a = completed(
                    "journal_layout",
                    &manuscript,
                    layout::run(&layout, &manuscript, Some(&output_dir), None),
                );
                format.write = false;
                a.emit(format, &manuscript, "layout_check")
            }
            Action::LayoutCheck {
                layout,
                manuscript,
                receipt,
                tex_log,
                format,
            } => {
                let a = completed(
                    "journal_layout",
                    &manuscript,
                    layout::run(&layout, &manuscript, None, receipt.as_deref()).and_then(
                        |mut a| {
                            if let Some(log) = tex_log {
                                tex_log::inspect(&mut a, &log)?;
                            }
                            Ok(a)
                        },
                    ),
                );
                a.emit(format, &manuscript, "layout_check")
            }
            Action::VenueProfile { venue } => {
                print!("{}", venue.source());
                Ok(true)
            }
            Action::Describe { .. } => {
                println!("{}", serde_json::to_string_pretty(&interface::describe())?);
                Ok(true)
            }
            Action::Invoke { request, .. } => {
                let result = interface::invoke(&request);
                println!("{}", serde_json::to_string_pretty(&result)?);
                Ok(result["ok"] == true)
            }
            Action::ProfileCheck { profile, format } => {
                let p = std::path::absolute(profile)?;
                let result = completed(
                    "target_profile",
                    &p,
                    Input::read(None, &p).map(|v| validate_profile(&v.path, &v.value, &v.sha)),
                );
                result.emit(format, &p, "target_profile_check")
            }
            Action::RulesCheck {
                profile,
                manuscript,
                phase,
                plan,
                rendered_pdf,
                format,
            } => {
                let manuscript = std::path::absolute(manuscript)?;
                let profile = std::path::absolute(profile)?;
                let result = completed(
                    "journal_rules",
                    &manuscript,
                    (|| {
                        let profile = Input::read(None, &profile)?;
                        let plan = plan.map(|p| Input::read(None, &p)).transpose()?;
                        check(
                            None,
                            &profile,
                            &manuscript,
                            &phase,
                            plan.as_ref(),
                            rendered_pdf.as_deref(),
                        )
                    })(),
                );
                result.emit(
                    format,
                    &profile,
                    if phase == "final" {
                        "journal_rules_final_preflight"
                    } else {
                        "journal_rules_precheck"
                    },
                )
            }
            Action::RebuttalCheck {
                review_round,
                format,
            } => {
                let result = completed(
                    "review_round",
                    &review_round,
                    Input::read(None, &review_round)
                        .and_then(|input| review(&input, None, None).map(|v| v.report)),
                );
                result.emit(format, &review_round, "rebuttal_check")
            }
            Action::RebuttalRender {
                review_round,
                output_dir,
                mut format,
            } => {
                let result = completed(
                    "rebuttal_package",
                    &output_dir,
                    (|| {
                        let input = Input::read(None, &review_round)?;
                        let prepared = review(&input, None, Some(&output_dir))?;
                        if prepared.report.ok() {
                            bundle::write(&input.project(None)?, &output_dir, &prepared)?;
                        }
                        Ok(prepared.report)
                    })(),
                );
                format.write = false;
                result.emit(format, &output_dir, "rebuttal_check")
            }
            Action::TransferPlan {
                origin_profile,
                destination_profile,
                request,
                output_dir,
                mut format,
            } => {
                let result = completed(
                    "transfer_delta",
                    &output_dir,
                    (|| {
                        let request = Input::read(None, &request)?;
                        let prepared = transfer(
                            &Input::read(None, &origin_profile)?,
                            &Input::read(None, &destination_profile)?,
                            &request,
                            &output_dir,
                            None,
                        )?;
                        bundle::write(&request.project(None)?, &output_dir, &prepared)?;
                        Ok(prepared.report)
                    })(),
                );
                format.write = false;
                result.emit(format, &output_dir, "transfer_delta")
            }
            Action::Assemble {
                profile,
                plan,
                output_dir,
                mut format,
            } => {
                let result = completed(
                    "submission_bundle",
                    &output_dir,
                    (|| {
                        let profile = Input::read(None, &profile)?;
                        let plan = Input::read(None, &plan)?;
                        let root = plan.project(None)?;
                        let prepared = prepare(&profile, &plan, &output_dir, None)?;
                        bundle::write(&root, &output_dir, &prepared)?;
                        Ok(prepared.report)
                    })(),
                );
                format.write = false;
                result.emit(format, &output_dir, "bundle_manifest")
            }
        }
    }
}

pub(crate) struct Audit {
    kind: &'static str,
    subject: PathBuf,
    pub(crate) findings: Vec<String>,
    warnings: Vec<String>,
    pub(crate) details: Value,
}
impl Audit {
    fn new(kind: &'static str, subject: &Path) -> Self {
        Self {
            kind,
            subject: subject.into(),
            findings: vec![],
            warnings: vec![],
            details: json!({}),
        }
    }
    pub(crate) fn ok(&self) -> bool {
        self.findings.is_empty()
    }
    pub(crate) fn payload(&self) -> Value {
        json!({"kind":self.kind,"subject":self.subject,"findings":self.findings,
            "warnings":self.warnings,"details":self.details,"ok":self.ok(),
            "status":if self.ok() {"PASS"} else {"BLOCKED"}})
    }
    fn markdown(&self) -> String {
        let mut text = format!(
            "# {}\n\n- Subject — `{}`\n- Status — {}\n- External action authorized — false\n",
            self.kind,
            self.subject.display(),
            if self.ok() { "PASS" } else { "BLOCKED" }
        );
        if self.kind == "journal_layout" {
            for item in list(&self.details["checks"]) {
                text.push_str(&format!(
                    "- {} — {} — {}\n",
                    item["id"],
                    if item["passed"] == true {
                        "PASS"
                    } else {
                        "BLOCKED"
                    },
                    item["observed"]
                ));
            }
        }
        if self.kind == "journal_rules" {
            text.push_str(&rules::table(&self.details));
        }
        for (label, items) in [
            ("Blocking findings", &self.findings),
            ("Advisory findings", &self.warnings),
        ] {
            text.push_str(&format!("\n## {label}\n\n"));
            if items.is_empty() {
                text.push_str("- None\n");
            }
            for item in items {
                text.push_str(&format!("- {item}\n"));
            }
        }
        text
    }
    fn emit(&self, fmt: Format, path: &Path, stem: &str) -> Result<bool> {
        if fmt.write {
            crate::save(&path.with_file_name(format!("{stem}.md")), self.markdown())?;
            if self.kind == "journal_rules" {
                crate::save_json(
                    &path.with_file_name(format!("{stem}.json")),
                    &self.payload(),
                )?;
            }
        }
        if fmt.json {
            println!("{}", serde_json::to_string_pretty(&self.payload())?);
        }
        if fmt.markdown || !fmt.json {
            print!("{}", self.markdown());
        }
        Ok(self.ok())
    }
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("").trim()
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}
fn strings(v: &Value) -> Vec<&str> {
    list(v)
        .iter()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}
mod bundle;
mod revision;
pub(crate) use revision::{review, transfer};
mod profile;
pub(crate) use bundle::prepare;
pub(crate) use profile::validate_profile;
impl Audit {
    fn require(&mut self, ok: bool, msg: impl Into<String>) {
        if !ok {
            self.findings.push(msg.into());
        }
    }
    fn required(&mut self, v: &Value, label: &str, keys: &[&str]) {
        for key in keys {
            self.require(
                !text(v, key).is_empty(),
                format!("{label}.{key} is required."),
            );
        }
    }
}

/// A read-only MCP entry point. The caller supplies absolute paths for one workspace.
pub(crate) fn audit(
    root: &Path,
    profile: &Path,
    manuscript: &Path,
    phase: &str,
    plan: Option<&Path>,
    rendered_pdf: Option<&Path>,
) -> Result<Value> {
    ensure!(
        matches!(phase, "writing" | "final"),
        "expected writing or final"
    );
    let root = root.canonicalize()?;
    let profile = Input::read(Some(&root), profile)?;
    let plan = plan.map(|p| Input::read(Some(&root), p)).transpose()?;
    Ok(check(
        Some(&root),
        &profile,
        manuscript,
        phase,
        plan.as_ref(),
        rendered_pdf,
    )?
    .payload())
}

fn digest(bytes: impl AsRef<[u8]>) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}
fn read(root: Option<&Path>, p: &Path, max: u64) -> Result<Vec<u8>> {
    use std::io::Read;
    let f = if let Some(dir) = root {
        ensure!(!p.is_symlink(), "linked input rejected");
        let absolute = p.canonicalize().with_context(|| p.display().to_string())?;
        let rel = absolute
            .strip_prefix(dir)
            .context("file escapes project_root")?;
        let relative = rel
            .to_str()
            .context("invalid UTF-8 filename")?
            .replace(std::path::MAIN_SEPARATOR, "/");
        crate::service::files::open(dir, &relative)?
    } else {
        ensure!(p.is_file(), "not a regular file: {}", p.display());
        fs::File::open(p)?
    };
    let mut bytes = Vec::new();
    f.take(max + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= max,
        "input too large: {}",
        p.display()
    );
    Ok(bytes)
}
pub(crate) struct Input {
    pub(crate) path: PathBuf,
    pub(crate) value: Value,
    pub(crate) sha: String,
}
impl Input {
    pub(crate) fn read(root: Option<&Path>, p: &Path) -> Result<Self> {
        let bytes = read(root, p, 8 << 20)?;
        let value: Value =
            serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))
                .with_context(|| p.display().to_string())?;
        ensure!(value.is_object(), "expected JSON object: {}", p.display());
        Ok(Self {
            path: p.canonicalize()?,
            value,
            sha: digest(&bytes),
        })
    }
    fn resolve(&self, s: &str) -> PathBuf {
        self.path.parent().expect("file parent").join(s)
    }
    fn project(&self, expected: Option<&Path>) -> Result<PathBuf> {
        let name = text(&self.value, "project_root");
        ensure!(!name.is_empty(), "project_root is required.");
        let root = self
            .resolve(name)
            .canonicalize()
            .context("missing project_root")?;
        ensure!(
            root.is_dir() && expected.is_none_or(|p| root.starts_with(p)),
            "project_root mismatch"
        );
        Ok(root)
    }
}
mod inputs;
mod metrics;
mod rules;
pub(crate) mod tex_log;
use rules::check;
fn extension(p: &Path) -> String {
    p.extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_lowercase()
}
fn allowed(root: Option<&Path>, p: &Path) -> Result<PathBuf> {
    ensure!(!p.is_symlink(), "linked input rejected");
    let path = p.canonicalize().with_context(|| p.display().to_string())?;
    ensure!(
        root.is_none_or(|dir| path.starts_with(dir)),
        "file escapes project_root"
    );
    Ok(path)
}
fn completed(kind: &'static str, subject: &Path, r: Result<Audit>) -> Audit {
    r.unwrap_or_else(|e| {
        let mut a = Audit::new(kind, subject);
        a.findings.push(format!("{e:#}"));
        a
    })
}

mod interface;
mod layout;
pub(crate) use layout::run as layout_project;
pub(crate) const OPS: [(&str, &str, &str, &str); 5] = [
    (
        "profile_check",
        "profile",
        "PROFILE_VALID",
        "target_profile_ready",
    ),
    (
        "assemble",
        "profile plan",
        "BUNDLE_READY",
        "target_bundle_ready",
    ),
    (
        "rebuttal_check",
        "review_round",
        "REBUTTAL_VALID",
        "rebuttal_validated",
    ),
    (
        "rebuttal_render",
        "review_round",
        "REBUTTAL_READY",
        "rebuttal_materials_ready",
    ),
    (
        "transfer_plan",
        "origin_profile destination_profile transfer_request",
        "READY_TO_REBUILD",
        "destination_rebuild_ready",
    ),
];
