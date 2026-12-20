//! No settings on the host are changed. Unix registrations are confined to
//! a throwaway home, Windows plans are parsed without calling Task Scheduler.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const EXE: &str = env!("CARGO_BIN_EXE_lumathesis");

struct Project {
    home: tempfile::TempDir,
    project: PathBuf,
    executable: PathBuf,
}

fn ok(o: Output) -> Value {
    assert!(o.status.success(), "{o:?}");
    serde_json::from_slice(&o.stdout).unwrap()
}

fn user_session() -> bool {
    #[cfg(unix)]
    if Command::new("/usr/bin/id")
        .arg("-u")
        .output()
        .unwrap()
        .stdout
        == b"0\n"
    {
        // Production correctly refuses user services under uid 0.
        return false;
    }
    true
}

impl Project {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let project = home.path().join("Study & notes");
        fs::create_dir(&project).unwrap();
        let url = "https://journal.example/data.bib";
        let bib = "@misc{record,title={A test entry}}\n";
        let digest = format!("{:x}", Sha256::digest(bib));
        fs::write(project.join(format!("qt-bib-{digest}.bib")), bib).unwrap();
        fs::write(
            project.join("remote.tex"),
            format!(r"\addbibresource{{{url}}}"),
        )
        .unwrap();
        fs::write(project.join("pins.json"), json!({url:digest}).to_string()).unwrap();
        // Services pin the executable bytes. Isolate this install from
        // concurrent cargo builds replacing the shared debug executable.
        let executable = home.path().join(Path::new(EXE).file_name().unwrap());
        fs::copy(EXE, &executable).unwrap();
        let p = Self {
            home,
            project,
            executable,
        };
        ok(p.cli()
            .args([
                "biber-import",
                "remote.tex",
                "--pins",
                "pins.json",
                "--output",
                "local.tex",
            ])
            .output()
            .unwrap());
        p
    }

    fn cli(&self) -> Command {
        let mut cmd = Command::new(&self.executable);
        cmd.current_dir(&self.project)
            .env("HOME", self.home.path())
            .env("XDG_CONFIG_HOME", self.home.path().join(".config"));
        cmd
    }

    fn startup(&self, verb: &str, args: &[&str]) -> Output {
        let mut cmd = self.cli();
        cmd.args(["biber-watch", "startup", verb, "--output", "local.tex"]);
        if matches!(verb, "install" | "plan") {
            cmd.args(["remote.tex", "--pins", "pins.json", "--cycles", "1"]);
        }
        cmd.args(args).output().unwrap()
    }

    fn launch(&self, plan: &Value, extras: &[&str]) -> Output {
        assert_eq!(
            Path::new(plan["executable"].as_str().unwrap())
                .canonicalize()
                .unwrap(),
            self.executable.canonicalize().unwrap()
        );
        self.cli()
            .current_dir(self.home.path())
            .args(
                plan["arguments"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_str().unwrap()),
            )
            .args(extras)
            .output()
            .unwrap()
    }
}

#[test]
fn supervised_argv_survives_a_new_working_directory_and_rejects_drift() {
    if !user_session() {
        return;
    }
    let p = Project::new();
    let plan = ok(p.startup("plan", &[]));
    assert_eq!(plan["action"], "plan");
    assert_eq!(plan["scope"], "login");
    assert!(!p.project.join("local.biber.lock").exists());
    assert!(!p.project.join("local.biber.watch.json").exists());
    #[cfg(windows)]
    {
        validate_task(&plan, 9);
        let cfg = plan["native"]["configuration"].as_str().unwrap();
        assert!(cfg.contains("<LogonTrigger>") && cfg.contains("InteractiveToken"));
    }
    // An extra command-line network switch cannot expand the approved access.
    let reject = p.launch(&plan, &["--allow-network"]);
    assert!(!reject.status.success());
    assert!(
        String::from_utf8_lossy(&reject.stderr).contains("approval changed"),
        "{reject:?}"
    );
    assert!(!p.project.join("local.biber.lock").exists());
    let result = p.launch(&plan, &[]);
    assert!(result.status.success(), "{result:?}");
    let status = ok(p
        .cli()
        .args(["biber-watch", "status", "--output", "local.tex"])
        .output()
        .unwrap());
    assert_eq!(status["state"], "completed");
    assert_eq!(status["last"]["status"], "verified");
    for key in ["label", "scope", "account"] {
        assert_eq!(status["startup"][key], plan[key]);
    }
    #[cfg(target_os = "linux")]
    assert_eq!(
        status["startup"]["boot_id"],
        fs::read_to_string("/proc/sys/kernel/random/boot_id")
            .unwrap()
            .trim()
    );
    fs::write(p.project.join("pins.json"), "{}").unwrap();
    let blocked = p.launch(&plan, &[]);
    assert!(
        String::from_utf8_lossy(&blocked.stderr).contains("approval changed"),
        "{blocked:?}"
    );
}

#[test]
fn startup_requires_explicit_account_scope_and_tool_authorization() {
    let p = Project::new();
    for args in [
        &["--scope", "boot"][..],
        &["--scope", "boot", "--user", "root"],
        &["--scope", "boot", "--user", "SYSTEM"],
        &["--user", "other"],
        &["--rebuild", "--allow-engine"],
        &["--tool-path", "."],
        &["--follow-updates"],
        &["--allow-engine"],
        &["--rebuild"],
    ] {
        assert!(!p.startup("plan", args).status.success(), "{args:?}");
    }
    if !user_session() {
        return;
    }
    let dep = p.project.join("part.tex");
    fs::write(&dep, "Original").unwrap();
    let dir = p.home.path().to_str().unwrap();
    let plan = ok(p.startup(
        "plan",
        &[
            "--allow-engine",
            "--rebuild",
            "--include",
            "part.tex",
            "--tool-path",
            dir,
            "--tectonic-cache",
            dir,
            "--par-tmp",
            dir,
        ],
    ));
    assert!(plan["environment"]["PATH"].is_string());
    assert!(plan["environment"]["PAR_GLOBAL_TMPDIR"].is_string());
    assert!(plan["environment"]["TECTONIC_CACHE_DIR"].is_string());
    fs::write(dep, "Edited").unwrap();
    let blocked = p.launch(&plan, &[]);
    assert!(
        String::from_utf8_lossy(&blocked.stderr).contains("approval changed"),
        "{blocked:?}"
    );
    let user: String;
    #[cfg(unix)]
    {
        user = String::from_utf8(
            Command::new("/usr/bin/id")
                .arg("-un")
                .output()
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_string();
    }
    #[cfg(windows)]
    {
        user = "LocalService".into();
    }
    let service = ok(p.startup(
        "plan",
        &["--scope", "boot", "--user", &user, "--allow-network"],
    ));
    let conf = service["native"]["configuration"].as_str().unwrap();
    #[cfg(windows)]
    validate_task(&service, 8);
    #[cfg(target_os = "macos")]
    assert!(conf.contains("<key>UserName</key>") && conf.contains("RunAtLoad"));
    #[cfg(target_os = "linux")]
    assert!(
        conf.contains("User=")
            && conf.contains("multi-user.target")
            && conf.contains("After=network-online.target")
    );
    #[cfg(windows)]
    assert!(
        conf.contains("<BootTrigger>")
            && conf.contains("<Delay>PT30S</Delay>")
            && conf.contains("S-1-5-19")
            && !conf.contains("S-1-5-18")
    );
    assert!(!p.project.join("local.biber.lock").exists());
}

#[cfg(unix)]
#[test]
fn registration_in_temporary_home_never_overwrites_or_removes_other_jobs() {
    if !user_session() {
        return;
    }
    let p = Project::new();
    let plan = ok(p.startup("plan", &[]));
    let path = Path::new(plan["native"]["file"].as_str().unwrap());
    assert!(path.starts_with(p.home.path()));
    assert!(!path.exists());
    let status = || ok(p.startup("status", &[]));
    assert_eq!(status()["registered"], false);
    assert_eq!(status()["legacy_registered"], false);
    let legacy = path.with_file_name(path.file_name().unwrap().to_str().unwrap().replacen(
        "org.lumathesis.",
        concat!("org.quill", "trace."),
        1,
    ));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&legacy, "previous registration").unwrap();
    assert_eq!(status()["legacy_registered"], true);
    assert!(!p.startup("install", &[]).status.success());
    assert!(!path.exists());
    assert_eq!(ok(p.startup("uninstall", &[]))["removed"], false);
    assert_eq!(
        fs::read_to_string(&legacy).unwrap(),
        "previous registration"
    );
    fs::remove_file(legacy).unwrap();
    ok(p.startup("install", &[]));
    assert_eq!(status()["configured"], true);
    assert!(!p.startup("install", &[]).status.success());
    assert!(!p.project.join("local.biber.lock").exists());
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        plan["native"]["configuration"]
    );
    #[cfg(target_os = "macos")]
    assert!(
        Command::new("/usr/bin/plutil")
            .arg("-lint")
            .arg(path)
            .output()
            .unwrap()
            .status
            .success()
    );
    fs::write(path, "unrelated job").unwrap();
    assert!(!p.startup("uninstall", &[]).status.success());
    assert_eq!(fs::read_to_string(path).unwrap(), "unrelated job");
    fs::write(path, plan["native"]["configuration"].as_str().unwrap()).unwrap();
    // Revoking pins must not lock a user into startup registration.
    fs::remove_file(p.project.join("pins.json")).unwrap();
    assert_eq!(ok(p.startup("uninstall", &[]))["removed"], true);
    assert!(!path.exists());
    assert_eq!(status()["configured"], false);
    assert_eq!(ok(p.startup("uninstall", &[]))["removed"], false);
    std::os::unix::fs::symlink(p.project.join("local.tex"), path).unwrap();
    assert!(!p.startup("uninstall", &[]).status.success());
    assert!(path.is_symlink());
}

// Exercise the real Task Scheduler XML reader in Windows CI. NewTask only
// allocates an in-memory definition. This test has no registration call.
#[cfg(windows)]
fn validate_task(plan: &Value, trigger: u8) {
    if std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true")
        || std::env::var("RUNNER_OS").as_deref() != Ok("Windows")
    {
        return;
    }
    let script = r#"
$ErrorActionPreference='Stop'
$api=New-Object -ComObject Schedule.Service
$api.Connect()
$d=$api.NewTask(0)
$d.XmlText=$env:QT_XML
$owner=$d.Principal.UserId
if($owner -notmatch '^S-1-') {
    $owner=[Security.Principal.NTAccount]::new($owner).Translate([Security.Principal.SecurityIdentifier]).Value
}
$expected=if($env:QT_TRIGGER -eq '8'){'S-1-5-19'}else{[Security.Principal.WindowsIdentity]::GetCurrent().User.Value}
if($owner -ne $expected -or $d.Principal.RunLevel -ne 0){throw 'Unexpected startup identity'}
if($d.Actions.Count -ne 1 -or $d.Actions.Item(1).Path -ne $env:QT_EXE){throw 'Unexpected executable path'}
if($d.Triggers.Count -ne 1 -or $d.Triggers.Item(1).Type -ne [int]$env:QT_TRIGGER){throw 'Unexpected trigger'}
if($d.Actions.Item(1).Arguments -notlike '*--approval*'){throw 'Missing approval'}
"#;
    let ps = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let o = Command::new(ps)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            script,
        ])
        .env("QT_XML", plan["native"]["configuration"].as_str().unwrap())
        .env("QT_EXE", plan["executable"].as_str().unwrap())
        .env("QT_TRIGGER", trigger.to_string())
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}
