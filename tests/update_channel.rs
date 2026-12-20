//! Offline, pinned mirrors exercise the same manifest and archive validation as HTTPS.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const CLI: &str = env!("CARGO_BIN_EXE_lumathesis");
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
    format!("LumaThesis-{VERSION}-windows-x64.zip")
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
fn fixture(dir: &Path) {
    let mut marker = [0u8; 512].to_vec();
    marker[..2].copy_from_slice(b"MZ");
    marker[60] = 64;
    marker[64..70].copy_from_slice(b"PE\0\0\x64\x86");
    marker[86] = 2;
    marker[88..90].copy_from_slice(b"\x0b\x02");
    marker.extend_from_slice(format!("lumathesis.web-plugin/{VERSION}/windows-x64").as_bytes());
    fs::write(dir.join("fixture.exe"), marker).unwrap();
    let result = run(
        dir,
        &[
            "pack",
            "--exe",
            "fixture.exe",
            "--output",
            &name(),
            "--channel-output",
            "channel.json",
        ],
    );
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("Authenticode"));
    assert!(!dir.join(name()).exists());
    assert!(!dir.join("channel.json").exists());
}

fn signed_distribution(d: &Path) -> Value {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("distribution");
    for file in ["channel.json", "channel.json.sig", &name()] {
        fs::copy(root.join(file), d.join(file)).unwrap();
    }
    serde_json::from_slice(&fs::read(d.join("channel.json")).unwrap()).unwrap()
}

/// Distinguish an untrusted test root from other errors hidden behind
/// Get-AuthenticodeSignature's generic UnknownError status.
#[cfg(windows)]
#[test]
fn windows_checks_the_pinned_release_with_winverifytrust() {
    use std::{io::Read, os::windows::ffi::OsStrExt};
    use windows_sys::Win32::{
        Foundation::CERT_E_UNTRUSTEDROOT,
        Security::WinTrust::{
            WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
            WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_FILE, WTD_STATEACTION_IGNORE, WTD_UI_NONE,
            WinVerifyTrust,
        },
    };

    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let feed = signed_distribution(d);
    let receipt = success(channel(d, "verify-update", &feed));
    assert_eq!(receipt["signature"]["verified"], true);
    assert_eq!(receipt["authenticode"]["verified"], true);
    let mut zip = zip::ZipArchive::new(fs::File::open(d.join(name())).unwrap()).unwrap();
    let mut bytes = Vec::new();
    zip.by_name("lumathesis.exe")
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    assert_eq!(hash(&bytes), receipt["release"]["executable_sha256"]);
    let exe = d.join("lumathesis.exe");
    fs::write(&exe, bytes).unwrap();
    let path: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: path.as_ptr(),
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        dwStateAction: WTD_STATEACTION_IGNORE,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: the tagged union selects the file descriptor, and the NUL-terminated
    // path, descriptor, action and data live throughout the synchronous call.
    let status =
        unsafe { WinVerifyTrust(std::ptr::null_mut(), &mut action, (&raw mut data).cast()) };
    let self_issued = receipt["authenticode"]["self_issued"] == true;
    assert!(
        status == 0 || (self_issued && status == CERT_E_UNTRUSTEDROOT),
        "unexpected WinVerifyTrust result {status:#010X}, self-issued={self_issued}"
    );
    if std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
        && let Some(path) = std::env::var_os("GITHUB_STEP_SUMMARY")
    {
        use std::io::Write;
        let trust = if status == 0 {
            "trusted by Windows"
        } else {
            "CERT_E_UNTRUSTEDROOT (pinned self-signed publisher, not trusted by Windows)"
        };
        let mut summary = fs::OpenOptions::new().append(true).open(path).unwrap();
        writeln!(summary, "WinVerifyTrust {status:#010X} — {trust}.").unwrap();
    }
}

#[test]
fn release_requires_a_trusted_signature_even_if_repinned() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    fixture(d);
    let feed = signed_distribution(d);
    let path = d.join("channel.json.sig");
    let original = fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();
    assert!(!channel(d, "verify-update", &feed).status.success());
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
    assert_eq!(result["authenticode"]["verified"], true);
    assert_eq!(result["authenticode"]["algorithm"], "RSA-SHA256");
    assert_eq!(result["authenticode"]["system_trust_checked"], false);
    assert_eq!(result["authenticode"]["timestamp_attribute_present"], true);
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
    let path = d.join("managed/lumathesis-install.json");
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

#[test]
fn authenticode_verifies_the_pe_content_signature_and_pinned_leaf() {
    use authenticode::{AttributeCertificateIterator, PeTrait};
    use cms::cert::x509::Certificate;
    use der::{DecodePem, Encode};
    use object::read::pe::PeFile64;
    use std::io::Read;

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("distribution");
    let mut zip = zip::ZipArchive::new(fs::File::open(root.join(name())).unwrap()).unwrap();
    let mut bytes = Vec::new();
    zip.by_name("lumathesis.exe")
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    let temp = tempfile::tempdir().unwrap();
    let verify = |bytes: &[u8]| {
        fs::write(temp.path().join("test.exe"), bytes).unwrap();
        run(temp.path(), &["verify-authenticode", "test.exe"])
    };
    let report = success(verify(&bytes));
    assert_eq!(report["policy"], "pinned_leaf");
    assert_eq!(report["verified"], true);
    let pe = PeFile64::parse(&bytes[..]).unwrap();
    let location = pe.certificate_table_range().unwrap().unwrap();
    let signature = AttributeCertificateIterator::new(&pe)
        .unwrap()
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .get_authenticode_signature()
        .unwrap();
    let cert = fs::read_to_string(root.join("authenticode.pem")).unwrap();
    let der = cert
        .split_inclusive("-----END CERTIFICATE-----")
        .filter_map(|s| Certificate::from_pem(s.trim()).ok())
        .map(|c| c.to_der().unwrap())
        .find(|b| hash(b) == report["certificate_sha256"])
        .unwrap();
    let locate = |needle: &[u8]| {
        location.start
            + bytes[location.clone()]
                .windows(needle.len())
                .position(|p| p == needle)
                .unwrap()
    };
    let edits = [
        (
            pe.section_data_range(1).unwrap().start,
            "PE digest mismatch",
        ),
        (
            locate(signature.signature()),
            "invalid Authenticode signature",
        ),
        (locate(&der) + der.len() - 1, "missing pinned certificate"),
    ];
    for (i, why) in edits {
        bytes[i] ^= 1;
        let out = verify(&bytes);
        assert!(!out.status.success());
        let msg = String::from_utf8_lossy(&out.stderr);
        assert!(msg.contains(why), "{msg}");
        bytes[i] ^= 1;
    }
    bytes.push(0);
    assert!(!verify(&bytes).status.success());
}
