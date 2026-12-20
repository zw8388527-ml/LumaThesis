use super::*;
use std::{
    io::Write,
    os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt, symlink},
    process::Command,
};

// System account lookup uses the platform's id(1), never an inherited PATH.
fn uid(name: Option<&str>) -> Result<u32> {
    let out = Command::new("/usr/bin/id").arg("-u").args(name).output()?;
    ensure!(out.status.success(), "unknown startup account");
    Ok(std::str::from_utf8(&out.stdout)?.trim().parse()?)
}

pub(super) fn account(target: &Target, user: Option<&str>) -> Result<String> {
    match target.scope {
        Scope::Login => {
            ensure!(user.is_none(), "--user is only available for machine boot");
            let n = uid(None)?;
            ensure!(n != 0, "refusing to run login watcher as root");
            Ok(n.to_string())
        }
        Scope::Boot => {
            let name =
                user.context("--scope boot requires --user with the project owner's login")?;
            ensure!(
                name.len() <= 64
                    && name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)),
                "invalid login name"
            );
            let n = uid(Some(name))?;
            ensure!(
                n != 0
                    && target.output.metadata()?.uid() == n
                    && target
                        .output
                        .parent()
                        .context("missing parent")?
                        .metadata()?
                        .uid()
                        == n,
                "boot watcher must run as the non-root project owner"
            );
            Ok(format!("{name}:{n}"))
        }
    }
}

pub(super) fn check_identity(account: &str) -> Result<()> {
    let expected: u32 = account.rsplit(':').next().unwrap().parse()?;
    ensure!(
        expected != 0 && uid(None)? == expected,
        "unexpected startup account"
    );
    Ok(())
}

#[cfg(any(target_os = "macos", test))]
fn plist(job: &Job, label: &str) -> String {
    let escape = |s: &str| quick_xml::escape::escape(s).into_owned();
    let user = job.account.split_once(':').map_or(String::new(), |(s, _)| {
        format!("<key>UserName</key><string>{}</string>\n", escape(s))
    });
    let args = std::iter::once(&job.exe)
        .chain(job.args.iter())
        .map(|s| format!("  <string>{}</string>\n", escape(s)))
        .collect::<String>();
    let body = format!(
        r#"<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
<key>Label</key><string>{label}</string>
{user}<key>ProgramArguments</key>
<array>
{args}</array>
<key>RunAtLoad</key><true/>
<key>ProcessType</key><string>Background</string>
</dict>
</plist>
"#
    );
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- {label} {} -->\n{body}",
        digest(body.as_bytes())
    )
}

#[cfg(any(not(target_os = "macos"), test))]
fn unit(job: &Job, label: &str, target: &str) -> String {
    // systemd still expands $ and % inside quotes. No shell interprets this line.
    let args = std::iter::once(&job.exe)
        .chain(job.args.iter())
        .map(|s| {
            format!(
                "\"{}\"",
                s.replace('\\', "\\\\")
                    .replace('"', "\\\"")
                    .replace('$', "$$")
                    .replace('%', "%%")
            )
        })
        .collect::<Vec<_>>()
        .join(" ");
    let user = job
        .account
        .split_once(':')
        .map_or(String::new(), |(s, _)| format!("User={s}\n"));
    let online = if !user.is_empty() && job.args.iter().any(|arg| arg == "--allow-network") {
        "Wants=network-online.target\nAfter=network-online.target\n"
    } else {
        ""
    };
    let body = format!(
        "[Unit]\nDescription=LumaThesis Biber watcher {label}\n{online}\n[Service]\nType=exec\n{user}ExecStart={args}\nUMask=0077\nNoNewPrivileges=yes\n\n[Install]\nWantedBy={target}\n"
    );
    format!("# {label} {}\n{body}", digest(body.as_bytes()))
}

struct Location {
    label: String,
    path: PathBuf,
    link: Option<PathBuf>,
}

#[cfg(not(target_os = "macos"))]
fn system_target(scope: Scope) -> &'static str {
    if scope == Scope::Boot {
        "multi-user.target"
    } else {
        "default.target"
    }
}

fn location(t: &Target, label: String) -> Result<Location> {
    let home = || {
        env::var_os("HOME")
            .map(PathBuf::from)
            .context("user home unavailable")
    };
    #[cfg(target_os = "macos")]
    let (path, link) = {
        let dir = if t.scope == Scope::Boot {
            PathBuf::from("/Library/LaunchDaemons")
        } else {
            home()?.join("Library/LaunchAgents")
        };
        (dir.join(format!("{label}.plist")), None)
    };
    #[cfg(not(target_os = "macos"))]
    let (path, link) = {
        let dir = if t.scope == Scope::Boot {
            PathBuf::from("/etc/systemd/system")
        } else {
            env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .unwrap_or(home()?.join(".config"))
                .join("systemd/user")
        };
        let name = format!("{label}.service");
        (
            dir.join(&name),
            Some(
                dir.join(format!("{}.wants", system_target(t.scope)))
                    .join(name),
            ),
        )
    };
    ensure!(path.is_absolute(), "expected absolute service directory");
    Ok(Location { label, path, link })
}

// Only check the old service's presence. Do not read, enable or remove it.
pub(super) fn legacy_registered(target: &Target) -> Result<bool> {
    let old = location(target, target.label_for(crate::compat::V11)?)?;
    for path in std::iter::once(old.path).chain(old.link) {
        match path.symlink_metadata() {
            Ok(_) => return Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(false)
}

fn permissions(t: &Target) -> Result<()> {
    ensure!(
        (uid(None)? == 0) == (t.scope == Scope::Boot),
        "machine boot installation needs an administrator, login jobs require a normal user"
    );
    Ok(())
}

fn prepare_parent(path: &Path) -> Result<&Path> {
    let dir = path.parent().context("missing service directory")?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(if uid(None)? == 0 { 0o755 } else { 0o700 })
        .create(dir)?;
    let meta = dir.symlink_metadata()?;
    ensure!(
        meta.is_dir() && meta.uid() == uid(None)? && meta.mode() & 0o022 == 0,
        "unsafe service directory"
    );
    Ok(dir)
}

fn link_target(path: &Path) -> PathBuf {
    Path::new("..").join(path.file_name().expect("generated file name"))
}

pub(super) fn register(target: &Target, job: &Job, install: bool) -> Result<Value> {
    let Location { label, path, link } = location(target, target.label()?)?;
    #[cfg(target_os = "macos")]
    let text = plist(job, &label);
    #[cfg(not(target_os = "macos"))]
    let text = unit(job, &label, system_target(target.scope));
    if install {
        permissions(target)?;
        let parent = prepare_parent(&path)?;
        if let Some(l) = link.as_ref() {
            prepare_parent(l)?;
        }
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        file.write_all(text.as_bytes())?;
        file.as_file().set_permissions(fs::Permissions::from_mode(
            if target.scope == Scope::Boot {
                0o644
            } else {
                0o600
            },
        ))?;
        file.as_file().sync_all()?;
        let saved = file
            .persist_noclobber(&path)
            .context("service exists or cannot be installed")?;
        if let Some(l) = link.as_ref()
            && let Err(error) = symlink(link_target(&path), l)
        {
            let before = saved.metadata()?;
            let after = path.symlink_metadata()?;
            if before.dev() == after.dev() && before.ino() == after.ino() {
                fs::remove_file(&path)?;
            }
            return Err(error)
                .context("cannot enable service without overwriting an existing link");
        }
    }
    Ok(json!({"file":path,"wants":link,"configuration":text}))
}

pub(super) fn inspect(target: &Target, uninstall: bool) -> Result<Value> {
    let Location { label, path, link } = location(target, target.label()?)?;
    if uninstall {
        permissions(target)?;
    }
    let has_link = if let Some(l) = link.as_ref() {
        match fs::read_link(l) {
            Ok(actual) => {
                ensure!(actual == link_target(&path), "unrelated enablement link");
                true
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            Err(e) => return Err(e.into()),
        }
    } else {
        false
    };
    let exists = match path.symlink_metadata() {
        Ok(m) => {
            ensure!(
                m.is_file()
                    && m.nlink() == 1
                    && m.len() <= 512 << 10
                    && m.uid()
                        == if target.scope == Scope::Boot {
                            0
                        } else {
                            uid(None)?
                        },
                "unrelated service file"
            );
            let raw = fs::read_to_string(&path)?;
            #[cfg(target_os = "macos")]
            let raw = raw
                .strip_prefix("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n")
                .context("invalid startup plist")?;
            let (marker, body) = raw.split_once('\n').context("missing service identity")?;
            let sha = digest(body.as_bytes());
            let expected = if cfg!(target_os = "macos") {
                format!("<!-- {label} {sha} -->")
            } else {
                format!("# {label} {sha}")
            };
            ensure!(marker == expected, "unrelated or edited startup job");
            if uninstall {
                if let Some(l) = link.as_ref()
                    && has_link
                {
                    fs::remove_file(l)?;
                }
                let current = path.symlink_metadata()?;
                ensure!(
                    m.dev() == current.dev() && m.ino() == current.ino(),
                    "startup file changed"
                );
                fs::remove_file(&path)?;
            }
            true
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            ensure!(!has_link, "enablement link without matching service");
            false
        }
        Err(e) => return Err(e.into()),
    };
    Ok(
        json!({"action":if uninstall {"uninstall"}else{"status"},"label":label,"scope":target.scope.name(),
        "registered":exists&&!uninstall,"configured":exists&&!uninstall&&(link.is_none()||has_link),
        "removed":exists&&uninstall,"file":path,"wants":link}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_managers_get_a_single_unprivileged_command_with_literal_arguments() {
        let job = Job {
            exe: "/opt/Q & T/bin/qt".into(),
            args: vec!["biber-watch".into(), "a b $HOME %i \\\"".into()],
            account: "author:503".into(),
            inputs: String::new(),
            env: BTreeMap::new(),
        };
        let xml = plist(&job, "demo");
        assert!(xml.contains("<key>UserName</key><string>author</string>"));
        assert!(xml.contains("Q &amp; T"));
        let s = unit(&job, "demo", "multi-user.target");
        assert!(s.contains("User=author\n"));
        assert!(s.contains("WantedBy=multi-user.target"));
        assert!(!s.contains("network-online"));
        let mut net = job;
        net.args.push("--allow-network".into());
        let online = unit(&net, "demo", "multi-user.target");
        assert!(online.contains("Wants=network-online.target\nAfter=network-online.target\n"));
        net.account = "503".into();
        assert!(!unit(&net, "demo", "default.target").contains("network-online"));
        assert!(s.contains(r#""a b $$HOME %%i \\\"""#));
    }
}
