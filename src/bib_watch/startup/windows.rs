//! Task Scheduler configuration is generated and checked here. The fixed
//! PowerShell adapter is a thin bridge to the Windows Task Scheduler COM API.
//! Neither project data nor path strings are interpolated into shell source.
use super::*;

const LOCAL_SERVICE: &str = "S-1-5-19";

fn quoted(arg: &str) -> Result<String> {
    ensure!(
        !arg.contains(['"', '%']) && !arg.chars().any(char::is_control),
        "invalid task argument"
    );
    let plain = arg.trim_end_matches('\\');
    Ok(format!("\"{arg}{}\"", "\\".repeat(arg.len() - plain.len())))
}

fn marker(label: &str, exe: &str, args: &str, account: &str) -> String {
    format!(
        "LumaThesis {label} {}",
        digest(format!("{exe}\0{args}\0{account}").as_bytes())
    )
}

fn task(label: &str, job: &Job) -> Result<String> {
    let escape = |s: &str| quick_xml::escape::escape(s).into_owned();
    let raw = job
        .args
        .iter()
        .map(|s| quoted(s))
        .collect::<Result<Vec<_>>>()?
        .join(" ");
    ensure!(
        raw.encode_utf16().count() < 24000,
        "task arguments too long"
    );
    let description = marker(label, &job.exe, &raw, &job.account);
    let user = escape(&job.account);
    let exe = escape(&job.exe);
    let args = escape(&raw);
    let (trigger, logon) = if job.account == LOCAL_SERVICE {
        let delay = if job.args.iter().any(|a| a == "--allow-network") {
            "<Delay>PT30S</Delay>"
        } else {
            ""
        };
        (
            format!("<BootTrigger><Enabled>true</Enabled>{delay}</BootTrigger>"),
            "",
        )
    } else {
        (
            format!("<LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger>"),
            "<LogonType>InteractiveToken</LogonType>",
        )
    };
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
<RegistrationInfo><Description>{description}</Description></RegistrationInfo>
<Triggers>{trigger}</Triggers>
<Principals><Principal id="watcher"><UserId>{user}</UserId>{logon}<RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
<Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
<ExecutionTimeLimit>PT0S</ExecutionTimeLimit><Enabled>true</Enabled></Settings>
<Actions Context="watcher"><Exec><Command>{exe}</Command><Arguments>{args}</Arguments></Exec></Actions>
</Task>"#
    ))
}

fn ownership(label: &str, account: &str, data: &Value) -> Result<()> {
    ensure!(
        data["sid"] == account
            && data["action_count"] == 1
            && data["trigger_count"] == 1
            && data["trigger"] == if account == LOCAL_SERVICE { 8 } else { 9 }
            && data["logon"] == if account == LOCAL_SERVICE { 5 } else { 3 }
            && data["run_level"] == 0,
        "unexpected task owner, action, or trigger"
    );
    let exe = data["exe"].as_str().context("missing task program")?;
    let args = data["args"].as_str().context("missing task arguments")?;
    ensure!(
        data["marker"] == marker(label, exe, args, account),
        "unrelated or edited startup task"
    );
    Ok(())
}

#[cfg(windows)]
pub(super) fn system_dir() -> Result<PathBuf> {
    let root = env::var_os("SystemRoot").context("missing Windows system root")?;
    let dir = PathBuf::from(root).join("System32");
    ensure!(dir.is_absolute(), "invalid Windows system directory");
    Ok(dir)
}

#[cfg(windows)]
fn caller_sid() -> Result<String> {
    let out = std::process::Command::new(system_dir()?.join("whoami.exe"))
        .args(["/user", "/fo", "csv", "/nh"])
        .output()?;
    ensure!(out.status.success(), "cannot read current Windows identity");
    let csv = String::from_utf8_lossy(&out.stdout);
    let sid = csv.trim().rsplit(',').next().unwrap().trim_matches('"');
    ensure!(
        sid.starts_with("S-1-") && sid[4..].bytes().all(|b| b.is_ascii_digit() || b == b'-'),
        "invalid Windows SID"
    );
    Ok(sid.to_owned())
}

#[cfg(windows)]
pub(super) fn account(target: &Target, user: Option<&str>) -> Result<String> {
    if target.scope == Scope::Boot {
        ensure!(
            user == Some("LocalService"),
            "Windows boot requires explicit --user LocalService"
        );
        Ok(LOCAL_SERVICE.to_owned())
    } else {
        ensure!(user.is_none(), "login uses the current account");
        let sid = caller_sid()?;
        ensure!(
            !matches!(sid.as_str(), "S-1-5-18" | "S-1-5-19" | "S-1-5-20"),
            "login requires a user account"
        );
        Ok(sid)
    }
}

#[cfg(windows)]
pub(super) fn check_identity(account: &str) -> Result<()> {
    ensure!(
        caller_sid()? == account,
        "unexpected scheduled task account"
    );
    Ok(())
}

#[cfg(windows)]
const BRIDGE: &str = r#"
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
$s=New-Object -ComObject Schedule.Service
$s.Connect()
$f=$s.GetFolder('\')
$name=$env:QT_TASK_LABEL
if($env:QT_TASK_OP -eq 'create') {
    $sid=[Security.Principal.SecurityIdentifier]::new($env:QT_TASK_SID)
    $usr=$sid.Translate([Security.Principal.NTAccount]).Value
    $type=if($sid.Value -eq 'S-1-5-19'){5}else{3}
    $null=$f.RegisterTask($name,$env:QT_TASK_XML,2,$usr,$null,$type,$null)
    return
}
$t=$f.GetTasks(1) | Where-Object { $_.Name -ceq $name } | Select-Object -First 1
if($env:QT_TASK_OP -eq 'exists'){($null -ne $t) | ConvertTo-Json -Compress;return}
if($null -eq $t){'null';return}
$d=$t.Definition
$id=$d.Principal.UserId
if($id -notmatch '^S-1-'){$id=[Security.Principal.NTAccount]::new($id).Translate([Security.Principal.SecurityIdentifier]).Value}
$sha=[Security.Cryptography.SHA256]::Create()
$version=[BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($t.Xml)))
if($env:QT_TASK_OP -eq 'delete') {
    if($version -cne $env:QT_TASK_VERSION){throw 'Task changed'}
    $f.DeleteTask($name,0)
    return
}
@{sid=$id;action_count=$d.Actions.Count;trigger_count=$d.Triggers.Count;trigger=$d.Triggers.Item(1).Type;logon=$d.Principal.LogonType;run_level=$d.Principal.RunLevel;exe=$d.Actions.Item(1).Path;args=$d.Actions.Item(1).Arguments;marker=$d.RegistrationInfo.Description;version=$version;enabled=$t.Enabled -and $d.Triggers.Item(1).Enabled} | ConvertTo-Json -Compress
"#;

#[cfg(windows)]
fn manager(label: &str, account: &str, op: &str, xml: &str, version: &str) -> Result<Value> {
    let out =
        std::process::Command::new(system_dir()?.join("WindowsPowerShell/v1.0/powershell.exe"))
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                BRIDGE,
            ])
            .env("QT_TASK_LABEL", label)
            .env("QT_TASK_SID", account)
            .env("QT_TASK_OP", op)
            .env("QT_TASK_XML", xml)
            .env("QT_TASK_VERSION", version)
            .stdin(std::process::Stdio::null())
            .output()?;
    ensure!(
        out.status.success(),
        "Windows Task Scheduler {op} failed: {}",
        String::from_utf8_lossy(&out.stderr)
            .chars()
            .take(512)
            .collect::<String>()
    );
    if matches!(op, "query" | "exists") {
        Ok(serde_json::from_slice(&out.stdout)?)
    } else {
        Ok(Value::Null)
    }
}

#[cfg(windows)]
pub(super) fn legacy_registered(target: &Target) -> Result<bool> {
    let label = target.label_for(crate::compat::V11)?;
    manager(&label, "", "exists", "", "")?
        .as_bool()
        .context("invalid registration status")
}

#[cfg(windows)]
pub(super) fn register(target: &Target, job: &Job, install: bool) -> Result<Value> {
    let label = target.label()?;
    let xml = task(&label, job)?;
    if install {
        manager(&label, &job.account, "create", &xml, "")?;
    }
    Ok(json!({"task":label,"configuration":xml}))
}

#[cfg(windows)]
pub(super) fn inspect(target: &Target, uninstall: bool) -> Result<Value> {
    let label = target.label()?;
    let account = account(
        target,
        (target.scope == Scope::Boot).then_some("LocalService"),
    )?;
    let state = manager(&label, &account, "query", "", "")?;
    if !state.is_null() {
        ownership(&label, &account, &state)?;
        if uninstall {
            manager(
                &label,
                &account,
                "delete",
                "",
                state["version"].as_str().context("missing task version")?,
            )?;
        }
    }
    Ok(
        json!({"action":if uninstall{"uninstall"}else{"status"},"scope":target.scope.name(),"label":label,
        "registered":!uninstall&&!state.is_null(),"configured":!uninstall&&state["enabled"]==true,
        "removed":uninstall&&!state.is_null()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scheduler_marker_binds_identity_program_and_literal_arguments() -> Result<()> {
        for sid in ["S-1-5-21-10-10-20-1010", LOCAL_SERVICE] {
            let job = Job {
                exe: r"C:\Program Files\Q&T\qt.exe".into(),
                args: vec!["biber-watch".into(), r"C:\研究 甲\file.tex".into()],
                account: sid.into(),
                inputs: String::new(),
                env: BTreeMap::new(),
            };
            let label = "org.lumathesis.biber.login.test";
            let xml = task(label, &job)?;
            let doc = roxmltree::Document::parse(&xml)?;
            let read = |tag: &str| {
                doc.descendants()
                    .find(|n| n.has_tag_name(tag))
                    .unwrap()
                    .text()
                    .unwrap()
            };
            assert_eq!(read("Command"), job.exe);
            assert_eq!(read("RunLevel"), "LeastPrivilege");
            assert!(xml.contains(if sid == LOCAL_SERVICE {
                "<BootTrigger>"
            } else {
                "<LogonTrigger>"
            }));
            let mut state = json!({"exe":job.exe,"args":read("Arguments"),"sid":sid,"trigger_count":1,
                "action_count":1,"trigger":if sid==LOCAL_SERVICE{8}else{9},"logon":if sid==LOCAL_SERVICE{5}else{3},"run_level":0,"marker":read("Description")});
            ownership(label, sid, &state)?;
            state["args"] = json!("unrelated");
            assert!(ownership(label, sid, &state).is_err());
        }
        assert!(quoted("%ProgramFiles%").is_err());
        assert!(quoted("a\"b").is_err());
        assert!(quoted("a\nb").is_err());
        assert_eq!(quoted("C:\\")?, "\"C:\\\\\"");
        Ok(())
    }
}
