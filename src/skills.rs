//! Only manage the six exact skill directories recorded in our installation receipt.
use crate::{load, save, save_json, sha};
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
    "quilltrace",
    "quilltrace-study",
    "quilltrace-writing",
    "quilltrace-figures",
    "quilltrace-review",
    "quilltrace-deliver",
];
const STAMP: &str = ".quilltrace-receipt.json";
const BACKUP: &str = ".quilltrace-backup";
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
// Derive paths only from these two fixed allowlists. Never take a
// destination directory from an installation receipt.
fn directories(prior: bool) -> [String; 6] {
    NAMES.map(|name| {
        if prior {
            crate::compat::old_skill(name.strip_prefix("quilltrace-").unwrap_or(""))
        } else {
            name.to_owned()
        }
    })
}
fn is_prior(stamp: &Value) -> bool {
    stamp["files"]
        .get(format!("{}/SKILL.md", crate::compat::old_skill("")))
        .is_some()
}
fn index(dir: &Path, prior: bool) -> Result<Value> {
    let mut map = BTreeMap::new();
    for name in directories(prior) {
        let root = dir.join(&name);
        ensure!(
            root.join("SKILL.md").is_file(),
            "missing managed skill file"
        );
        for item in WalkDir::new(&root).follow_root_links(false) {
            let e = item?;
            ensure!(
                !e.file_type().is_symlink(),
                "unexpected symlink {}",
                e.path().display()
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
fn verify(dir: &Path) -> Result<Value> {
    ensure!(
        !dir.is_symlink() && !dir.join(STAMP).is_symlink(),
        "installation cannot be a symlink"
    );
    let stamp = load(&dir.join(STAMP)).context("no managed QuillTrace installation")?;
    ensure!(
        stamp["files"] == index(dir, is_prior(&stamp))?,
        "skill files changed, preserving local changes"
    );
    Ok(stamp)
}
fn stage(dir: &Path) -> Result<()> {
    for (path, text) in FILES {
        save(&dir.join(path), text)?;
    }
    save(&dir.join("quilltrace/LICENSE"), include_str!("../LICENSE"))?;
    save_json(
        &dir.join(STAMP),
        &json!({"version":env!("CARGO_PKG_VERSION"),"files":index(dir, false)?}),
    )
}
fn move_all(src: &Path, dst: &Path) -> Result<()> {
    let prior = is_prior(&load(&src.join(STAMP))?);
    let names = directories(prior).into_iter().chain([STAMP.to_owned()]);
    for name in names.clone() {
        ensure!(
            !dst.join(&name).try_exists()? && !dst.join(&name).is_symlink(),
            "refusing to overwrite {}",
            dst.join(&name).display()
        )
    }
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
            let stamp = verify(root)?;
            let report = if is_prior(&stamp) {
                json!({"version":stamp["version"], "verified":true,"upgrade_available":true,"skills":NAMES.len()})
            } else {
                stamp
            };
            println!("{}", serde_json::to_string_pretty(&report)?);
            return Ok(true);
        }
        ensure!(
            !root.join(".quilltrace.lock").is_symlink(),
            "invalid skills lock"
        );
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(root.join(".quilltrace.lock"))?;
        fs2::FileExt::try_lock_exclusive(&lock)?;
        let backup = root.join(BACKUP);
        let scratch = tempfile::Builder::new()
            .prefix(".quilltrace-")
            .tempdir_in(root)?;
        let new = scratch.path().join("incoming");
        fs::create_dir(&new)?;
        let old = scratch.path().join("previous");
        fs::create_dir(&old)?;
        let rolling = matches!(self, Self::Rollback { .. });
        let have_old = root.join(STAMP).exists();
        ensure!(!backup.is_symlink(), "invalid backup directory");
        if !rolling && have_old && matches!(self, Self::Update { .. }) && is_prior(&verify(root)?) {
            for name in NAMES {
                ensure!(
                    !root.join(name).try_exists()? && !root.join(name).is_symlink(),
                    "existing {name} directory blocks upgrade"
                );
            }
        }
        if rolling {
            verify(&backup)?;
        } else if !matches!(self, Self::Uninstall { .. }) {
            stage(&new)?;
            verify(&new)?;
        }
        if !matches!(self, Self::Install { .. }) && (!rolling || have_old) {
            verify(root)?;
            if backup.exists() && !rolling {
                verify(&backup)?;
            }
            // Keep the recovery directory on disk if a later rename fails.
            let temp = scratch.keep();
            move_all(root, &old)?;
            let source = if rolling { &backup } else { &new };
            if !matches!(self, Self::Uninstall { .. })
                && let Err(e) = move_all(source, root)
            {
                move_all(&old, root)?;
                bail!("{e}. Previous release restored.");
            }
            if backup.exists() {
                fs::rename(&backup, temp.join("older"))?;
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
        } else if rolling {
            move_all(&backup, root)?;
            fs::remove_dir(backup)?;
        } else {
            move_all(&new, root)?;
        }
        println!("Updated {}", root.display());
        Ok(true)
    }
}
