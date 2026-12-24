//! Publish files staged on the destination filesystem as one recoverable batch.
use anyhow::{Context, Result, ensure};
use std::{
    collections::HashSet,
    fs, io,
    path::{Component, Path, PathBuf},
};

fn metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    match path.symlink_metadata() {
        Ok(m) => {
            ensure!(!m.is_symlink(), "Refusing symlink: {}", path.display());
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                ensure!(
                    m.file_attributes() & 0x400 == 0,
                    "Refusing reparse point: {}",
                    path.display()
                );
            }
            Ok(Some(m))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub(crate) fn directory_exists(path: &Path) -> Result<bool> {
    let Some(m) = metadata(path)? else {
        return Ok(false);
    };
    ensure!(m.is_dir(), "Expected directory: {}", path.display());
    Ok(true)
}

fn file_exists(path: &Path) -> Result<bool> {
    let Some(m) = metadata(path)? else {
        return Ok(false);
    };
    ensure!(m.is_file(), "Expected regular file: {}", path.display());
    // A multiply linked destination may also be an input under an unrelated name.
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(m.nlink() == 1, "Refusing hard link: {}", path.display());
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
        };
        let file = fs::File::open(path)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: file owns the handle and info is writable for the entire call.
        let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) };
        ensure!(
            ok != 0 && info.nNumberOfLinks == 1,
            "Invalid file or hard link: {}",
            path.display()
        );
    }
    Ok(true)
}

// Resolve the existing prefix even when the leaf or its parent hasn't been created.
fn resolved(path: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let mut parent = absolute.as_path();
    while !parent.try_exists()? {
        ensure!(!parent.is_symlink(), "Broken symlink: {}", parent.display());
        parent = parent.parent().context("Invalid path")?;
    }
    let mut base = parent.canonicalize()?;
    for component in absolute.strip_prefix(parent)?.components() {
        if component == Component::ParentDir {
            base.pop();
        } else {
            base.push(component);
            // A missing component followed by .. can lead back to a real link.
            if base.is_symlink() {
                base = base.canonicalize()?;
            }
        }
    }
    // A missing leaf has no on-disk spelling to canonicalize. Guard against
    // case aliases on the usual case-insensitive filesystems.
    #[cfg(any(windows, target_os = "macos"))]
    if !base.try_exists()? {
        base.as_mut_os_str().make_ascii_lowercase();
    }
    Ok(base)
}

pub(crate) fn preflight(root: &Path, names: &[PathBuf], inputs: &[PathBuf]) -> Result<()> {
    let mut reserved = inputs
        .iter()
        .map(|p| resolved(p))
        .collect::<Result<HashSet<_>>>()?;
    for name in names {
        // The user-selected root can have aliases. Never follow a link in a
        // subdirectory managed by the publisher (assets or review).
        let parent = name.parent().context("Invalid output name")?;
        if !parent.as_os_str().is_empty() {
            directory_exists(&root.join(parent))?;
        }
        let path = root.join(name);
        file_exists(&path)?;
        ensure!(
            reserved.insert(resolved(&path)?),
            "Output would overwrite input or another output: {}",
            path.display()
        );
    }
    Ok(())
}

enum Undo {
    Restore(PathBuf, PathBuf),
    RemoveFile(PathBuf),
    RemoveDir(PathBuf),
}

impl Undo {
    fn apply(self) -> io::Result<()> {
        match self {
            Self::Restore(backup, dest) => fs::rename(backup, dest),
            Self::RemoveFile(dest) => fs::remove_file(dest),
            Self::RemoveDir(dir) => fs::remove_dir(dir),
        }
    }
}

// Names are relative to both directories. Only create a missing direct child
// (assets or review), and remove it on failure only if we created it.
pub(crate) fn commit(root: &Path, stage: &Path, names: &[PathBuf]) -> Result<()> {
    for name in names {
        let src = stage.join(name);
        ensure!(
            directory_exists(src.parent().unwrap())? && file_exists(&src)?,
            "Missing staged file: {}",
            name.display()
        );
        let dest = root.join(name);
        directory_exists(dest.parent().unwrap())?;
        file_exists(&dest)?;
    }

    let backups = tempfile::tempdir_in(root)?;
    let mut undo = Vec::new();
    let result = names
        .iter()
        .enumerate()
        .try_for_each(|(index, name)| -> Result<()> {
            let dest = root.join(name);
            let parent = dest.parent().unwrap();
            if !directory_exists(parent)? {
                fs::create_dir(parent)?;
                undo.push(Undo::RemoveDir(parent.to_owned()));
            }
            let existed = file_exists(&dest)?;
            if existed {
                let backup = backups.path().join(index.to_string());
                fs::rename(&dest, &backup)?;
                undo.push(Undo::Restore(backup, dest.clone()));
            }
            #[cfg(test)]
            fail_if_requested(&dest, index)?;
            fs::rename(stage.join(name), &dest)
                .with_context(|| format!("Publishing {}", dest.display()))?;
            if !existed {
                undo.push(Undo::RemoveFile(dest));
            }
            Ok(())
        });
    if let Err(error) = result {
        let mut failures = Vec::new();
        for action in undo.into_iter().rev() {
            if let Err(e) = action.apply() {
                failures.push(e.to_string());
            }
        }
        if !failures.is_empty() {
            return Err(error.context(format!(
                "Rollback incomplete ({}), backups retained in {}",
                failures.join(", "),
                backups.keep().display()
            )));
        }
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
thread_local! {
    static FAIL_AT: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn fail_commit_at(dir: &tempfile::TempDir, name: &str) {
    FAIL_AT.set(Some(dir.path().canonicalize().unwrap().join(name)));
}

#[cfg(test)]
fn fail_if_requested(dest: &Path, index: usize) -> Result<()> {
    if FAIL_AT.with_borrow(|p| p.as_deref() == Some(dest)) {
        FAIL_AT.set(None);
        anyhow::bail!(
            "injected commit failure after {index} successful file(s) at {}",
            dest.display()
        );
    }
    Ok(())
}
