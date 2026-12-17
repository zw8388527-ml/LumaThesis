//! Offline, pinned mirrors exercise the same manifest and archive validation as HTTPS.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const CLI: &str = env!("CARGO_BIN_EXE_quilltrace");
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(CLI)
        .current_dir(dir)
        .arg("plugin")
        .args(args)
        .output()
        .unwrap()
}
fn success(result: Output) -> Value {
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    serde_json::from_slice(&result.stdout).unwrap()
}
fn name() -> String {
    format!("QuillTrace-{VERSION}-windows-x64.zip")
}
fn kit(dir: &Path, exe: &str) -> Value {
    let result = success(run(
        dir,
        &[
            "pack",
            "--exe",
            exe,
            "--output",
            &name(),
            "--channel-output",
            "channel.json",
        ],
    ));
    let bytes = fs::read(dir.join("channel.json")).unwrap();
    assert_eq!(hash(&bytes), result["channel_sha256"]);
    assert_eq!(result["needs_signature"], true);
    serde_json::from_slice(&bytes).unwrap()
}
fn channel(dir: &Path, verb: &str, value: &Value) -> Output {
    let bytes = fs::read(dir.join("channel.json"))
        .ok()
        .filter(|b| serde_json::from_slice::<Value>(b).as_ref().ok() == Some(value))
        .unwrap_or_else(|| serde_json::to_vec(value).unwrap());
    fs::write(dir.join("channel.json"), &bytes).unwrap();
    run(
        dir,
        &[
            verb,
            "--dest",
            "managed",
            "--channel",
            "channel.json",
            "--sha256",
            &hash(&bytes),
        ],
    )
}
// A minimal PE header for the archive reader. Never passed to the installer.
fn fixture(dir: &Path) -> Value {
    let mut marker = [0u8; 512].to_vec();
    marker[..2].copy_from_slice(b"MZ");
    marker[60] = 64;
    marker[64..70].copy_from_slice(b"PE\0\0\x64\x86");
    marker[86] = 2;
    marker[88..90].copy_from_slice(b"\x0b\x02");
    marker.extend_from_slice(format!("quilltrace.web-plugin/{VERSION}/windows-x64").as_bytes());
    fs::write(dir.join("fixture.exe"), marker).unwrap();
    kit(dir, "fixture.exe")
}

fn signed_distribution(d: &Path) -> Value {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("distribution");
    for file in ["channel.json", "channel.json.sig", &name()] {
        fs::copy(root.join(file), d.join(file)).unwrap();
    }
    serde_json::from_slice(&fs::read(d.join("channel.json")).unwrap()).unwrap()
}

#[test]
fn release_requires_a_trusted_signature_even_if_repinned() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let unsigned = fixture(d);
    assert!(!channel(d, "verify-update", &unsigned).status.success());
    let feed = signed_distribution(d);
    let path = d.join("channel.json.sig");
    let original = fs::read(&path).unwrap();
    fs::write(&path, b"bogus").unwrap();
    assert!(!channel(d, "check-updates", &feed).status.success());
    fs::write(&path, original).unwrap();
    let mut zip = fs::read(d.join(name())).unwrap();
    zip[99] ^= 1;
    fs::write(d.join(name()), zip).unwrap();
    let failed = channel(d, "verify-update", &feed);
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("SHA-256 mismatch"));
    assert!(!d.join("managed").exists());
}

#[test]
fn pinned_channel_roundtrip_rejects_identity_length_and_digest_changes() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let feed = signed_distribution(d);
    let result = success(channel(d, "verify-update", &feed));
    assert_eq!(result["status"], "verified");
    assert_eq!(result["signature"]["verified"], true);
    assert_eq!(result["signature"]["algorithm"], "Ed25519");
    assert_eq!(
        success(channel(d, "check-updates", &feed))["status"],
        "not_installed"
    );
    assert!(!d.join("managed").exists());
    assert!(
        !run(d, &["verify-update", "--channel", "channel.json"])
            .status
            .success()
    );
    assert!(
        !run(
            d,
            &[
                "verify-update",
                "--channel",
                "channel.json",
                "--sha256",
                &hash(b"untrusted")
            ]
        )
        .status
        .success()
    );
    for (key, value) in [
        ("file", json!("https://example.org/release.zip")),
        ("platform", json!("linux")),
        ("bytes", json!(12)),
        ("sequence", json!(1)),
        ("version", json!("0.2.0")),
        ("sha256", json!(hash(b"modified"))),
        ("executable_sha256", json!(hash(b"wrong.exe"))),
    ] {
        let mut bad = feed.clone();
        bad["editions"]["web-plugin"][key] = value;
        assert!(
            !channel(d, "verify-update", &bad).status.success(),
            "accepted invalid {key}"
        );
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn activate_verified_native_candidate_and_rollback_without_codex() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let feed = signed_distribution(d);
    let old = success(run(
        d,
        &[
            "install",
            "--dest",
            "managed",
            "--profile-root",
            "Profile",
            "--no-auto-update",
        ],
    ));
    // Model the pre-updater receipt without requiring a second compiler or a remote download.
    let path = d.join("managed/quilltrace-install.json");
    let mut receipt: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    receipt["active"]["version"] = json!("0.2.0");
    receipt.as_object_mut().unwrap().remove("updates");
    fs::write(&path, serde_json::to_vec(&receipt).unwrap()).unwrap();
    let result = success(channel(d, "upgrade", &feed));
    assert_eq!(result["status"], "updated");
    assert_eq!(result["version"], VERSION);
    assert_eq!(
        success(channel(d, "upgrade", &feed))["status"],
        "up_to_date"
    );
    let restored = success(run(d, &["rollback", "--dest", "managed"]));
    assert_eq!(restored["executable"], old["executable"]);
    assert_eq!(restored["updates"]["enabled"], false);
}
