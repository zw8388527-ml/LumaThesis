//! A single native process for local paper tasks and check commands.
mod aanda;
mod bib_watch;
mod compat;
mod documents;
mod evidence;
mod figmirror;
mod fontconfig;
mod journal;
mod legacy;
mod plugin;
mod publication;
mod quality;
mod remote_bib;
mod research;
mod review;
mod service;
mod skills;
mod tex_runtime;
mod tex_syntax;
mod visual;
mod windows_signature;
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
    name = "lumathesis",
    version,
    about = "Local research workspace, manuscript tools and evidence checks"
)]
struct Cli {
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
    /// Compile a trusted A&A v9.4 paper offline and check author placement in the PDF.
    AandaBuild(aanda::Build),
    /// Import pinned HTTPS biblatex resources into an offline TeX project.
    BiberImport(remote_bib::Import),
    /// Verify, refresh, monitor or restore a previously imported bibliography.
    BiberRefresh(bib_watch::Command),
    /// Start, inspect or stop a background bibliography watcher.
    #[command(subcommand)]
    BiberWatch(bib_watch::Watch),
    /// Resolve dynamic TeX branches with a local, offline engine in a new directory.
    TexResolve(tex_runtime::Resolve),
    #[command(flatten)]
    Service(service::Commands),
    #[command(flatten)]
    Legacy(legacy::Commands),
    #[command(flatten)]
    Journal(journal::Commands),
    #[command(flatten)]
    Figmirror(figmirror::Commands),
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
    let path = compat::config_path(root);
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
// A caller using Command::output (or the equivalent in an MCP client) waits for
// EOF on *all* copies of a pipe. CREATE_NO_WINDOW does not stop a background
// worker from inheriting the caller's original pipe handles on Windows, even
// with Stdio::null() for the worker's own standard streams.
#[cfg(windows)]
fn keep_standard_pipes_local() -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{
        Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation},
        Storage::FileSystem::{FILE_TYPE_PIPE, GetFileType},
    };
    for handle in [
        io::stdin().as_raw_handle(),
        io::stdout().as_raw_handle(),
        io::stderr().as_raw_handle(),
    ] {
        // SAFETY: these are borrowed standard handles. No ownership is taken,
        // and this runs before spawning threads, readers or child processes.
        unsafe {
            if GetFileType(handle) == FILE_TYPE_PIPE
                && SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) == 0
            {
                return Err(io::Error::last_os_error());
            }
        }
    }
    Ok(())
}
fn run() -> Result<u8> {
    #[cfg(windows)]
    keep_standard_pipes_local().context("isolating standard pipes from child processes")?;
    let mut failure = 1;
    let ok = match Cli::parse().command {
        Action::AandaBuild(a) => a.run(),
        Action::BiberImport(a) => a.run(),
        Action::BiberRefresh(a) => a.run(),
        Action::BiberWatch(a) => a.run(),
        Action::TexResolve(a) => a.run(),
        Action::Workspace(a) => a.run(),
        Action::Service(a) => {
            if matches!(&a, service::Commands::Mcp(_)) {
                plugin::mcp_preflight();
            }
            a.run()
        }
        Action::Legacy(a) => a.run(),
        Action::Journal(a) => a.run(),
        Action::Figmirror(a) => a.run(),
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
