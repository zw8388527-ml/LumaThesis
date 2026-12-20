//! Register a supervised Biber watcher for the next login or machine boot.
//! No direct service activation, privilege escalation, password or network request.
//! The native manager receives explicit arguments and an approval digest, never
//! a command from the manuscript or a mutable sidecar in its directory.
use super::daemon::Start;
use crate::service::files;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as native;
#[cfg(any(windows, test))]
mod windows;
#[cfg(windows)]
use windows as native;

#[derive(clap::Subcommand)]
pub enum Startup {
    /// Validate the import and print exactly what would run. Does not register a job.
    Plan(Setup),
    /// Register for next login, or explicitly select machine boot. Does not start now.
    Install(Setup),
    /// Inspect the registration. Use biber-watch status for live process state.
    Status(Target),
    /// Remove only the matching registration. Stop the running watcher separately.
    Uninstall(Target),
    /// Native service-manager entry point. Runs in the foreground under its supervision.
    Run {
        #[command(flatten)]
        setup: Setup,
        #[arg(long)]
        approval: String,
    },
}

#[derive(Clone, Copy, clap::ValueEnum, PartialEq, Eq)]
enum Scope {
    Login,
    Boot,
}
impl Scope {
    fn name(self) -> &'static str {
        match self {
            Self::Login => "login",
            Self::Boot => "boot",
        }
    }
}

#[derive(clap::Args)]
pub struct Target {
    #[arg(long)]
    output: PathBuf,
    #[arg(long, value_enum, default_value = "login")]
    scope: Scope,
}

#[derive(clap::Args)]
pub struct Setup {
    #[command(flatten)]
    start: Start,
    #[arg(long, value_enum, default_value = "login")]
    scope: Scope,
    /// Machine boot only. Unix project owner (never root), or LocalService on Windows.
    #[arg(long)]
    user: Option<String>,
    /// Trusted tool directory, repeat for multiple locations. Required with --rebuild.
    #[arg(long, requires = "rebuild")]
    tool_path: Vec<PathBuf>,
    /// Explicit Tectonic cache directory. User cache is the default.
    #[arg(long, requires = "rebuild")]
    tectonic_cache: Option<PathBuf>,
    /// Explicit Biber PAR directory. Use a private directory per account.
    #[arg(long, requires = "rebuild")]
    par_tmp: Option<PathBuf>,
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn string(path: &Path) -> Result<String> {
    let s = path.to_str().context("startup paths require UTF-8")?;
    #[cfg(windows)]
    let s = s.strip_prefix(r"\\?\").unwrap_or(s);
    ensure!(
        !s.chars().any(char::is_control),
        "control character in startup path"
    );
    #[cfg(windows)]
    ensure!(
        s.as_bytes().get(1) == Some(&b':') && !s.contains(['%', '"']),
        "expected a local Windows drive path without expansion"
    );
    Ok(s.to_owned())
}

fn absolute(file: &Path) -> Result<PathBuf> {
    // Resolve the parent, retaining the final component for files::open's
    // no-symlinks check. The parent may be a relative path at install time.
    let dir = file
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = file
        .file_name()
        .and_then(|n| n.to_str())
        .context("missing startup filename")?;
    files::relative_path(name)?;
    let resolved = match dir.canonicalize() {
        Ok(d) => d.join(name),
        // Keep an already canonical absolute registration address usable for
        // cleanup if the manuscript directory has been deleted or moved.
        Err(e)
            if e.kind() == std::io::ErrorKind::NotFound
                && file.is_absolute()
                && !file
                    .components()
                    .any(|x| matches!(x, std::path::Component::ParentDir)) =>
        {
            file.to_owned()
        }
        Err(e) => return Err(e.into()),
    };
    Ok(PathBuf::from(string(&resolved)?))
}

fn checksum(mut f: fs::File) -> Result<String> {
    let mut hash = Sha256::new();
    std::io::copy(&mut f, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

fn args(start: &Start) -> Result<Vec<String>> {
    let r = &start.refresh;
    ensure!(r.restore.is_none(), "restoration cannot run as a service");
    let mut args = vec![
        string(&r.input)?,
        "--output".into(),
        string(&r.output)?,
        "--pins".into(),
        string(&r.pins)?,
        "--watch-seconds".into(),
        start.watch_seconds.to_string(),
    ];
    if let Some(n) = start.cycles {
        args.extend(["--cycles".into(), n.to_string()]);
    }
    for (yes, flag) in [
        (r.allow_network, "--allow-network"),
        (r.follow_updates, "--follow-updates"),
        (r.allow_github_fake_ip, "--allow-github-fake-ip"),
        (r.rebuild, "--rebuild"),
        (r.allow_engine, "--allow-engine"),
    ] {
        if yes {
            args.push(flag.into());
        }
    }
    for include in &r.include {
        ensure!(
            !include.chars().any(char::is_control),
            "control character in include"
        );
        args.extend(["--include".into(), include.clone()]);
    }
    Ok(args)
}

// A new, validated active revision must not invalidate next boot. Pin all
// immutable inputs and the executable, leaving active snapshot checks to Session.
pub(super) fn approval(start: &Start) -> Result<String> {
    let r = &start.refresh;
    let mut inputs = BTreeMap::new();
    let dir = r.output.parent().context("expected an absolute output")?;
    for path in [&r.input, &r.pins, &r.output.with_extension("biber.json")] {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .context("missing filename")?;
        inputs.insert(
            string(path)?,
            checksum(files::open(path.parent().context("missing parent")?, name)?)?,
        );
    }
    for file in &r.include {
        inputs.insert(string(&dir.join(file))?, checksum(files::open(dir, file)?)?);
    }
    let exe = env::current_exe()?.canonicalize()?;
    Ok(digest(&serde_json::to_vec(&(
        string(&exe)?,
        checksum(fs::File::open(exe)?)?,
        args(start)?,
        inputs,
    ))?))
}

struct Job {
    exe: String,
    args: Vec<String>,
    account: String,
    inputs: String,
    env: BTreeMap<String, String>,
}

fn add_dir(dir: &Path) -> Result<String> {
    ensure!(
        dir.is_absolute() && dir.is_dir(),
        "tool and cache directories must be absolute existing directories"
    );
    string(&dir.canonicalize()?)
}

impl Setup {
    fn prepare(&mut self) -> Result<(Target, Job)> {
        let r = &mut self.start.refresh;
        r.input = absolute(&r.input)?;
        r.output = absolute(&r.output)?;
        r.pins = absolute(&r.pins)?;
        let target = Target {
            output: r.output.clone(),
            scope: self.scope,
        };
        let account = native::account(&target, self.user.as_deref())?;
        let mut env = BTreeMap::new();
        let mut launch = vec![
            "biber-watch".into(),
            "startup".into(),
            "run".into(),
            "--scope".into(),
            self.scope.name().into(),
        ];
        if let Some(user) = &self.user {
            launch.extend(["--user".into(), user.clone()]);
        }
        if r.rebuild {
            ensure!(
                !self.tool_path.is_empty() && self.tool_path.len() <= 32,
                "provide --tool-path for trusted rebuild executables"
            );
            let mut dirs = Vec::new();
            for tool in &self.tool_path {
                let path = add_dir(tool)?;
                launch.extend(["--tool-path".into(), path.clone()]);
                dirs.push(path);
            }
            #[cfg(unix)]
            dirs.extend(["/usr/bin".into(), "/bin".into()]);
            #[cfg(windows)]
            dirs.push(string(&native::system_dir()?)?);
            env.insert(
                "PATH".into(),
                env::join_paths(dirs)?
                    .into_string()
                    .map_err(|_| anyhow::anyhow!("invalid PATH"))?,
            );
            for (path, flag, key) in [
                (
                    &self.tectonic_cache,
                    "--tectonic-cache",
                    "TECTONIC_CACHE_DIR",
                ),
                (&self.par_tmp, "--par-tmp", "PAR_GLOBAL_TMPDIR"),
            ] {
                if let Some(path) = path {
                    let path = add_dir(path)?;
                    launch.extend([flag.into(), path.clone()]);
                    env.insert(key.into(), path);
                }
            }
        }
        launch.extend(args(&self.start)?);
        let inputs = approval(&self.start)?;
        let expected = digest(&serde_json::to_vec(&(&inputs, &account, &launch, &env))?);
        launch.extend(["--approval".into(), expected]);
        Ok((
            target,
            Job {
                exe: string(&env::current_exe()?.canonicalize()?)?,
                args: launch,
                account,
                inputs,
                env,
            },
        ))
    }
}

impl Target {
    fn label(&self) -> Result<String> {
        self.label_for("lumathesis")
    }

    fn label_for(&self, namespace: &str) -> Result<String> {
        ensure!(
            self.output
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("tex")),
            "expected a .tex output"
        );
        let path = string(&absolute(&self.output)?)?;
        #[cfg(windows)]
        let path = path.to_lowercase();
        Ok(format!(
            "org.{namespace}.biber.{}.{}",
            self.scope.name(),
            &digest(path.as_bytes())[..32]
        ))
    }
}

impl Startup {
    pub fn run(self) -> Result<bool> {
        let install = matches!(self, Self::Install(_));
        let uninstall = matches!(self, Self::Uninstall(_));
        let report = match self {
            Self::Plan(mut setup) | Self::Install(mut setup) => {
                let (target, job) = setup.prepare()?;
                setup.start.refresh.preflight()?;
                ensure!(
                    approval(&setup.start)? == job.inputs,
                    "source changed during startup approval"
                );
                if install {
                    ensure!(
                        !native::legacy_registered(&target)?,
                        "a previous version has a startup registration for this output; stop the watcher and uninstall the registration with that version first"
                    );
                }
                let native = native::register(&target, &job, install)?;
                json!({"action":if install {"installed"}else{"plan"},"scope":target.scope.name(),
                    "label":target.label()?,"executable":job.exe,"arguments":job.args,
                    "environment":job.env,"account":job.account,"native":native})
            }
            Self::Status(target) => {
                let mut status = native::inspect(&target, false)?;
                status["legacy_registered"] = json!(native::legacy_registered(&target)?);
                status
            }
            Self::Uninstall(target) => native::inspect(&target, uninstall)?,
            Self::Run {
                mut setup,
                approval: expected,
            } => {
                let (target, job) = setup.prepare()?;
                ensure!(
                    job.args.last() == Some(&expected),
                    "startup approval changed, review and re-register"
                );
                native::check_identity(&job.account)?;
                if setup.start.refresh.rebuild {
                    // Never mutate the environment of a process with live threads.
                    let mut cmd = std::process::Command::new(&job.exe);
                    let mut matched = true;
                    for k in ["PATH", "TECTONIC_CACHE_DIR", "PAR_GLOBAL_TMPDIR"] {
                        let want = job.env.get(k);
                        matched &= env::var_os(k) == want.map(OsString::from);
                        if let Some(v) = want {
                            cmd.env(k, v);
                        } else {
                            cmd.env_remove(k);
                        }
                    }
                    if !matched {
                        cmd.args(&job.args);
                        #[cfg(unix)]
                        {
                            use std::os::unix::process::CommandExt;
                            return Err(cmd.exec().into());
                        }
                        #[cfg(windows)]
                        return Ok(cmd.status()?.success());
                    }
                }
                let launch = json!({"scope":target.scope.name(), "label":target.label()?,
                    "account":job.account});
                return setup.start.supervised(&job.inputs, launch);
            }
        };
        println!("{}", serde_json::to_string_pretty(&report)?);
        Ok(true)
    }
}
