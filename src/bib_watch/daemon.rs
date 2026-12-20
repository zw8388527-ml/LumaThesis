//! A single detached worker per imported output. The launcher approves one
//! concrete initial snapshot over a pipe. Control is local to the directory,
//! with a fresh lease and stop request per run. Never signal a PID from disk.
use super::{Refresh, Schedule};
use crate::service::files;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

const CONTRACT: &str = "lumathesis.biber-watch/1";
const HISTORY: usize = 16;
const TICK: Duration = Duration::from_millis(250);

#[derive(clap::Subcommand)]
pub enum Watch {
    /// Start an independent worker. Default: hourly offline verification.
    Start(Start),
    /// Read the latest result and check whether the worker still holds its lease.
    Status {
        #[arg(long)]
        output: PathBuf,
    },
    /// Request a cooperative stop, waiting for the current request to finish.
    Stop {
        #[arg(long)]
        output: PathBuf,
        #[arg(long, default_value_t=45, value_parser=clap::value_parser!(u64).range(1..=600))]
        wait_seconds: u64,
    },
    /// Plan, install, inspect or remove an opt-in boot or login registration.
    #[command(subcommand)]
    Startup(super::startup::Startup),
    #[command(hide = true)]
    Worker(Start),
}

#[derive(clap::Args)]
#[command(mut_arg("restore", |arg| arg.hide(true)))]
pub struct Start {
    #[command(flatten)]
    pub(super) refresh: Refresh,
    /// Delay after each completed check. Failures back off up to 8x.
    #[arg(long, default_value_t=3600, value_parser=clap::value_parser!(u64).range(30..=604800))]
    pub(super) watch_seconds: u64,
    /// Stop after this many attempts, including the immediate first check.
    #[arg(long, value_parser=clap::value_parser!(u64).range(1..))]
    pub(super) cycles: Option<u64>,
}

impl Watch {
    pub fn run(self) -> Result<bool> {
        let result = match self {
            Self::Status { output } => Control::new(&output)?.status()?,
            Self::Stop {
                output,
                wait_seconds,
            } => Control::new(&output)?.stop(wait_seconds)?,
            Self::Start(opts) => opts.launch()?,
            Self::Startup(command) => return command.run(),
            Self::Worker(opts) => return opts.worker(),
        };
        writeln!(
            io::stdout().lock(),
            "{}",
            serde_json::to_string_pretty(&result)?
        )?;
        Ok(true)
    }
}

struct Control {
    dir: PathBuf,
    output: String,
    state: PathBuf,
}

fn run_id(value: &Value) -> Result<Uuid> {
    Ok(Uuid::parse_str(
        value["run_id"].as_str().context("missing watch run ID")?,
    )?)
}

impl Control {
    fn new(output: &Path) -> Result<Self> {
        let dir = output
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .canonicalize()?;
        ensure!(
            output
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("tex")),
            "expected the imported .tex output"
        );
        let output = output
            .file_name()
            .and_then(|s| s.to_str())
            .context("expected UTF-8 output name")?
            .to_owned();
        files::relative_path(&output)?;
        let state = dir.join(&output).with_extension("biber.watch.json");
        Ok(Self { dir, output, state })
    }

    fn marker(&self, id: Uuid, kind: &str) -> PathBuf {
        self.state.with_extension(format!("{id}.{kind}"))
    }

    fn load(&self) -> Result<Option<Value>> {
        // Atomic status replacement can race the inode check in files::open.
        self.read_status().or_else(|_| self.read_status())
    }

    fn check_owner(&self, id: Uuid) -> Result<()> {
        let state = self.load()?.context("watch status missing")?;
        ensure!(
            state["contract"] == CONTRACT && run_id(&state)? == id,
            "watch status replaced"
        );
        Ok(())
    }

    fn publish(&self, id: Uuid, log: &Value) -> Result<()> {
        // On Windows a reader can temporarily block MoveFileExW. Never
        // truncate a live status or retry over another worker's record.
        #[cfg(windows)]
        for delay in [10, 20, 40, 80, 160, 320] {
            self.check_owner(id)?;
            match crate::save_json(&self.state, log) {
                Err(e)
                    if e.chain().any(|cause| {
                        matches!(
                            cause
                                .downcast_ref::<io::Error>()
                                .and_then(io::Error::raw_os_error),
                            Some(5 | 32 | 33)
                        )
                    }) =>
                {
                    thread::sleep(Duration::from_millis(delay))
                }
                result => return result,
            }
        }
        self.check_owner(id)?;
        crate::save_json(&self.state, log)
    }

    fn read_status(&self) -> Result<Option<Value>> {
        match self.state.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            other => other?,
        };
        let mut bytes = Vec::new();
        self.open(&self.state)?
            .take((128 << 10) + 1)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= 128 << 10, "oversized watcher status");
        let v: Value = serde_json::from_slice(&bytes).context("invalid watcher status")?;
        ensure!(
            (v["contract"] == CONTRACT
                || v["contract"] == format!("{}.biber-watch/1", crate::compat::V11))
                && v["output"] == self.output,
            "unrelated watcher status"
        );
        run_id(&v)?;
        Ok(Some(v))
    }

    fn open(&self, path: &Path) -> Result<File> {
        files::open(
            &self.dir,
            path.file_name()
                .and_then(|s| s.to_str())
                .context("bad watch filename")?,
        )
    }

    fn active(&self, id: Uuid) -> Result<bool> {
        let path = self.marker(id, "lock");
        let file = match self.open(&path) {
            Ok(f) => f,
            Err(_) if !path.try_exists()? => return Ok(false),
            Err(e) => return Err(e),
        };
        match fs2::FileExt::try_lock_shared(&file) {
            Ok(()) => Ok(false),
            Err(e) if e.raw_os_error() == fs2::lock_contended_error().raw_os_error() => Ok(true),
            Err(e) => Err(e.into()),
        }
    }

    fn status(&self) -> Result<Value> {
        let Some(mut v) = self.load()? else {
            return Ok(
                json!({"contract":CONTRACT,"output":self.output,"running":false,"state":"inactive"}),
            );
        };
        let id = run_id(&v)?;
        if v["contract"] != CONTRACT {
            // The old worker owns its PID, lease and native task identity. A
            // status read may surface it, but must never adopt its approval.
            v["contract"] = json!(CONTRACT);
            v["legacy_worker"] = json!(true);
        }
        let running = self.active(id)?;
        v["running"] = json!(running);
        if !running && !matches!(v["state"].as_str(), Some("completed" | "stopped")) {
            v["state"] = json!("interrupted");
        } else if running && self.marker(id, "stop").try_exists()? {
            v["state"] = json!("stopping");
        }
        Ok(v)
    }

    fn stop(&self, wait: u64) -> Result<Value> {
        let current = self.status()?;
        if current["running"] != true {
            return Ok(current);
        }
        let id = run_id(&current)?;
        let path = self.marker(id, "stop");
        let created = match File::create_new(&path) {
            Ok(_) => true,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => false,
            Err(e) => return Err(e.into()),
        };
        let start = Instant::now();
        while self.active(id)? {
            ensure!(
                start.elapsed() < Duration::from_secs(wait),
                "stop requested, still waiting for the active request to finish"
            );
            thread::sleep(Duration::from_millis(50));
        }
        if created {
            let _ = fs::remove_file(path);
        }
        self.status()
    }
}

impl Start {
    fn check(&self) -> Result<Control> {
        ensure!(
            self.refresh.restore.is_none(),
            "restore requires a one-off offline biber-refresh"
        );
        Control::new(&self.refresh.output)
    }

    fn launch(&self) -> Result<Value> {
        let ctl = self.check()?;
        let fingerprint = self.refresh.session()?.fingerprint()?;
        ensure!(
            ctl.status()?["running"] == false,
            "another watcher is active"
        );
        let id = Uuid::new_v4();
        // Reparse the exact caller-supplied options with the same clap schema.
        let mut cmd = Command::new(std::env::current_exe()?);
        cmd.args(["biber-watch", "worker"])
            .args(std::env::args_os().skip(3))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // SAFETY: setsid is async-signal-safe and no allocation occurs on success.
            unsafe {
                cmd.pre_exec(|| {
                    if libc::setsid() < 0 {
                        Err(io::Error::last_os_error())
                    } else {
                        Ok(())
                    }
                });
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = cmd.spawn()?;
        let result = approve(&mut child, &ctl, id, &fingerprint);
        if result.is_err() {
            // The worker cannot start a request without the launcher's ACK.
            let _ = child.kill();
            let _ = child.wait();
        }
        result
    }

    pub(super) fn supervised(&self, pinned: &str, launch: Value) -> Result<bool> {
        self.watch(
            Uuid::new_v4(),
            Some(launch),
            |_| {
                ensure!(
                    super::startup::approval(self)? == pinned,
                    "startup approval changed"
                );
                Ok(())
            },
            || Ok(()),
        )
    }

    fn worker(&self) -> Result<bool> {
        let mut pipe = io::stdin().lock();
        let mut launch = [0u8; 80];
        pipe.read_exact(&mut launch)?;
        let id = Uuid::from_slice(&launch[..16])?;
        self.watch(
            id,
            None,
            |digest| {
                ensure!(
                    digest.as_bytes() == &launch[16..],
                    "bibliography changed during startup"
                );
                Ok(())
            },
            || {
                let mut ack = [0u8];
                pipe.read_exact(&mut ack)?;
                ensure!(ack == [1], "launch cancelled");
                Ok(())
            },
        )
    }

    fn watch(
        &self,
        id: Uuid,
        launch: Option<Value>,
        validate: impl FnOnce(&str) -> Result<()>,
        acknowledge: impl FnOnce() -> Result<()>,
    ) -> Result<bool> {
        let ctl = self.check()?;
        let session = self.refresh.session()?;
        validate(&session.fingerprint()?)?;
        ensure!(
            ctl.status()?["running"] == false,
            "another watcher is active"
        );
        let lock = ctl.marker(id, "lock");
        let file = File::create_new(&lock)?;
        fs2::FileExt::try_lock_exclusive(&file)?;
        let stop = ctl.marker(id, "stop");
        // Record the checked service identity. A plan run by hand still needs
        // independent OS evidence to prove it was started by a real reboot.
        let mut log = json!({
            "startup":launch,
            "contract":CONTRACT, "run_id":id.to_string(), "pid":std::process::id(),
            "output":ctl.output, "started_at":chrono::Utc::now().to_rfc3339(),
            "watch_seconds":self.watch_seconds, "cycles":self.cycles, "cycle":0,
            "mode":if self.refresh.follow_updates {"follow"} else if self.refresh.allow_network {"pinned"} else {"offline"},
            "state":"starting","last":null,"history":[],"rebuild":self.refresh.rebuild,
        });
        let result = (|| -> Result<bool> {
            #[cfg(target_os = "linux")]
            if log["startup"].is_object()
                && let Ok(raw) = fs::read_to_string("/proc/sys/kernel/random/boot_id")
                && let Ok(boot) = Uuid::parse_str(raw.trim())
            {
                log["startup"]["boot_id"] = json!(boot.to_string());
            }
            crate::save_json(&ctl.state, &log)?;
            acknowledge()?;
            let mut schedule = Schedule::default();
            let should_stop = || -> Result<bool> {
                ensure!(
                    lock.try_exists()? && ctl.state.try_exists()?,
                    "watch control removed"
                );
                Ok(stop.try_exists()?)
            };
            let checkpoint = || -> Result<()> {
                ctl.check_owner(id)?;
                ensure!(!should_stop()?, "watch stopped");
                Ok(())
            };
            'watch: for cycle in 1..=self.cycles.unwrap_or(u64::MAX) {
                if should_stop()? {
                    break;
                }
                log["state"] = json!("checking");
                log["cycle"] = json!(cycle);
                ctl.publish(id, &log)?;
                let attempt = session.run_until(checkpoint);
                if should_stop()? && attempt.is_err() {
                    break;
                }
                let (report, delay) =
                    schedule.record(attempt, cycle, self.watch_seconds, self.cycles);
                record(&mut log, &report);
                let Some(delay) = delay else {
                    log["state"] = json!("completed");
                    break;
                };
                log["state"] = json!("waiting");
                log["next_check_at"] = json!(
                    (chrono::Utc::now() + chrono::Duration::seconds(delay as i64)).to_rfc3339()
                );
                ctl.publish(id, &log)?;
                let until = Instant::now() + Duration::from_secs(delay);
                while Instant::now() < until {
                    if should_stop()? {
                        break 'watch;
                    }
                    thread::sleep(TICK.min(until.saturating_duration_since(Instant::now())));
                }
                log["next_check_at"] = Value::Null;
            }
            if log["state"] != "completed" {
                log["state"] = json!("stopped");
            }
            log["next_check_at"] = Value::Null;
            log["finished_at"] = json!(chrono::Utc::now().to_rfc3339());
            ctl.publish(id, &log)?;
            Ok(!schedule.any_error)
        })();
        drop(session); // stop returns only after foreground operations are possible
        drop(file);
        let _ = fs::remove_file(lock);
        result
    }
}

fn approve(child: &mut Child, ctl: &Control, id: Uuid, fingerprint: &str) -> Result<Value> {
    let mut pipe = child.stdin.take().context("watch pipe unavailable")?;
    pipe.write_all(id.as_bytes())?;
    pipe.write_all(fingerprint.as_bytes())?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(45) {
        if let Some(status) = child.try_wait()? {
            bail!("Biber watcher failed to start ({status}), recheck the authorization and output");
        }
        let v = ctl.status()?;
        if v["running"] == true && run_id(&v)? == id && v["pid"] == child.id() {
            pipe.write_all(&[1])?;
            return Ok(v);
        }
        thread::sleep(Duration::from_millis(40));
    }
    bail!("Biber watcher startup timed out")
}

// Keep the last 16 compact summaries. No manuscript text, raw BibTeX, full
// source lists or unbounded error strings are copied into the status log.
fn record(log: &mut Value, report: &Value) {
    let mut summary = json!({"status": report["status"], "watch": report["watch"]});
    for k in [
        "revision",
        "previous_revision",
        "matches_pins",
        "build",
        "key_count",
        "receipt",
    ] {
        if let Some(value) = report.get(k) {
            summary[k] = value.clone();
        }
    }
    if let Some(s) = report["error"].as_str() {
        summary["error"] = json!(s.chars().take(640).collect::<String>());
    }
    if let Some(pair) = summary.get("build") {
        log["last_successful_build"] = pair.clone();
    }
    log["last"] = summary.clone();
    let history = log["history"].as_array_mut().unwrap();
    if history.len() == HISTORY {
        history.remove(0);
    }
    history.push(summary);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previous_worker_status_cannot_grant_ownership() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let ctl = Control::new(&dir.path().join("paper.tex"))?;
        let id = Uuid::new_v4();
        let prior = json!({"contract":format!("{}.biber-watch/1",crate::compat::V11),
            "output":"paper.tex","run_id":id.to_string(),"state":"stopped"});
        crate::save_json(&ctl.state, &prior)?;
        let bytes = fs::read(&ctl.state)?;
        let status = ctl.status()?;
        assert_eq!(status["contract"], CONTRACT);
        assert_eq!(status["legacy_worker"], true);
        assert_eq!(status["running"], false);
        assert_eq!(ctl.stop(1)?, status);
        assert!(ctl.publish(id, &json!({})).is_err());
        assert_eq!(fs::read(&ctl.state)?, bytes);
        Ok(())
    }

    #[test]
    fn status_update_cannot_overwrite_another_run() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let ctl = Control::new(&dir.path().join("paper.tex"))?;
        let initial = json!({"contract": CONTRACT, "output": "paper.tex", "run_id":Uuid::new_v4().to_string()});
        crate::save_json(&ctl.state, &initial)?;
        assert!(ctl.publish(Uuid::new_v4(), &json!({})).is_err());
        assert_eq!(ctl.load()?, Some(initial));
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn status_update_survives_a_windows_reader_blocking_replacement() -> Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
        let dir = tempfile::tempdir()?;
        let ctl = Control::new(&dir.path().join("paper.tex"))?;
        let id = Uuid::new_v4();
        let mut log = json!({"contract": CONTRACT, "output": "paper.tex", "run_id":id.to_string(), "cycle":0});
        crate::save_json(&ctl.state, &log)?;
        let reader = File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(&ctl.state)?;
        let release = thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            drop(reader);
        });
        log["cycle"] = json!(1);
        ctl.publish(id, &log)?;
        release.join().unwrap();
        assert_eq!(ctl.load()?, Some(log));
        Ok(())
    }

    #[test]
    fn failure_keeps_the_last_successful_pair_visible() {
        let mut log = json!({"history":[]});
        record(
            &mut log,
            &json!({"status":"updated","build":{"revision":"stable"}}),
        );
        for _ in 0..17 {
            record(
                &mut log,
                &json!({"status":"error","error":"network unavailable"}),
            );
        }
        assert_eq!(log["last"]["status"], "error");
        assert_eq!(log["last_successful_build"]["revision"], "stable");
        assert!(log["last"].get("build").is_none());
    }

    #[test]
    fn background_history_is_bounded_and_excludes_the_source_list() {
        let mut log = json!({"history":[]});
        for cycle in 1..=100 {
            record(
                &mut log,
                &json!({
                    "status":"error", "watch":{"cycle":cycle},
                    "error":"\n".repeat(20_000),
                    "sources":[{"url":"https://source.example/test.bib"}]
                }),
            );
        }
        assert_eq!(log["history"].as_array().unwrap().len(), HISTORY);
        assert_eq!(log["history"][0]["watch"]["cycle"], 85);
        assert_eq!(log["last"]["watch"]["cycle"], 100);
        let bytes = serde_json::to_string_pretty(&log).unwrap();
        assert!(bytes.len() < 128 << 10);
        assert!(!bytes.contains("source.example"));
    }
}
