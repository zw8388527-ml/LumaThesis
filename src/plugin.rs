//! LumaThesis desktop releases are immutable. The active receipt points at a
//! release, while the Web service and MCP share a separate, persistent profile.
use crate::{load, save, save_json, sha};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};
use uuid::Uuid;
use walkdir::WalkDir;

#[path = "plugin_codex.rs"]
mod codex;
#[path = "plugin_package.rs"]
mod package;
#[path = "plugin_update.rs"]
mod update;
pub(crate) use update::mcp_preflight;

const SKILLS: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/bundle.rs"));
const VERSION: &str = env!("CARGO_PKG_VERSION");
const MARKET: &str = "lumathesis-local";
const RECEIPT: &str = "lumathesis-install.json";
const NAME: &str = if cfg!(windows) {
    "lumathesis.exe"
} else {
    "lumathesis"
};
const WEB_SKILL: &str = r#"---
name: lumathesis-web
description: Open or resume the local LumaThesis workbench for paper tasks, user choices, previews and feedback.
---

# LumaThesis workbench

Use `lumathesis5_open_product_workspace` to launch Web and open the local browser.
Check the service with `lumathesis5_workspace_status`. When the user requests a
stop, save the current work and call `lumathesis5_stop_workspace`. If the MCP
connection is unavailable, read `installation.json` next to this skill and run
`<executable> web --profile-root <profile_root> --open` in a separate process.
Keep the Web URL private.

Use the LumaThesis MCP tools with this same profile. Read an existing task using
`lumathesis_get_task` and reuse its task ID. Use `lumathesis_open_task` for a new
paper. Read the tools' actual argument schemas before writing. Retain the command
ID when retrying the same request and refresh the task version after each change.
Use the sibling lumathesis skill and its stage skills to carry out the research,
writing, figure work, review and delivery. Only register work actually performed.
Publish existing files from the task workspace. Use `lumathesis_request_decision`
for reserved choices. Leave confirmation to the user in the workbench and read
the resulting task before continuing. Local delivery grants no publication rights.
"#;

#[derive(clap::Subcommand)]
pub enum Commands {
    /// Build a Windows ZIP, install and manage the local Codex plugin, or open Web.
    Plugin {
        /// Managed installation directory. Keep it separate from all research data.
        #[arg(long, global = true)]
        dest: Option<PathBuf>,
        #[command(subcommand)]
        action: Action,
    },
}

#[derive(clap::Subcommand)]
pub enum Action {
    /// Package an x64 Windows executable with launchers, documentation and SHA-256 manifest.
    Pack {
        #[arg(long)]
        exe: PathBuf,
        #[arg(long)]
        output: PathBuf,
        /// Publish a matching channel file beside a versioned ZIP.
        #[arg(long)]
        channel_output: Option<PathBuf>,
    },
    /// Verify an extracted Windows package against its edition.json.
    Check { manifest: PathBuf },
    /// Verify the embedded PE signature against the pinned LumaThesis code-signing certificate.
    VerifyAuthenticode { exe: PathBuf },
    /// Inspect the Windows channel without changing any installation.
    CheckUpdates(update::Feed),
    /// Download and verify the entire Windows release without executing it.
    VerifyUpdate(update::Feed),
    /// Apply a newer verified Windows release, preserving the installed profile.
    Upgrade(update::Feed),
    /// Check when due. On network or verification failure, keep using the current release.
    Preflight,
    /// Enable or disable automatic checks on Windows x64.
    AutoUpdate {
        #[arg(value_parser = ["on", "off"])]
        state: String,
    },
    /// Stage this build in a new local marketplace, optionally register it with Codex.
    Install {
        #[arg(long)]
        profile_root: Option<PathBuf>,
        #[arg(long)]
        activate: bool,
        #[arg(long)]
        manifest: Option<PathBuf>,
        /// Keep a Windows distribution install offline.
        #[arg(long)]
        no_auto_update: bool,
    },
    /// Install this newer build using the existing profile, keeping the last build.
    Update {
        #[arg(long)]
        manifest: Option<PathBuf>,
        // The verified updater uses a compare-and-swap under the installation lock.
        #[arg(long, hide = true, requires = "manifest")]
        from_id: Option<String>,
        #[arg(long, hide = true, requires = "from_id")]
        automatic: bool,
    },
    /// Register the active build in the current user's Codex CLI.
    Activate,
    /// Remove the current Codex registration, keeping the local build.
    Deactivate,
    /// Verify the installation and report its launcher, profile and Codex registration.
    #[command(alias = "status")]
    Doctor,
    /// Exchange the current build and its backup, or restore an uninstalled build.
    Rollback,
    /// Deactivate and retain a recoverable backup. Paper tasks are never deleted.
    Uninstall,
    /// Start Web using the same profile as the installed MCP server.
    Launch {
        #[arg(long, default_value_t = 0)]
        port: u16,
        #[arg(long)]
        no_open: bool,
    },
    /// Report whether the current profile's workbench is running.
    WebStatus,
    /// Request a graceful stop of the current profile's workbench.
    Stop,
    /// Run the stdio MCP server for this installation or the default portable profile.
    Mcp,
}

fn data_root() -> Result<PathBuf> {
    if let Some(path) = env::var_os(if cfg!(windows) {
        "LOCALAPPDATA"
    } else {
        "XDG_DATA_HOME"
    }) && Path::new(&path).is_absolute()
    {
        return Ok(PathBuf::from(path).join("LumaThesis"));
    }
    let home = env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .context("no local data directory, specify --dest and --profile-root")?;
    Ok(PathBuf::from(home).join(".local/share/LumaThesis"))
}

/// Discover data only. Never execute an old installation, read its marketplace
/// configuration, or copy a live SQLite file away from its WAL and workspaces.
fn default_profile(root: &Path) -> Result<PathBuf> {
    fn populated(root: &Path) -> Result<bool> {
        let profile = root.join("Profile");
        for dir in [root, &profile] {
            ensure!(
                !dir.is_symlink(),
                "linked profile directory, specify --profile-root"
            );
            if !dir.try_exists()? {
                return Ok(false);
            }
            let meta = dir.symlink_metadata()?;
            ensure!(meta.is_dir(), "invalid profile directory");
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                ensure!(
                    meta.file_attributes() & 0x400 == 0,
                    "profile reparse point, specify --profile-root"
                );
            }
        }
        Ok(crate::service::profile_database(&profile)?.try_exists()?)
    }
    let prior = root.with_file_name(crate::compat::V11_PRODUCT);
    let current_exists = populated(root)?;
    let previous_exists = populated(&prior)?;
    ensure!(
        !current_exists || !previous_exists,
        "two default profiles contain data; install with an explicit --profile-root to select one"
    );
    Ok(if previous_exists {
        prior.join("Profile")
    } else {
        root.join("Profile")
    })
}

fn directory(path: &Path) -> Result<PathBuf> {
    fs::create_dir_all(path)?;
    ensure!(
        !path.is_symlink() && path.is_dir(),
        "invalid directory {}",
        path.display()
    );
    let path = path.canonicalize()?;
    let text = path.to_str().context("expected a Unicode path")?;
    if cfg!(windows)
        && let Some(disk) = text.strip_prefix(r"\\?\")
        && disk.as_bytes().get(1) == Some(&b':')
    {
        return Ok(PathBuf::from(disk));
    }
    Ok(path)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Release {
    version: String,
    id: String,
    profile: PathBuf,
    files: BTreeMap<String, String>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct State {
    active: Option<Release>,
    backup: Option<Release>,
    registered: bool,
    #[serde(default)]
    updates: update::Settings,
}

fn index(dir: &Path) -> Result<BTreeMap<String, String>> {
    let mut files = BTreeMap::new();
    for entry in WalkDir::new(dir).follow_root_links(false) {
        let e = entry?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            ensure!(
                e.metadata()?.file_attributes() & 0x400 == 0,
                "unexpected reparse point"
            );
        }
        let kind = e.file_type();
        ensure!(
            kind.is_dir() || kind.is_file(),
            "unexpected link or special file"
        );
        if kind.is_file() {
            let name = e
                .path()
                .strip_prefix(dir)?
                .to_str()
                .context("invalid plugin filename")?
                .replace(std::path::MAIN_SEPARATOR, "/");
            files.insert(name, sha(e.path())?);
        }
    }
    Ok(files)
}

impl Release {
    fn root(&self, dest: &Path) -> PathBuf {
        dest.join(&self.id)
    }
    fn verify(&self, dest: &Path) -> Result<()> {
        ensure!(
            Uuid::parse_str(&self.id)?.to_string() == self.id,
            "invalid release ID"
        );
        ensure!(
            self.profile.is_absolute() && !self.profile.starts_with(dest),
            "invalid profile"
        );
        ensure!(
            self.files.contains_key(NAME)
                && self.files.contains_key("plugins/lumathesis/.mcp.json")
                && self.files == index(&self.root(dest))?,
            "plugin files changed, preserving local changes"
        );
        ensure!(
            self.profile.is_dir() && !self.profile.is_symlink(),
            "missing or linked profile"
        );
        let mcp = load(&self.root(dest).join("plugins/lumathesis/.mcp.json"))?;
        let server = &mcp["mcpServers"]["lumathesis"];
        ensure!(
            server["command"] == json!(self.root(dest).join(NAME))
                && server["args"] == json!(["mcp", "--profile-root", self.profile]),
            "MCP and Web must use the same installation and profile"
        );
        Ok(())
    }

    fn build(dest: &Path, profile: PathBuf, source: &Path) -> Result<Self> {
        ensure!(
            !profile.starts_with(dest) && !dest.starts_with(&profile),
            "separate profile and plugin directories required"
        );
        let id = Uuid::new_v4().to_string();
        let target = dest.join(&id);
        let temp = tempfile::Builder::new()
            .prefix(".stage-")
            .tempdir_in(dest)?;
        let root = temp.path();
        fs::copy(source, root.join(NAME))?;
        ensure!(
            sha(source)? == sha(&root.join(NAME))?,
            "executable changed while staging"
        );
        let launcher = target.join(NAME);
        let plugin = root.join("plugins/lumathesis");
        let version = VERSION.to_owned();
        save_json(
            &root.join(".agents/plugins/marketplace.json"),
            &json!({
                "name":MARKET,"interface":{"displayName":"LumaThesis"},
                "plugins":[{"name":"lumathesis","version":version,"category":"Productivity",
                    "source":{"source":"local","path":"./plugins/lumathesis"},
                    "policy":{"authentication":"ON_INSTALL","installation":"AVAILABLE"}}]
            }),
        )?;
        save_json(
            &plugin.join(".codex-plugin/plugin.json"),
            &json!({
                "name":"lumathesis","version":version,"license":"MIT",
                "description":"Review evidence, manage local papers and open the LumaThesis workbench.",
                "author":{"name":"LumaThesis contributors"},
                "skills":"./skills/","mcpServers":"./.mcp.json","requires_local_executor":true,
                "interface":{"displayName":"LumaThesis","category":"Productivity",
                    "developerName":"LumaThesis contributors","brandColor":"#175D58",
                    "shortDescription":"Local paper tasks, decisions and evidence checks",
                    "capabilities":["Interactive","Local files","Write"],
                    "defaultPrompt":["Use $lumathesis:lumathesis-web to open my paper task."]}
            }),
        )?;
        save_json(
            &plugin.join(".mcp.json"),
            &json!({"mcpServers":{"lumathesis":{
                "command":launcher,"args":["mcp","--profile-root",profile],
                "startup_timeout_sec":15,"tool_timeout_sec":300
            }}}),
        )?;
        let skills = plugin.join("skills");
        for (name, text) in SKILLS {
            save(&skills.join(name), text)?;
        }
        save(&plugin.join("LICENSE"), include_bytes!("../LICENSE"))?;
        let web = skills.join("lumathesis-web");
        save(&web.join("SKILL.md"), WEB_SKILL)?;
        save_json(
            &web.join("installation.json"),
            &json!({
                "version":version,"executable":launcher,"profile_root":profile
            }),
        )?;
        let files = index(root)?;
        ensure!(!target.try_exists()?, "release ID collision");
        fs::rename(root, &target)?;
        let result = Self {
            version,
            id,
            profile,
            files,
        };
        result.verify(dest)?;
        Ok(result)
    }
}

fn read_state(dest: &Path) -> Result<State> {
    let path = dest.join(RECEIPT);
    ensure!(!path.is_symlink(), "invalid install receipt");
    let state: State = if path.try_exists()? {
        serde_json::from_value(load(&path)?)?
    } else {
        State::default()
    };
    if let Some(r) = &state.active {
        r.verify(dest)?;
    }
    ensure!(
        state.active.is_some() || !state.registered,
        "invalid registration state"
    );
    Ok(state)
}

fn report(dest: &Path, state: &State) -> Value {
    let mut info = json!({
        "dest":dest, "installed":state.active.is_some(), "registered":state.registered,
        "updates": state.updates, "channel":update::CHANNEL,
        "backup":state.backup.as_ref().map(|r| &r.id)
    });
    if let Some(r) = &state.active {
        info["version"] = json!(r.version);
        info["profile_root"] = json!(r.profile);
        info["marketplace"] = json!(r.root(dest));
        info["executable"] = json!(r.root(dest).join(NAME));
        info["verified_files"] = json!(r.files.len());
    }
    info
}

fn lock_profile(profile: &Path) -> Result<Vec<fs::File>> {
    let mut locks = Vec::new();
    let db = crate::service::profile_database(profile)?;
    let legacy = db != profile.join("lumathesis.sqlite3");
    for name in crate::service::web_lock_names()
        .into_iter()
        .take(if legacy { 2 } else { 1 })
    {
        let file = profile.join(name);
        ensure!(!file.is_symlink(), "invalid Web lock");
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(file)?;
        fs2::FileExt::try_lock_exclusive(&lock)
            .context("save your work and stop Web before changing the plugin")?;
        locks.push(lock);
    }
    Ok(locks)
}

fn lock_installer(dest: &Path) -> Result<fs::File> {
    let lock_path = dest.join(".install.lock");
    ensure!(!lock_path.is_symlink(), "invalid install lock");
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)?;
    fs2::FileExt::try_lock_exclusive(&lock).context("another plugin operation is running")?;
    Ok(lock)
}

fn change(dest: &Path, action: Action, source: &Path) -> Result<Value> {
    let _lock = lock_installer(dest)?;
    let old = read_state(dest)?;
    let mut next = old.clone();
    let current = || old.active.as_ref().context("use plugin install first");
    let _web_lock;
    match action {
        Action::Install {
            profile_root,
            activate,
            manifest,
            no_auto_update,
        } => {
            ensure!(old.active.is_none(), "already installed, use plugin update");
            next.updates.enabled = update::SUPPORTED && manifest.is_some() && !no_auto_update;
            next.updates.checked_at = 0;
            ensure!(
                update::sequence(VERSION)? >= old.updates.high_water,
                "downgrade blocked"
            );
            if let Some(path) = manifest {
                package::verify(&path, Some(source))?;
            }
            let profile = match profile_root {
                Some(path) => path,
                None => match old.backup.as_ref() {
                    Some(r) => r.profile.clone(),
                    None => default_profile(&data_root()?)?,
                },
            };
            let profile = directory(&profile)?;
            ensure!(
                !profile.starts_with(dest) && !dest.starts_with(&profile),
                "separate profile and plugin directories required"
            );
            _web_lock = lock_profile(&profile)?;
            if next.backup.as_ref().is_some_and(|r| r.profile != profile) {
                next.backup = None;
            }
            next.active = Some(Release::build(dest, profile, source)?);
            next.registered = activate;
        }
        Action::Update {
            manifest,
            from_id,
            automatic,
        } => {
            let live = current()?;
            let floor = old.updates.high_water.max(update::sequence(&live.version)?);
            let seq = update::sequence(VERSION)?;
            ensure!(seq >= floor, "downgrade blocked");
            if let Some(id) = from_id {
                ensure!(
                    live.id == id && seq > floor,
                    "stale update or duplicate release"
                );
                ensure!(
                    !automatic || old.updates.enabled,
                    "automatic updates disabled"
                );
                next.updates.checked_at = chrono::Utc::now().timestamp();
            }
            _web_lock = lock_profile(&current()?.profile)?;
            if let Some(path) = manifest {
                package::verify(&path, Some(source))?;
            }
            next.backup = old.active.clone();
            next.active = Some(Release::build(dest, current()?.profile.clone(), source)?);
        }
        Action::Rollback => {
            let previous = old.backup.as_ref().context("no previous installation")?;
            previous.verify(dest)?;
            ensure!(
                old.active
                    .as_ref()
                    .is_none_or(|r| r.profile == previous.profile),
                "backup belongs to another profile"
            );
            _web_lock = lock_profile(&previous.profile)?;
            std::mem::swap(&mut next.active, &mut next.backup);
            next.updates.enabled = false;
        }
        Action::Activate => {
            current()?;
            next.registered = true;
        }
        Action::Deactivate => {
            current()?;
            next.registered = false;
        }
        Action::Uninstall => {
            _web_lock = lock_profile(&current()?.profile)?;
            next.registered = false;
            next.backup = next.active.take();
            next.updates.enabled = false;
        }
        _ => anyhow::bail!("not an installation operation"),
    }
    for r in next.active.iter().chain(&next.backup) {
        next.updates.high_water = next.updates.high_water.max(update::sequence(&r.version)?);
    }
    codex::commit(dest, &old, &next, || save_json(&dest.join(RECEIPT), &next))?;
    Ok(report(dest, &next))
}

fn forward(dest: &Path, state: &State, action: Action) -> Result<bool> {
    let (exe, profile) = match &state.active {
        Some(build) => (build.root(dest).join(NAME), build.profile.clone()),
        None => (env::current_exe()?, default_profile(&data_root()?)?),
    };
    let mut command = Command::new(exe);
    command
        .arg(if matches!(action, Action::Mcp) {
            "mcp"
        } else {
            "web"
        })
        .arg("--profile-root")
        .arg(profile);
    match action {
        Action::Launch { port, no_open } => {
            command.arg("--port").arg(port.to_string());
            if !no_open {
                command.arg("--open");
            }
        }
        Action::Stop => {
            command.arg("--stop");
        }
        Action::WebStatus => {
            command.arg("--status");
        }
        Action::Mcp => {}
        _ => anyhow::bail!("not a launcher operation"),
    }
    Ok(command.status()?.success())
}

impl Commands {
    pub fn run(self) -> Result<bool> {
        let Self::Plugin { dest, action } = self;
        let result = match action {
            Action::Pack {
                exe,
                output,
                channel_output,
            } => update::pack(&exe, &output, channel_output.as_deref())?,
            Action::Check { manifest } => package::verify(&manifest, None)?,
            Action::VerifyUpdate(feed) => update::verify(&feed)?,
            Action::VerifyAuthenticode { exe } => update::verify_executable(&exe)?,

            _ => {
                let dest = match dest {
                    Some(d) => d,
                    None => data_root()?.join("Plugin"),
                };
                if let Action::CheckUpdates(feed) = action {
                    return update::check(&feed, &dest);
                }
                let dest = directory(&dest)?;
                match action {
                    Action::AutoUpdate { state } => update::configure(&dest, state == "on")?,
                    Action::Upgrade(feed) => update::upgrade(&dest, &feed, false)?,
                    Action::Preflight => update::preflight(&dest),
                    Action::Install { .. } => {
                        let receipt = change(&dest, action, &env::current_exe()?)?;
                        if receipt["updates"]["enabled"] == true {
                            let _ = update::background(&dest, None);
                        }
                        receipt
                    }
                    Action::Launch { .. } | Action::Stop | Action::WebStatus | Action::Mcp => {
                        if matches!(action, Action::Launch { .. }) && update::SUPPORTED {
                            let result = update::preflight(&dest);
                            if let Some(msg) = result["message"].as_str() {
                                eprintln!("LumaThesis update deferred: {msg}");
                            }
                        }
                        return forward(&dest, &read_state(&dest)?, action);
                    }
                    Action::Doctor => {
                        let state = read_state(&dest)?;
                        if let Some(backup) = &state.backup {
                            backup.verify(&dest)?;
                        }
                        let mut report = report(&dest, &state);
                        report["codex"] = codex::diagnose(&dest, &state)?;
                        println!("{}", serde_json::to_string_pretty(&report)?);
                        return Ok(state.active.is_some());
                    }
                    _ => change(&dest, action, &env::current_exe()?)?,
                }
            }
        };
        println!("{}", serde_json::to_string_pretty(&result)?);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_profile_reuses_one_existing_database_and_honors_previous_web_lock() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("LumaThesis");
        let fresh = root.join("Profile");
        let prior = temp.path().join(crate::compat::V11_PRODUCT).join("Profile");
        assert_eq!(default_profile(&root)?, fresh);
        assert!(!fresh.exists());
        fs::create_dir_all(&prior)?;
        let old_db = prior.join(format!("{}.sqlite3", crate::compat::V11));
        fs::write(&old_db, b"preserve")?;
        assert_eq!(default_profile(&root)?, prior);
        let old_lock = fs::File::create(prior.join(&crate::service::web_lock_names()[1]))?;
        fs2::FileExt::try_lock_exclusive(&old_lock)?;
        assert!(lock_profile(&prior).is_err());
        drop(old_lock);
        drop(lock_profile(&prior)?);
        fs::create_dir_all(&fresh)?;
        fs::write(fresh.join("lumathesis.sqlite3"), b"new")?;
        assert!(default_profile(&root).is_err());
        assert_eq!(fs::read(old_db)?, b"preserve");
        Ok(())
    }

    fn install(profile: &Path) -> Action {
        Action::Install {
            profile_root: Some(profile.to_owned()),
            activate: false,
            manifest: None,
            no_auto_update: true,
        }
    }

    #[test]
    fn local_plugin_and_skills_follow_the_same_profile() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dest = directory(&temp.path().join("插件 目录"))?;
        let profile = directory(&temp.path().join("Profile 01"))?;
        let exe = temp.path().join(NAME);
        fs::write(&exe, b"first release")?;
        fs::write(profile.join("private.txt"), "keep")?;
        let first = change(&dest, install(&profile), &exe)?;
        let market = Path::new(first["marketplace"].as_str().unwrap());
        let plugin = market.join("plugins/lumathesis");
        assert_eq!(
            load(&market.join(".agents/plugins/marketplace.json"))?["name"],
            MARKET
        );
        assert_eq!(
            load(&plugin.join(".codex-plugin/plugin.json"))?["mcpServers"],
            "./.mcp.json"
        );
        let web = load(&plugin.join("skills/lumathesis-web/installation.json"))?;
        assert_eq!(web["profile_root"], json!(profile));
        assert_eq!(web["executable"], first["executable"]);
        let mcp = load(&plugin.join(".mcp.json"))?;
        assert_eq!(
            mcp["mcpServers"]["lumathesis"]["command"],
            web["executable"]
        );
        assert_eq!(
            mcp["mcpServers"]["lumathesis"]["args"],
            json!(["mcp", "--profile-root", profile])
        );
        assert_eq!(
            WalkDir::new(&plugin)
                .into_iter()
                .flatten()
                .filter(|e| e.file_name() == "SKILL.md")
                .count(),
            7
        );
        assert!(change(&dest, install(&profile), &exe).is_err());
        let lock = lock_profile(&profile)?;
        assert!(change(&dest, Action::Uninstall, &exe).is_err());
        drop(lock);
        fs::write(&exe, b"second release")?;
        let second = change(
            &dest,
            Action::Update {
                manifest: None,
                from_id: None,
                automatic: false,
            },
            &exe,
        )?;
        assert_ne!(second["executable"], first["executable"]);
        let restored = change(&dest, Action::Rollback, &exe)?;
        assert_eq!(restored["executable"], first["executable"]);
        assert_eq!(change(&dest, Action::Uninstall, &exe)?["installed"], false);
        assert_eq!(change(&dest, Action::Rollback, &exe)?["installed"], true);
        assert_eq!(fs::read_to_string(profile.join("private.txt"))?, "keep");
        Ok(())
    }

    #[test]
    fn preserve_changes_and_reject_untrusted_release_paths() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dest = directory(&temp.path().join("plugin"))?;
        let exe = temp.path().join(NAME);
        fs::write(&exe, b"test release")?;
        assert!(change(&dest, install(&dest), &exe).is_err());
        let first = change(&dest, install(&temp.path().join("profile")), &exe)?;
        let mut release = read_state(&dest)?.active.unwrap();
        release.id = "../elsewhere".into();
        assert!(release.verify(&dest).is_err());
        let web = Path::new(first["marketplace"].as_str().unwrap())
            .join("plugins/lumathesis/skills/lumathesis-web/SKILL.md");
        fs::write(&web, b"user edit")?;
        assert!(
            change(
                &dest,
                Action::Update {
                    manifest: None,
                    from_id: None,
                    automatic: false
                },
                &exe
            )
            .is_err()
        );
        assert!(change(&dest, Action::Uninstall, &exe).is_err());
        assert_eq!(fs::read_to_string(web)?, "user edit");
        Ok(())
    }
}
