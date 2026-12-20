//! Exercise public names, upgrades and cleanup against the installed binary.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};

const NAMES: [&str; 6] = [
    "lumathesis",
    "lumathesis-study",
    "lumathesis-writing",
    "lumathesis-figures",
    "lumathesis-review",
    "lumathesis-deliver",
];

fn current(text: &str) {
    let canonical = text.to_ascii_lowercase().replace(['-', '_', ' ', '.'], "");
    assert!(
        !canonical.contains(&["paper", "spine"].concat())
            && !canonical.contains(&["quill", "trace"].concat()),
        "retired identifier in {text:.120}"
    );
}

fn run(root: &Path, args: &[&str], success: bool) -> String {
    let result = Command::new(env!("CARGO_BIN_EXE_lumathesis"))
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
        if file != "lumathesis/LICENSE" {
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
        name.starts_with("lumathesis_") || name.starts_with("lumathesis5_")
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

fn historical_host(store: &Path, version: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let earlier = version == "0.10.1";
    let product = ["quill", "trace"].concat();
    let base = if earlier {
        ["paper", "spine"].join("-")
    } else {
        product.clone()
    };
    let mut files = json!({});
    for stage in ["", "-study", "-writing", "-figures", "-review", "-deliver"] {
        let suffix = if earlier && stage == "-writing" {
            "-followwriting"
        } else {
            stage
        };
        let name = format!("{base}{suffix}");
        fs::create_dir_all(store.join(&name)).unwrap();
        let rel = format!("{name}/SKILL.md");
        let text = format!("historical skill {suffix}");
        fs::write(store.join(&rel), &text).unwrap();
        files[rel] = json!(format!("{:x}", Sha256::digest(text.as_bytes())));
    }
    let receipt = store.join(format!(".{product}-receipt.json"));
    fs::write(
        &receipt,
        json!({"version":version,"files":files}).to_string(),
    )
    .unwrap();
    (receipt, store.join(&base).join("SKILL.md"))
}
#[test]
fn managed_upgrade_preserves_edits_unrelated_skills_and_rollback() {
    for version in ["0.10.1", "0.11.0"] {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let store = dir.join("managed");
        let (receipt, old) = historical_host(&store, version);
        let bytes = fs::read(&receipt).unwrap();
        let cmd = |op: &str, success| run(dir, &["skills", op, "managed"], success);
        let info: Value = serde_json::from_str(&cmd("verify", true)).unwrap();
        assert_eq!(info["version"], version);
        assert_eq!(info["upgrade_available"], true);
        cmd("install", false);
        fs::write(&old, "local notes").unwrap();
        cmd("update", false);
        assert_eq!(fs::read_to_string(&old).unwrap(), "local notes");
        fs::write(&old, "historical skill ").unwrap();
        fs::create_dir(store.join("lumathesis")).unwrap();
        cmd("update", false);
        fs::remove_dir(store.join("lumathesis")).unwrap();
        fs::write(store.join("my-skill"), "user file").unwrap();
        cmd("update", true);
        assert!(!old.exists() && !receipt.exists());
        cmd("verify", true);
        // A different installation in a restored directory must not be overwritten.
        fs::create_dir(old.parent().unwrap()).unwrap();
        fs::write(&old, "unmanaged").unwrap();
        cmd("rollback", false);
        assert_eq!(fs::read_to_string(&old).unwrap(), "unmanaged");
        cmd("verify", true);
        fs::remove_file(&old).unwrap();
        fs::remove_dir(old.parent().unwrap()).unwrap();
        cmd("rollback", true);
        assert!(old.exists());
        assert_eq!(fs::read(&receipt).unwrap(), bytes);
        cmd("verify", true);
        cmd("rollback", true);
        assert!(!old.exists());
        cmd("uninstall", true);
        assert_eq!(
            fs::read_to_string(store.join("my-skill")).unwrap(),
            "user file"
        );
    }
}

#[test]
fn historical_backup_and_conflicting_receipts_are_handled_conservatively() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let store = dir.join("managed");
    let brand = ["quill", "trace"].concat();
    let backup = store.join(format!(".{brand}-backup"));
    let (receipt, file) = historical_host(&backup, "0.11.0");
    let cmd = |op: &str, success| run(dir, &["skills", op, "managed"], success);
    fs::write(&file, "modified").unwrap();
    cmd("rollback", false);
    assert_eq!(fs::read_to_string(&file).unwrap(), "modified");
    fs::write(&file, "historical skill ").unwrap();
    cmd("rollback", true);
    let receipt = store.join(receipt.file_name().unwrap());
    cmd("verify", true);
    let conflict = store.join(".lumathesis-receipt.json");
    fs::copy(&receipt, &conflict).unwrap();
    for op in ["verify", "update", "uninstall", "rollback"] {
        cmd(op, false);
    }
    fs::remove_file(conflict).unwrap();
    let lock = fs::File::create(store.join(format!(".{brand}.lock"))).unwrap();
    fs2::FileExt::try_lock_exclusive(&lock).unwrap();
    cmd("update", false);
    drop(lock);
    cmd("update", true);
    cmd("verify", true);
}
