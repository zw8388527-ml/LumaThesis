//! Only manage the six exact skill directories recorded in our installation receipt.
use crate::{compat::V11, load, save, save_json, sha};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use walkdir::WalkDir;
pub(crate) const FILES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/bundle.rs"));
const NAMES: [&str; 6] = [
    "lumathesis",
    "lumathesis-study",
    "lumathesis-writing",
    "lumathesis-figures",
    "lumathesis-review",
    "lumathesis-deliver",
];
const STAMP: &str = ".lumathesis-receipt.json";
const BACKUP: &str = ".lumathesis-backup";
#[derive(clap::Subcommand)]
pub enum Command {
    /// Print available skills.
    List,
    /// Install the bundled release into a host's skills folder.
    Install { root: PathBuf },
    /// Check installed files against their SHA-256 receipt.
    Verify { root: PathBuf },
    /// Replace an unmodified install and retain its previous version.
    Update { root: PathBuf },
    /// Exchange the current version with the last backup.
    Rollback { root: PathBuf },
    /// Move the unmodified installation to a recoverable backup.
    Uninstall { root: PathBuf },
}
// Each receipt selects a fixed directory layout. Never use the paths in an
// untrusted receipt as source or destination names for a rename.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum Layout {
    Current,
    V11,
    Earlier,
}
impl Layout {
    fn directories(self) -> [String; 6] {
        NAMES.map(|name| match self {
            Self::Current => name.to_owned(),
            Self::V11 => name.replacen("lumathesis", V11, 1),
            Self::Earlier => {
                crate::compat::old_skill(name.strip_prefix("lumathesis-").unwrap_or(""))
            }
        })
    }
    fn receipt(self) -> String {
        match self {
            Self::Current => STAMP.to_owned(),
            Self::V11 | Self::Earlier => format!(".{V11}-receipt.json"),
        }
    }
    fn entries(self) -> impl Iterator<Item = String> {
        self.directories().into_iter().chain([self.receipt()])
    }
}

fn receipt(dir: &Path) -> Result<Option<Layout>> {
    ensure!(!dir.is_symlink(), "invalid skill directory");
    let mut found = None;
    for layout in [Layout::Current, Layout::V11] {
        let path = dir.join(layout.receipt());
        ensure!(!path.is_symlink(), "invalid skill receipt");
        if path.try_exists()? {
            ensure!(
                path.is_file() && found.is_none(),
                "invalid or conflicting skill receipts"
            );
            found = Some(layout);
        }
    }
    Ok(found)
}

fn index(dir: &Path, layout: Layout) -> Result<Value> {
    let mut map = BTreeMap::new();
    for name in layout.directories() {
        let root = dir.join(&name);
        ensure!(
            root.join("SKILL.md").is_file(),
            "missing managed skill file"
        );
        for item in WalkDir::new(&root).follow_root_links(false) {
            let e = item?;
            ensure!(
                e.file_type().is_dir() || e.file_type().is_file(),
                "unexpected link or special file in a managed skill"
            );
            if e.file_type().is_file() {
                let rel = e
                    .path()
                    .strip_prefix(dir)?
                    .to_str()
                    .context("non UTF-8 name")?
                    .replace('\\', "/");
                map.insert(rel, sha(e.path())?);
            }
        }
    }
    Ok(json!(map))
}
fn verify(dir: &Path) -> Result<(Layout, Value)> {
    let mut layout = receipt(dir)?.context("no managed installation")?;
    let stamp = load(&dir.join(layout.receipt()))
        .map_err(|_| anyhow::anyhow!("unreadable skill receipt"))?;
    if layout == Layout::V11
        && stamp["files"]
            .get(format!("{}/SKILL.md", crate::compat::old_skill("")))
            .is_some()
    {
        layout = Layout::Earlier;
    }
    ensure!(
        stamp["files"] == index(dir, layout)?,
        "skill files changed, preserving local changes"
    );
    Ok((layout, stamp))
}
fn stage(dir: &Path) -> Result<()> {
    for (path, text) in FILES {
        save(&dir.join(path), text)?;
    }
    save(&dir.join("lumathesis/LICENSE"), include_str!("../LICENSE"))?;
    save_json(
        &dir.join(STAMP),
        &json!({"version":env!("CARGO_PKG_VERSION"),"files":index(dir, Layout::Current)?}),
    )
}
fn check_destination(dst: &Path, incoming: Layout, outgoing: Option<Layout>) -> Result<()> {
    for name in incoming.entries() {
        if outgoing.is_some_and(|layout| layout.entries().any(|item| item == name)) {
            continue;
        }
        let path = dst.join(name);
        ensure!(
            !path.is_symlink() && !path.try_exists()?,
            "skill destination already exists"
        );
    }
    Ok(())
}

fn move_all(src: &Path, dst: &Path, layout: Layout) -> Result<()> {
    check_destination(dst, layout, None)?;
    let names = layout.entries();
    let mut moved = vec![];
    for name in names {
        if let Err(e) = fs::rename(src.join(&name), dst.join(&name)) {
            for done in moved.iter().rev() {
                fs::rename(dst.join(done), src.join(done))?;
            }
            return Err(e.into());
        }
        moved.push(name);
    }
    Ok(())
}
fn lock(file: &Path) -> Result<fs::File> {
    ensure!(
        !file.is_symlink() && (!file.try_exists()? || file.is_file()),
        "invalid skills lock"
    );
    let f = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(file)?;
    fs2::FileExt::try_lock_exclusive(&f)?;
    Ok(f)
}

impl Command {
    pub fn run(self) -> Result<bool> {
        let root = match &self {
            Self::List => {
                for n in NAMES {
                    println!("{n}");
                }
                return Ok(true);
            }
            Self::Install { root }
            | Self::Verify { root }
            | Self::Rollback { root }
            | Self::Uninstall { root }
            | Self::Update { root } => root,
        };
        if matches!(self, Self::Install { .. }) {
            fs::create_dir_all(root)?;
        }
        ensure!(
            root.is_dir() && !root.is_symlink(),
            "choose an existing skills directory"
        );
        if matches!(self, Self::Verify { .. }) {
            let (layout, stamp) = verify(root)?;
            let report = if layout != Layout::Current {
                json!({"version":stamp["version"], "verified":true,"upgrade_available":true,"skills":NAMES.len()})
            } else {
                stamp
            };
            println!("{}", serde_json::to_string_pretty(&report)?);
            return Ok(true);
        }
        let _lock = lock(&root.join(".lumathesis.lock"))?;
        let backup = root.join(BACKUP);
        let prior_backup = root.join(format!(".{V11}-backup"));
        let old_lock = root.join(format!(".{V11}.lock"));
        // Serialize with previous installers when working in an old host.
        let _prior_lock = if old_lock.try_exists()?
            || root.join(Layout::V11.receipt()).try_exists()?
            || prior_backup.try_exists()?
            || backup.join(Layout::V11.receipt()).try_exists()?
        {
            Some(lock(&old_lock)?)
        } else {
            None
        };
        let rolling = matches!(self, Self::Rollback { .. });
        let installing = matches!(self, Self::Install { .. });
        let removing = matches!(self, Self::Uninstall { .. });
        let have_old = receipt(root)?.is_some();
        ensure!(
            !installing || !have_old,
            "managed skills already installed, use update"
        );
        ensure!(!backup.is_symlink(), "invalid backup directory");
        let outgoing = if !installing && (!rolling || have_old) {
            Some(verify(root)?.0)
        } else {
            None
        };
        // Prefer the current backup. Leave older, pre-upgrade backups alone
        // unless rollback was requested for an older managed installation.
        let recovery = if rolling && !backup.try_exists()? && outgoing != Some(Layout::Current) {
            &prior_backup
        } else {
            &backup
        };
        let incoming = if rolling {
            verify(recovery)?.0
        } else {
            if !installing && backup.try_exists()? {
                verify(&backup)?;
            }
            Layout::Current
        };
        if !removing {
            check_destination(root, incoming, outgoing)?;
        }
        if rolling && outgoing.is_none() {
            move_all(recovery, root, incoming)?;
            fs::remove_dir(recovery)?;
            println!("Updated {}", root.display());
            return Ok(true);
        }
        let scratch = tempfile::Builder::new()
            .prefix(".lumathesis-")
            .tempdir_in(root)?;
        let new = scratch.path().join("incoming");
        fs::create_dir(&new)?;
        let old = scratch.path().join("previous");
        fs::create_dir(&old)?;
        if !rolling && !removing {
            stage(&new)?;
            verify(&new)?;
        }
        if let Some(layout) = outgoing {
            // Keep the recovery directory on disk if a later rename fails.
            let temp = scratch.keep();
            move_all(root, &old, layout)?;
            let source = if rolling { recovery } else { &new };
            if !removing && let Err(e) = move_all(source, root, incoming) {
                move_all(&old, root, layout)?;
                bail!("{e}. Previous release restored.");
            }
            if recovery.exists() {
                fs::rename(recovery, temp.join("older"))?;
            }
            fs::rename(old, &backup)?;
            // The previous backup may contain user files. Retain it for recovery.
            if temp.join("older").exists() && !rolling {
                eprintln!(
                    "Archived earlier backup at {}",
                    temp.join("older").display()
                );
            } else {
                let _ = fs::remove_dir(temp.join("older"));
                let _ = fs::remove_dir(new);
                let _ = fs::remove_dir(temp);
            }
        } else {
            move_all(&new, root, incoming)?;
        }
        println!("Updated {}", root.display());
        Ok(true)
    }
}
