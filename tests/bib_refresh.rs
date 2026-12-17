//! Process-boundary tests. The only network mode here is invalid CLI usage.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const URL: &str = "https://journal.example/live.bib";
const TEX: &str = r"\addbibresource[location=remote]{https://journal.example/live.bib}";
const BIB: &str = "@book{example,title={A {small} example},year=2026}\n";

fn digest(b: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(b))
}

fn cli(dir: &Path, verb: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_quilltrace"))
        .current_dir(dir)
        .args([
            verb,
            "source.tex",
            "--pins",
            "pins.json",
            "--output",
            "copy.tex",
        ])
        .args(args)
        .output()
        .unwrap()
}

fn success(out: Output) -> Value {
    assert!(out.status.success(), "{out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}

fn setup(dir: &Path) -> Value {
    let hash = digest(BIB);
    fs::write(dir.join(format!("qt-bib-{hash}.bib")), BIB).unwrap();
    fs::write(dir.join("pins.json"), json!({URL:hash}).to_string()).unwrap();
    fs::write(dir.join("source.tex"), TEX).unwrap();
    success(cli(dir, "biber-import", &[]))
}

#[test]
fn changed_local_manuscripts_and_authorizations_block_refresh() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let report = setup(d);
    let locked = report["output_sha256"].as_str().unwrap();
    let original = fs::read(d.join("copy.tex")).unwrap();
    for (name, changed) in [
        ("source.tex", format!("{TEX}\nEditorial note")),
        (
            "pins.json",
            json!({"https://journal.example/changed.bib":digest(BIB)}).to_string(),
        ),
        (
            "copy.biber.json",
            json!({"contract":"unexpected"}).to_string(),
        ),
        ("copy.tex", "This version belongs to the author.".to_owned()),
    ] {
        let p = d.join(name);
        let old = fs::read(&p).unwrap();
        fs::write(&p, &changed).unwrap();
        for args in [&[][..], &["--restore", locked]] {
            let rejected = cli(d, "biber-refresh", args);
            assert!(!rejected.status.success(), "{name} {args:?}");
            assert_eq!(fs::read_to_string(&p).unwrap(), changed);
        }
        fs::write(p, old).unwrap();
        assert_eq!(fs::read(d.join("copy.tex")).unwrap(), original);
    }
    let clean = success(cli(d, "biber-refresh", &[]));
    assert_eq!(clean["revision"], locked);
    assert_eq!(clean["receipt"], "copy.biber.json");
}

#[test]
fn unknown_and_modified_revisions_cannot_replace_the_active_source() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let mut report = setup(d);
    let original = fs::read(d.join("copy.tex")).unwrap();
    for target in ["../state", &"1".repeat(64)] {
        assert!(
            !cli(d, "biber-refresh", &["--restore", target])
                .status
                .success()
        );
    }
    let newbib = BIB.replace("2026", "2027");
    let hash = digest(&newbib);
    let next = String::from_utf8(original.clone())
        .unwrap()
        .replace(&digest(BIB), &hash);
    let id = digest(&next);
    let file = format!("qt-bib-{hash}.bib");
    report["sources"][0]["sha256"] = json!(hash);
    report["sources"][0]["file"] = json!(file);
    report["output_sha256"] = json!(id);
    fs::write(d.join(format!("copy.biber.{id}.json")), report.to_string()).unwrap();
    fs::write(d.join(&file), "mismatched").unwrap();
    let rejected = cli(d, "biber-refresh", &["--restore", &id]);
    assert!(!rejected.status.success());
    assert_eq!(original, fs::read(d.join("copy.tex")).unwrap());
    fs::write(d.join(file), newbib).unwrap();
    let restored = success(cli(d, "biber-refresh", &["--restore", &id]));
    assert_eq!(restored["status"], "restored");
    assert_eq!(restored["matches_pins"], false);
    assert_eq!(fs::read_to_string(d.join("copy.tex")).unwrap(), next);
    let original_id = digest(&original);
    success(cli(d, "biber-refresh", &["--restore", &original_id]));
    assert_eq!(original, fs::read(d.join("copy.tex")).unwrap());
}

#[cfg(unix)]
#[test]
fn lock_and_revision_links_are_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    setup(d);
    let lock = d.join("copy.biber.lock");
    std::os::unix::fs::symlink(d.join("source.tex"), &lock).unwrap();
    assert!(!cli(d, "biber-refresh", &[]).status.success());
    fs::remove_file(lock).unwrap();
    let id = "a".repeat(64);
    std::os::unix::fs::symlink(
        d.join("copy.biber.json"),
        d.join(format!("copy.biber.{id}.json")),
    )
    .unwrap();
    let rejected = cli(d, "biber-refresh", &["--restore", &id]);
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("links are not supported"));
    assert_eq!(fs::read_to_string(d.join("source.tex")).unwrap(), TEX);
}

struct Watcher<'a>(&'a Path);

impl Watcher<'_> {
    fn command(&self, action: &str, args: &[&str]) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_quilltrace"));
        cmd.current_dir(self.0)
            .args(["biber-watch", action, "--output", "copy.tex"]);
        if action == "start" {
            cmd.args(["source.tex", "--pins", "pins.json"]);
        }
        cmd.args(args).output().unwrap()
    }

    fn status(&self) -> Value {
        success(self.command("status", &[]))
    }

    fn wait(&self, state: &str) -> Value {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        loop {
            let v = self.status();
            if v["state"] == state && (state != "completed" || v["running"] == false) {
                return v;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "expected {state}, found {v}"
            );
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
    }
}

impl Drop for Watcher<'_> {
    fn drop(&mut self) {
        let _ = self.command("stop", &["--wait-seconds", "5"]);
    }
}

#[test]
fn background_watcher_detaches_holds_lock_and_can_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let initial = setup(d);
    let watch = Watcher(d);
    assert_eq!(watch.status()["state"], "inactive");
    let start = success(watch.command("start", &["--watch-seconds", "30", "--cycles", "2"]));
    assert_eq!(start["running"], true);
    let first = watch.wait("waiting");
    assert_eq!(first["run_id"], start["run_id"]);
    assert_eq!(first["mode"], "offline");
    assert_eq!(first["last"]["status"], "verified");
    assert_eq!(first["last"]["revision"], initial["output_sha256"]);
    assert_eq!(first["last"]["watch"]["next_in_seconds"], 30);
    assert_eq!(first["history"].as_array().unwrap().len(), 1);
    assert!(!watch.command("start", &[]).status.success());
    assert!(!cli(d, "biber-refresh", &[]).status.success());
    // Revoking access to the pins cannot prevent a user from stopping.
    let pins = fs::read(d.join("pins.json")).unwrap();
    fs::write(d.join("pins.json"), "{}").unwrap();
    let stopped = success(watch.command("stop", &["--wait-seconds", "5"]));
    assert_eq!(stopped["state"], "stopped");
    assert_eq!(stopped["running"], false);
    assert_eq!(success(watch.command("stop", &[])), stopped);
    fs::write(d.join("pins.json"), pins).unwrap();
    assert_eq!(success(cli(d, "biber-refresh", &[]))["status"], "verified");
    let next = success(watch.command("start", &["--cycles", "1"]));
    assert_ne!(start["run_id"], next["run_id"]);
    let complete = watch.wait("completed");
    assert_eq!(complete["cycle"], 1);
    assert_eq!(complete["last"]["status"], "verified");
    assert_eq!(complete["next_check_at"], Value::Null);
    assert_eq!(complete["last"]["watch"]["next_in_seconds"], Value::Null);
}

#[test]
fn watcher_rejects_unsafe_starts_and_ignores_stale_pid() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let initial = setup(d);
    let watch = Watcher(d);
    for args in [
        &["--watch-seconds", "29"][..],
        &["--cycles", "0"],
        &["--follow-updates"],
        &["--allow-github-fake-ip"],
        &["--restore", initial["output_sha256"].as_str().unwrap()],
    ] {
        assert!(!watch.command("start", args).status.success(), "{args:?}");
    }
    let info = d.join("copy.biber.watch.json");
    assert!(!info.exists());
    fs::write(&info, "user notes").unwrap();
    assert!(!watch.command("start", &[]).status.success());
    assert_eq!(fs::read_to_string(&info).unwrap(), "user notes");
    let stale = json!({"contract":"quilltrace.biber-watch/1","output":"copy.tex",
        "run_id":uuid::Uuid::new_v4().to_string(), "pid":std::process::id(),"state":"checking"});
    fs::write(&info, stale.to_string()).unwrap();
    assert_eq!(watch.status()["state"], "interrupted");
    assert_eq!(success(watch.command("stop", &[]))["running"], false);
    fs::write(d.join("copy.tex"), "hand edited").unwrap();
    assert!(!watch.command("start", &[]).status.success());
    assert_eq!(fs::read_to_string(&info).unwrap(), stale.to_string());
}

#[cfg(unix)]
#[test]
fn watcher_rejects_status_symlinks() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    setup(d);
    let watch = Watcher(d);
    std::os::unix::fs::symlink(d.join("source.tex"), d.join("copy.biber.watch.json")).unwrap();
    for verb in ["start", "status", "stop"] {
        assert!(!watch.command(verb, &[]).status.success());
    }
    assert_eq!(fs::read_to_string(d.join("source.tex")).unwrap(), TEX);
}

#[test]
fn concurrent_starts_admit_one_worker_and_stop_is_idempotent() {
    let tmp = tempfile::tempdir().unwrap();
    setup(tmp.path());
    let watch = Watcher(tmp.path());
    let idle = watch.status();
    assert_eq!(idle["state"], "inactive");
    assert_eq!(success(watch.command("stop", &[])), idle);
    let barrier = std::sync::Barrier::new(2);
    let start = || {
        barrier.wait();
        watch.command("start", &["--cycles", "2", "--watch-seconds", "30"])
    };
    let (a, b) = std::thread::scope(|s| {
        let left = s.spawn(start);
        let right = s.spawn(start);
        (left.join().unwrap(), right.join().unwrap())
    });
    assert_ne!(a.status.success(), b.status.success(), "{a:?} {b:?}");
    let opened = success(if a.status.success() { a } else { b });
    assert_eq!(watch.status()["run_id"], opened["run_id"]);
    let stopped = success(watch.command("stop", &[]));
    assert_eq!(stopped["state"], "stopped");
    assert_eq!(stopped["running"], false);
    assert_eq!(success(watch.command("stop", &[])), stopped);
}

#[test]
fn rebuild_consent_and_dependencies_are_validated_for_both_commands() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    setup(d);
    let watch = Watcher(d);
    fs::write(d.join("child.tex"), "Child").unwrap();
    for args in [
        &["--rebuild"][..],
        &["--allow-engine"],
        &["--include", "child.tex"],
        &["--allow-engine", "--rebuild", "--include", "../outside.tex"],
        &["--allow-engine", "--rebuild", "--include", "copy.tex"],
        &[
            "--allow-engine",
            "--rebuild",
            "--include",
            "child.tex",
            "--include",
            "child.tex",
        ],
        &["--allow-engine", "--rebuild", "--include", "unknown.tex"],
    ] {
        for out in [cli(d, "biber-refresh", args), watch.command("start", args)] {
            assert!(!out.status.success(), "{args:?}");
        }
    }
    assert_eq!(watch.status()["state"], "inactive");
    let out = Command::new(env!("CARGO_BIN_EXE_quilltrace"))
        .current_dir(d)
        .env("PATH", d)
        .args([
            "biber-refresh",
            "source.tex",
            "--pins",
            "pins.json",
            "--output",
            "copy.tex",
            "--rebuild",
            "--allow-engine",
        ])
        .output()
        .unwrap();
    assert!(
        !out.status.success()
            && String::from_utf8_lossy(&out.stderr).contains("automatic PDF and Word rebuild"),
        "{out:?}"
    );
    assert_eq!(success(cli(d, "biber-refresh", &[]))["status"], "verified");
}
