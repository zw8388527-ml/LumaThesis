//! Offline, pinned mirrors exercise the same manifest and archive validation as HTTPS.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Cursor, Read, Write},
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
    serde_json::from_slice(&bytes).unwrap()
}
fn channel(dir: &Path, verb: &str, value: &Value) -> Output {
    let bytes = serde_json::to_vec(value).unwrap();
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

#[test]
fn pinned_channel_roundtrip_rejects_identity_length_and_digest_changes() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let feed = fixture(d);
    assert_eq!(
        success(channel(d, "verify-update", &feed))["status"],
        "verified"
    );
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

#[test]
fn changing_archive_and_repinning_does_not_skip_per_file_checks() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let mut feed = fixture(d);
    let original = fs::read(d.join(name())).unwrap();
    for replacement in ["Launch.cmd", "../evil.cmd", "Injected.dll"] {
        let mut src = zip::ZipArchive::new(Cursor::new(&original)).unwrap();
        let mut dst = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..src.len() {
            let mut f = src.by_index(i).unwrap();
            let mut content = Vec::new();
            f.read_to_end(&mut content).unwrap();
            let mut label = f.name();
            if label == "Launch.cmd" {
                content.push(0);
                label = replacement;
            }
            dst.start_file(label, zip::write::SimpleFileOptions::default())
                .unwrap();
            dst.write_all(&content).unwrap();
        }
        let mutated = dst.finish().unwrap().into_inner();
        feed["editions"]["web-plugin"]["bytes"] = json!(mutated.len());
        feed["editions"]["web-plugin"]["sha256"] = json!(hash(&mutated));
        fs::write(d.join(name()), &mutated).unwrap();
        let status = channel(d, "verify-update", &feed);
        assert!(!status.status.success(), "accepted {replacement}");
        assert!(!d.join("evil.cmd").exists());
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn activate_verified_native_candidate_and_rollback_without_codex() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let feed = kit(d, CLI);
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
