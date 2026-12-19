//! Exercise public names, upgrades and cleanup against the installed binary.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};

const NAMES: [&str; 6] = [
    "quilltrace",
    "quilltrace-study",
    "quilltrace-writing",
    "quilltrace-figures",
    "quilltrace-review",
    "quilltrace-deliver",
];

fn current(text: &str) {
    let canonical = text.to_ascii_lowercase().replace(['-', '_', ' ', '.'], "");
    assert!(
        !canonical.contains(&["paper", "spine"].concat()),
        "retired identifier in {text:.120}"
    );
}

fn run(root: &Path, args: &[&str], success: bool) -> String {
    let result = Command::new(env!("CARGO_BIN_EXE_quilltrace"))
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    let out = String::from_utf8(result.stdout).unwrap();
    let err = String::from_utf8_lossy(&result.stderr);
    assert_eq!(
        result.status.success(),
        success,
        "{args:?} {err} {out:.120}"
    );
    current(&out);
    current(&err);
    out
}

#[test]
fn public_catalog_and_installed_skills() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let list = run(dir, &["skills", "list"], true);
    assert_eq!(list.lines().collect::<Vec<_>>(), NAMES);
    run(dir, &["skills", "install", "managed"], true);
    let receipt: Value =
        serde_json::from_str(&run(dir, &["skills", "verify", "managed"], true)).unwrap();
    assert_eq!(receipt["version"], env!("CARGO_PKG_VERSION"));
    for file in receipt["files"].as_object().unwrap().keys() {
        if file != "quilltrace/LICENSE" {
            current(&fs::read_to_string(dir.join("managed").join(file)).unwrap());
        }
    }
    for name in NAMES {
        let text = fs::read_to_string(dir.join("managed").join(name).join("SKILL.md")).unwrap();
        assert!(text.lines().any(|s| s == format!("name: {name}")));
    }
    let catalog: Value = serde_json::from_str(&run(
        dir,
        &["host", "tools", "--profile-root", "profile"],
        true,
    ))
    .unwrap();
    let tools = catalog["tools"].as_array().unwrap();
    assert!(tools.len() >= 34);
    assert!(tools.iter().all(|tool| {
        let name = tool["name"].as_str().unwrap();
        name.starts_with("quilltrace_") || name.starts_with("quilltrace5_")
    }));
    for stage in [
        "intake",
        "research",
        "contribution",
        "evidence",
        "draft",
        "figure",
        "review",
        "delivery",
    ] {
        run(
            dir,
            &[
                "host",
                "methods",
                "--local",
                "--profile-root",
                "profile",
                "--stage",
                stage,
                "--include-text",
            ],
            true,
        );
    }
}

#[test]
fn managed_upgrade_preserves_edits_unrelated_skills_and_rollback() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let store = dir.join("managed");
    let base = ["paper", "spine"].join("-");
    let mut files = json!({});
    for suffix in [
        "",
        "-study",
        "-followwriting",
        "-figures",
        "-review",
        "-deliver",
    ] {
        let name = format!("{base}{suffix}");
        fs::create_dir_all(store.join(&name)).unwrap();
        let rel = format!("{name}/SKILL.md");
        let text = format!("historical skill {suffix}");
        fs::write(store.join(&rel), &text).unwrap();
        files[rel] = json!(format!("{:x}", Sha256::digest(text.as_bytes())));
    }
    fs::write(
        store.join(".quilltrace-receipt.json"),
        json!({"version":"0.10.1","files":files}).to_string(),
    )
    .unwrap();
    let old = store.join(&base).join("SKILL.md");
    let cmd = |op: &str, success| run(dir, &["skills", op, "managed"], success);
    cmd("verify", true);
    fs::write(&old, "local notes").unwrap();
    cmd("update", false);
    assert_eq!(fs::read_to_string(&old).unwrap(), "local notes");
    fs::write(&old, "historical skill ").unwrap();
    fs::create_dir(store.join("quilltrace")).unwrap();
    cmd("update", false);
    fs::remove_dir(store.join("quilltrace")).unwrap();
    fs::write(store.join("my-skill"), "user file").unwrap();
    cmd("update", true);
    assert!(!old.exists());
    cmd("verify", true);
    cmd("rollback", true);
    assert!(old.exists());
    cmd("rollback", true);
    assert!(!old.exists());
    cmd("uninstall", true);
    assert_eq!(
        fs::read_to_string(store.join("my-skill")).unwrap(),
        "user file"
    );
}
