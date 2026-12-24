//! Offline FigMirror jobs. Recommendations never authorize changing the manuscript.
mod audit;
mod draw;
mod ranking;
#[cfg(test)]
mod tests;

use crate::{publication, save, save_json, service::files};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};
pub(crate) const ENGINE: &str = "lumathesis.figmirror/1";
const CONFIG: &str = "figmirror.config.json";
const IDS: [&str; 3] = ["A", "B", "C"];

#[derive(clap::Subcommand)]
pub enum Commands {
    /// Create and compare local vector figures with source and layout checks.
    #[command(subcommand, alias = "fig-mirror")]
    Figmirror(Operation),
}

#[derive(clap::Args)]
pub struct Location {
    /// Output folder under the project root.
    job: PathBuf,
    /// Project root for all inputs and outputs (default current directory).
    #[arg(long, default_value = ".")]
    root: PathBuf,
}

#[derive(clap::Subcommand)]
pub enum Operation {
    /// Render all candidates from a JSON job or one CSV/TSV file.
    Generate {
        #[command(flatten)]
        location: Location,
        /// Root-relative config, default JOB/figmirror.config.json.
        #[arg(long, conflicts_with = "data")]
        config: Option<String>,
        #[arg(long)]
        data: Option<String>,
        #[arg(long, requires = "data")]
        x: Option<String>,
        #[arg(long, requires = "data", value_delimiter = ',')]
        y: Vec<String>,
        #[arg(long, requires = "data")]
        title: Option<String>,
        #[arg(long, requires = "data", default_value = "F1")]
        id: String,
        #[arg(long, alias = "count", requires = "data", default_value_t = 3)]
        candidate_count: usize,
    },
    /// Recompute scores and refresh ranking.json and review/review-data.json.
    Rank(Location),
    /// Read-only source and output checks. Exit 1 if any candidate fails.
    Check(Location),
}

impl Location {
    fn paths(&self) -> Result<(PathBuf, PathBuf)> {
        let root = self.root.canonicalize()?;
        let job = if self.job.is_absolute() {
            let parent = self
                .job
                .parent()
                .context("invalid job path")?
                .canonicalize()?;
            parent.join(self.job.file_name().context("invalid job directory")?)
        } else {
            root.join(&self.job)
        };
        Ok((root, job))
    }
}

impl Commands {
    pub fn run(self) -> Result<bool> {
        let Self::Figmirror(operation) = self;
        let check = matches!(operation, Operation::Check(_));
        let result = match operation {
            Operation::Generate {
                location,
                config,
                data,
                x,
                y,
                title,
                id,
                candidate_count,
            } => {
                let (root, job) = location.paths()?;
                let config = if let Some(path) = data {
                    let mut fig =
                        json!({"figure_id":id, "figure_kind":"data", "source_data":[path]});
                    if let Some(x) = x {
                        fig["x"] = json!(x);
                    }
                    if !y.is_empty() {
                        fig["y"] = json!(y);
                    }
                    if let Some(title) = title {
                        fig["title"] = json!(title);
                    }
                    json!({"project_id":id,"candidate_count":candidate_count,"review_mode":"manual","quality_profile":"prototype","figures":[fig]})
                } else if let Some(path) = config {
                    read_json(&root, &path)?
                } else {
                    V::Null
                };
                generate(&root, &job, &config)?
            }
            Operation::Rank(location) => {
                let (root, job) = location.paths()?;
                let result = rank(&root, &job, &V::Null)?;
                write_reports(&job, &result)?;
                result
            }
            Operation::Check(location) => {
                let (root, job) = location.paths()?;
                rank(&root, &job, &V::Null)?
            }
        };
        println!("{}", serde_json::to_string_pretty(&result)?);
        Ok(!check || result["all_candidates_passed"] == true)
    }
}

fn digest(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn read(root: &Path, name: &str, limit: u64) -> Result<Vec<u8>> {
    let file = files::open(root, name).with_context(|| format!("cannot open {name}"))?;
    let n = file.metadata()?.len();
    ensure!(n <= limit, "{name} exceeds {limit} bytes");
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 == n, "{name} changed during read");
    Ok(bytes)
}

fn read_json(root: &Path, name: &str) -> Result<V> {
    let bytes = read(root, name, 2 << 20)?;
    serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))
        .with_context(|| format!("invalid JSON in {name}"))
}

fn string<'a>(v: &'a V, key: &str) -> Result<&'a str> {
    v[key]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .with_context(|| format!("invalid {key}"))
}

fn strings<'a>(v: &'a V, key: &str) -> Result<Vec<&'a str>> {
    let Some(values) = v.get(key) else {
        return Ok(vec![]);
    };
    values
        .as_array()
        .with_context(|| format!("expected array: {key}"))?
        .iter()
        .map(|s| {
            s.as_str()
                .filter(|s| !s.trim().is_empty())
                .with_context(|| format!("invalid {key} entry"))
        })
        .collect()
}

fn fraction(v: &V, key: &str, default: f64, max: f64) -> Result<f64> {
    let value = v
        .get(key)
        .unwrap_or(&json!(default))
        .as_f64()
        .with_context(|| format!("invalid {key}"))?;
    ensure!(
        (0.0..=max).contains(&value),
        "{key} must be between 0 and {max}"
    );
    Ok(value)
}

// Check every component, including junctions on Windows, before creating outputs.
fn directory(root: &Path, dir: &Path, create: bool) -> Result<()> {
    ensure!(root.is_dir() && !root.is_symlink(), "invalid project root");
    let mut p = root.to_owned();
    for item in dir
        .strip_prefix(root)
        .context("job must be under project root")?
        .components()
    {
        let Component::Normal(name) = item else {
            bail!("unsafe output path")
        };
        let key = name.to_str().context("invalid output")?;
        ensure!(
            !key.contains([':', '\\'])
                && !key.ends_with([' ', '.'])
                && !key.chars().any(char::is_control),
            "unsafe directory"
        );
        p.push(name);
        if create && !p.try_exists()? {
            fs::create_dir(&p)?;
        }
        let metadata = p.symlink_metadata()?;
        ensure!(
            metadata.is_dir() && !metadata.is_symlink(),
            "expected plain directory"
        );
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            ensure!(
                metadata.file_attributes() & 0x400 == 0,
                "junctions are not supported"
            );
        }
    }
    Ok(())
}

struct Config {
    raw: V,
    figures: Vec<V>,
    count: usize,
    auto: bool,
}

impl Config {
    fn load(job: &Path, supplied: &V) -> Result<Self> {
        let raw = if supplied.is_null() {
            read_json(job, CONFIG)?
        } else {
            supplied.clone()
        };
        ensure!(
            raw.is_object() && raw.to_string().len() <= 2 << 20,
            "invalid config"
        );
        let count = match raw.get("candidate_count") {
            None => 2,
            Some(n) if n == 2 || n == 3 => n.as_u64().context("invalid candidate_count")? as usize,
            _ => bail!("candidate_count must be 2 or 3"),
        };
        let auto = match raw.get("review_mode") {
            None => false,
            Some(s) if s == "manual" => false,
            Some(s) if s == "auto" => true,
            _ => bail!("invalid review_mode"),
        };
        ensure!(
            raw.get("review_scope").is_none_or(|v| v == "all_figures"),
            "invalid review_scope"
        );
        ensure!(
            raw.get("review_points")
                .is_none_or(|v| v == "final_only" || v == "blueprint_and_final"),
            "invalid review_points"
        );
        let mut figures = if let Some(figs) = raw.get("figures") {
            figs.as_array().context("invalid figures")?.clone()
        } else {
            vec![raw.clone()]
        };
        ensure!(
            (1..=16).contains(&figures.len()),
            "expected 1 to 16 figures"
        );
        let mut ids = HashSet::new();
        for fig in &mut figures {
            let id = string(fig, "figure_id")?;
            files::relative_path(id)?;
            ensure!(
                id.len() <= 80
                    && id.as_bytes()[0].is_ascii_alphanumeric()
                    && !id.ends_with('.')
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                    && ids.insert(id.to_ascii_lowercase()),
                "unsafe or duplicate figure ID"
            );
            ensure!(
                matches!(string(fig, "figure_kind")?, "data" | "schematic"),
                "invalid figure kind"
            );
            ensure!(
                fig.get("decision")
                    .is_none_or(|d| matches!(d.as_str(), Some("create" | "redesign" | "improve"))),
                "only active create, redesign and improve figures are supported"
            );
            for key in [
                "auto_accept",
                "reference_guard",
                "quality_profile",
                "complexity_gate",
                "schematic_pipeline",
                "editable_text",
                "panel_count",
            ] {
                if fig.get(key).is_none()
                    && let Some(value) = raw.get(key)
                {
                    fig[key] = value.clone();
                }
            }
            ensure!(
                fig.get("quality_profile")
                    .is_none_or(|v| v == "prototype" || v == "publication"),
                "invalid quality_profile"
            );
            for key in ["reference_guard", "complexity_gate", "auto_accept"] {
                ensure!(fig.get(key).is_none_or(V::is_object), "invalid {key}");
            }
            let rules = &fig["auto_accept"];
            ensure!(
                rules.get("require_visual_judge").is_none_or(V::is_boolean),
                "invalid visual judge setting"
            );
            ensure!(
                fig["reference_guard"]
                    .get("mechanisms_only")
                    .is_none_or(|v| v == true),
                "mechanisms_only must stay enabled"
            );
            fraction(rules, "minimum_score", 82., 100.)?;
            fraction(rules, "minimum_margin", 4., 100.)?;
            fraction(&fig["reference_guard"], "maximum_similarity", 88., 100.)?;
            fraction(&fig["complexity_gate"], "minimum_ratio", 0.8, 1.)?;
        }
        Ok(Self {
            raw,
            figures,
            count,
            auto,
        })
    }
}

fn write_reports(job: &Path, result: &V) -> Result<()> {
    ensure!(publication::directory_exists(job)?, "Invalid job directory");
    let reports = ["ranking.json", "review/review-data.json"];
    let names = reports.map(PathBuf::from);
    publication::preflight(job, &names, &[])?;
    for name in reports {
        if job.join(name).try_exists()? {
            let old = read_json(job, name)?;
            ensure!(
                crate::compat::marker(&old["engine"], ENGINE),
                "preserving existing {name} from another author"
            );
        }
    }
    let stage = tempfile::tempdir_in(job)?;
    let bytes = serde_json::to_string_pretty(result)? + "\n";
    for name in &names {
        save(&stage.path().join(name), &bytes)?;
    }
    publication::commit(job, stage.path(), &names)
}

/// The job location is chosen by the caller, never by the JSON config.
pub(crate) fn generate(root: &Path, job: &Path, supplied: &V) -> Result<V> {
    create(root, job, supplied, false)
}

/// Populate the supported subset of a legacy handoff. Other requests stay in
/// the existing manual authoring queue, with actionable reasons.
pub(crate) fn prepare_handoff(root: &Path, job: &Path, supplied: &V) -> Result<V> {
    create(root, job, supplied, true)
}

fn create(root: &Path, job: &Path, supplied: &V, partial: bool) -> Result<V> {
    directory(root, job, true)?;
    let config = Config::load(job, supplied)?;
    let cfg = job.join(CONFIG);
    if cfg.try_exists()? && !partial {
        ensure!(
            read_json(job, CONFIG)? == config.raw,
            "use a new job for a different config"
        );
    }
    let candidates = job.join("candidates");
    directory(job, &candidates, true)?;
    let options = audit::options();
    // Stage the complete batch first. Unsupported input never leaves a half-drawn figure.
    let stage = tempfile::tempdir_in(&candidates)?;
    let mut made = Vec::new();
    let mut deferred = json!({});
    for figure in &config.figures {
        let id = string(figure, "figure_id")?;
        let dest = candidates.join(id);
        if dest.try_exists()? {
            directory(&candidates, &dest, false)?;
            continue;
        }
        let base = stage.path().join(id);
        match draw::generate(root, &base, figure, config.count, &options) {
            Ok(()) => made.push((base, dest)),
            Err(e) if partial => deferred[id] = json!(format!("{e:#}")),
            Err(e) => return Err(e).with_context(|| format!("drawing {id}")),
        }
    }
    for (base, dest) in made {
        ensure!(!dest.try_exists()?, "figure directory changed");
        fs::rename(base, dest)?;
    }
    if !cfg.try_exists()? && (!partial || deferred == json!({})) {
        save_json(&cfg, &config.raw)?;
    }
    let mut result = ranking::evaluate(root, job, &config)?;
    if partial {
        result["deferred"] = deferred;
    }
    write_reports(job, &result)?;
    Ok(result)
}

/// Reopen original sources and exports. Does not write files, or execute SVG resources.
pub(crate) fn rank(root: &Path, job: &Path, supplied: &V) -> Result<V> {
    directory(root, job, false)?;
    let config = Config::load(job, supplied)?;
    ranking::evaluate(root, job, &config)
}
