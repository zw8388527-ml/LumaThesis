//! A single native process for local paper tasks and check commands.
mod documents;
mod evidence;
mod legacy;
mod plugin;
mod quality;
mod research;
mod review;
mod service;
mod skills;
mod visual;
mod workspace;
use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

#[derive(Parser)]
#[command(
    name = "quilltrace",
    version,
    about = "Local research workspace, manuscript tools and evidence checks"
)]
struct Cli {
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
    #[command(flatten)]
    Service(service::Commands),
    #[command(flatten)]
    Legacy(legacy::Commands),
    #[command(flatten)]
    Plugin(plugin::Commands),
    #[command(flatten)]
    Workspace(workspace::Commands),
    #[command(flatten)]
    Research(research::Commands),
    #[command(flatten)]
    Documents(documents::Commands),
    #[command(flatten)]
    Review(review::Commands),
    /// Plan, validate or calibrate evidence-grounded reviews.
    #[command(alias = "evidence_grounded_review", subcommand)]
    EvidenceGroundedReview(evidence::Command),
    #[command(flatten)]
    Quality(quality::Commands),
    #[command(flatten)]
    Visual(visual::Commands),
    /// Install, verify, roll back or remove the bundled six agent skills.
    #[command(subcommand)]
    Skills(skills::Command),
}
fn sha(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path).with_context(|| path.display().to_string())?;
    let mut d = Sha256::new();
    io::copy(&mut file, &mut d)?;
    Ok(format!("{:x}", d.finalize()))
}
fn load(path: &Path) -> Result<Value> {
    let data = fs::read_to_string(path).with_context(|| path.display().to_string())?;
    serde_json::from_str(data.trim_start_matches('\u{feff}'))
        .with_context(|| path.display().to_string())
}
fn save(path: &Path, bytes: impl AsRef<[u8]>) -> Result<()> {
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes.as_ref())?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)
        .with_context(|| format!("saving {}", path.display()))?;
    Ok(())
}
fn save_json(path: &Path, value: &impl serde::Serialize) -> Result<()> {
    save(path, serde_json::to_string_pretty(value)? + "\n")
}
fn config(root: &Path) -> Result<Value> {
    let path = root.join("paper_spine_config.json");
    if path.exists() {
        load(&path)
    } else {
        Ok(serde_json::json!({}))
    }
}
fn within(root: &Path, rel: &str) -> Result<PathBuf> {
    let path = Path::new(rel);
    anyhow::ensure!(
        !rel.is_empty()
            && path.components().all(|c| matches!(
                c,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )),
        "invalid relative path {rel}"
    );
    let file = root
        .join(path)
        .canonicalize()
        .with_context(|| rel.to_owned())?;
    anyhow::ensure!(
        file.starts_with(root.canonicalize()?) && file.is_file(),
        "outside workspace or not a file: {rel}"
    );
    Ok(file)
}
fn run() -> Result<u8> {
    let mut failure = 1;
    let ok = match Cli::parse().command {
        Action::Workspace(a) => a.run(),
        Action::Service(a) => {
            if matches!(&a, service::Commands::Mcp(_)) {
                plugin::mcp_preflight();
            }
            a.run()
        }
        Action::Legacy(a) => a.run(),
        Action::Plugin(a) => a.run(),
        Action::Documents(a) => a.run(),
        Action::Research(a) => {
            failure = a.failure_code();
            a.run()
        }
        Action::Review(a) => a.run(),
        Action::EvidenceGroundedReview(a) => a.run(),
        Action::Quality(a) => a.run(),
        Action::Visual(a) => a.run(),
        Action::Skills(a) => a.run(),
    }?;
    Ok(if ok { 0 } else { failure })
}
fn main() -> ExitCode {
    match run() {
        Ok(code) => code.into(),
        Err(err) => {
            eprintln!("error: {err:#}");
            2.into()
        }
    }
}
#[test]
fn cli_consistent() {
    use clap::CommandFactory;
    Cli::command().debug_assert();
}
