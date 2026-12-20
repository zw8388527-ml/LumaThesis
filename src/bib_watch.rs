//! Poll an explicitly approved bibliography in the foreground or a worker. Keep a single
//! session for the entire run so replacing an input cannot authorize a new URL.
mod daemon;
mod startup;
use crate::remote_bib::Refresh;
use anyhow::Result;
pub use daemon::Watch;
use serde_json::{Value, json};
use std::{
    io::{self, Write},
    time::Duration,
};

#[derive(clap::Args)]
pub struct Command {
    #[command(flatten)]
    refresh: Refresh,
    /// Poll in the foreground after an immediate check, every 30 to 604800 seconds.
    #[arg(long, value_parser=clap::value_parser!(u64).range(30..=604800),
          requires="allow_network", conflicts_with="restore")]
    watch_seconds: Option<u64>,
    /// Stop after this many attempts, including the initial one. Default: keep running.
    #[arg(long, requires="watch_seconds", value_parser=clap::value_parser!(u64).range(1..))]
    cycles: Option<u64>,
}

impl Command {
    pub fn run(self) -> Result<bool> {
        let session = self.refresh.session()?;
        let Some(interval) = self.watch_seconds else {
            let report = session.run()?;
            writeln!(
                io::stdout().lock(),
                "{}",
                serde_json::to_string_pretty(&report)?
            )?;
            return Ok(true);
        };
        poll(
            interval,
            self.cycles,
            || session.run(),
            std::thread::sleep,
            io::stdout().lock(),
        )
    }
}

fn poll(
    seconds: u64,
    cycles: Option<u64>,
    mut attempt: impl FnMut() -> Result<Value>,
    mut sleep: impl FnMut(Duration),
    mut log: impl Write,
) -> Result<bool> {
    let mut schedule = Schedule::default();
    for cycle in 1..=cycles.unwrap_or(u64::MAX) {
        let (report, delay) = schedule.record(attempt(), cycle, seconds, cycles);
        serde_json::to_writer(&mut log, &report)?;
        writeln!(log)?;
        log.flush()?;
        if let Some(delay) = delay {
            sleep(Duration::from_secs(delay));
        }
    }
    Ok(!schedule.any_error)
}

#[derive(Default)]
struct Schedule {
    failures: u32,
    any_error: bool,
}

impl Schedule {
    fn record(
        &mut self,
        attempt: Result<Value>,
        cycle: u64,
        seconds: u64,
        cycles: Option<u64>,
    ) -> (Value, Option<u64>) {
        let mut report = match attempt {
            Ok(report) => {
                self.failures = 0;
                report
            }
            Err(error) => {
                self.any_error = true;
                self.failures = self.failures.saturating_add(1);
                json!({"status":"error", "error":format!("{error:#}")})
            }
        };
        let delay = (Some(cycle) != cycles).then(|| seconds * (1u64 << self.failures.min(3)));
        report["watch"] = json!({
            "cycle":cycle,
            "finished_at":chrono::Utc::now().to_rfc3339(),
            "consecutive_failures":self.failures,
            "next_in_seconds":delay,
        });
        (report, delay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transient_failures_back_off_then_resume_at_the_requested_interval() {
        let mut delays = Vec::new();
        let mut out = Vec::new();
        let mut calls = 0;
        let ok = poll(
            30,
            Some(6),
            || {
                calls += 1;
                anyhow::ensure!(calls > 4, "temporary network failure");
                Ok(json!({"status":"unchanged"}))
            },
            |t| delays.push(t.as_secs()),
            &mut out,
        )
        .unwrap();
        assert!(!ok);
        assert_eq!(delays, [60, 120, 240, 240, 30]);
        let reports = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|s| serde_json::from_str::<Value>(s).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(reports.len(), 6);
        assert_eq!(reports[3]["watch"]["consecutive_failures"], 4);
        assert_eq!(reports[4]["watch"]["consecutive_failures"], 0);
        assert_eq!(reports[5]["watch"]["next_in_seconds"], Value::Null);
    }

    #[test]
    fn one_cycle_reports_immediately_without_sleep() {
        let mut log = Vec::new();
        assert!(
            poll(
                60,
                Some(1),
                || Ok(json!({"status":"updated"})),
                |_| panic!("unexpected delay"),
                &mut log
            )
            .unwrap()
        );
        let report: Value = serde_json::from_slice(&log).unwrap();
        assert_eq!(report["status"], "updated");
        assert_eq!(report["watch"]["cycle"], 1);
    }
}

#[cfg(test)]
mod cli_tests {
    use crate::Cli;
    use clap::Parser;

    #[test]
    fn scheduling_is_opt_in_and_cannot_trigger_restore() {
        fn accepts(args: &[&str]) -> bool {
            let base = [
                "lumathesis",
                "biber-refresh",
                "draft.tex",
                "--output",
                "local.tex",
                "--pins",
                "pins.json",
            ];
            Cli::try_parse_from(base.into_iter().chain(args.iter().copied())).is_ok()
        }
        assert!(accepts(&[]));
        assert!(accepts(&[
            "--allow-network",
            "--follow-updates",
            "--watch-seconds",
            "60",
            "--cycles",
            "2"
        ]));
        assert!(!accepts(&["--watch-seconds", "60"]));
        assert!(!accepts(&["--follow-updates"]));
        assert!(!accepts(&["--cycles", "1", "--allow-network"]));
        assert!(!accepts(&[
            "--watch-seconds",
            "30",
            "--allow-network",
            "--cycles",
            "0"
        ]));
        assert!(!accepts(&["--watch-seconds", "29", "--allow-network"]));
        assert!(!accepts(&["--watch-seconds", "604801", "--allow-network"]));
        assert!(!accepts(&[
            "--watch-seconds",
            "30",
            "--allow-network",
            "--restore",
            &"a".repeat(64)
        ]));
    }
}
