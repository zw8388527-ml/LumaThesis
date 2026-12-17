//! An embedded Ed25519 public key authenticates the channel before parsing any URLs.
//! Offline mirrors require a separate channel digest. Never execute a launcher
//! from the ZIP, consult executable search paths, or follow a redirect.
use super::{
    NAME, RECEIPT, State, VERSION, directory, lock_installer, lock_profile, package, read_state,
};
use crate::{save_json, sha};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signature, VerifyingKey, pkcs8::DecodePublicKey};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub(super) const SUPPORTED: bool = cfg!(all(target_os = "windows", target_arch = "x86_64"));
const BASE: &str = "https://raw.githubusercontent.com/zw8388527-ml/QuillTrace/main/distribution/";
pub(super) const CHANNEL: &str =
    "https://raw.githubusercontent.com/zw8388527-ml/QuillTrace/main/distribution/channel.json";
const KEY_PEM: &str = include_str!("../distribution/release-ed25519.pem");
const MAX_SIGNATURE: u64 = 256;
const SIGNATURE_NAME: &str = "channel.json.sig";
const FORMAT: &str = "quilltrace-editions/1";
const MAX_CHANNEL: u64 = 64 << 10;
const MAX_ARCHIVE: u64 = 128 << 20;
const MAX_EXECUTABLE: u64 = 192 << 20;
const INTERVAL: i64 = 24 * 3600;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct Settings {
    pub enabled: bool,
    pub checked_at: i64,
    pub high_water: u64,
}
#[derive(clap::Args, Default)]
pub struct Feed {
    /// Offline copy of the official channel. Requires a separately trusted SHA-256.
    #[arg(long, requires = "sha256")]
    channel: Option<PathBuf>,
    #[arg(long, requires = "channel")]
    sha256: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Channel {
    format: String,
    editions: Editions,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Editions {
    #[serde(rename = "web-plugin")]
    plugin: Entry,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    edition: String,
    platform: String,
    version: String,
    sequence: u64,
    bytes: u64,
    sha256: String,
    executable_sha256: String,
    file: String,
}

pub(super) fn sequence(version: &str) -> Result<u64> {
    let parts = version.split('.').collect::<Vec<_>>();
    ensure!(
        parts.len() == 3,
        "expected a stable major.minor.patch version"
    );
    let mut n = 0;
    for part in parts {
        ensure!(
            (1..=3).contains(&part.len())
                && part.bytes().all(|c| c.is_ascii_digit())
                && (part == "0" || !part.starts_with('0')),
            "invalid release version"
        );
        n = n * 1000 + part.parse::<u64>()?;
    }
    ensure!(n > 0, "zero release");
    Ok(n)
}

fn filename(v: &str) -> String {
    format!("QuillTrace-{v}-windows-x64.zip")
}
fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn is_digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn publisher() -> Result<VerifyingKey> {
    let key = VerifyingKey::from_public_key_pem(KEY_PEM).context("invalid embedded release key")?;
    ensure!(!key.is_weak(), "weak Ed25519 public key");
    Ok(key)
}
fn authenticate(data: &[u8], signature: &[u8], key: &VerifyingKey) -> Result<Entry> {
    ensure!(
        data.len() as u64 <= MAX_CHANNEL && signature.len() as u64 <= MAX_SIGNATURE,
        "channel or signature too large"
    );
    let text = std::str::from_utf8(signature)?
        .strip_suffix('\n')
        .unwrap_or(std::str::from_utf8(signature)?);
    let encoded = text.strip_suffix('\r').unwrap_or(text);
    let raw = STANDARD
        .decode(encoded)
        .context("invalid release signature encoding")?;
    let signature = Signature::from_slice(&raw).context("invalid release signature size")?;
    // Git for Windows can check out channel.json as CRLF. The signed wire
    // representation is UTF-8 with LF. Do not reserialize JSON or trim bytes.
    let normalized = std::str::from_utf8(data)?.replace("\r\n", "\n");
    key.verify_strict(normalized.as_bytes(), &signature)
        .context("untrusted Ed25519 channel signature")?;
    parse_channel(normalized.as_bytes())
}
fn attestation() -> Result<Value> {
    Ok(
        json!({"algorithm":"Ed25519","public_key_sha256":digest(publisher()?.as_bytes()),"verified":true}),
    )
}
fn parse_channel(data: &[u8]) -> Result<Entry> {
    let channel: Channel = serde_json::from_slice(data)?;
    let e = channel.editions.plugin;
    ensure!(
        channel.format == FORMAT && e.edition == "web-plugin" && e.platform == "windows-x64",
        "wrong channel format, edition or platform"
    );
    ensure!(
        e.sequence == sequence(&e.version)? && e.file == format!("{BASE}{}", filename(&e.version)),
        "untrusted release URL or invalid sequence"
    );
    ensure!(
        (1..=MAX_ARCHIVE).contains(&e.bytes)
            && is_digest(&e.sha256)
            && is_digest(&e.executable_sha256),
        "invalid release length or SHA-256"
    );
    Ok(e)
}

fn local(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let text = path.to_string_lossy();
    ensure!(
        !text.contains("://") && !text.starts_with("//") && !text.starts_with(r"\\"),
        "expected a local file"
    );
    let info = path.symlink_metadata()?;
    ensure!(
        info.is_file() && info.len() <= limit,
        "invalid local file or size"
    );
    let mut buf = Vec::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut buf)?;
    ensure!(buf.len() as u64 <= limit, "local file too large");
    Ok(buf)
}

fn fetch(url: &str, limit: u64) -> Result<Vec<u8>> {
    ensure!(url.starts_with(BASE), "untrusted update URL");
    #[cfg(windows)]
    let curl =
        PathBuf::from(env::var_os("SystemRoot").context("missing Windows system directory")?)
            .join("System32")
            .join("curl.exe");
    #[cfg(not(windows))]
    let curl = PathBuf::from("/usr/bin/curl");
    ensure!(
        curl.is_absolute() && curl.is_file(),
        "system curl unavailable"
    );
    // Disable curlrc, certificate overrides, redirects and protocol fallback.
    let mut cmd = Command::new(curl);
    for var in [
        "CURL_CA_BUNDLE",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
        "SSLKEYLOGFILE",
    ] {
        cmd.env_remove(var);
    }
    let mut child = cmd
        .args([
            "-q",
            "--silent",
            "--fail",
            "--proto",
            "=https",
            "--connect-timeout",
            "5",
            "--max-time",
            if url == CHANNEL || url.ends_with(".sig") {
                "15"
            } else {
                "120"
            },
            "--max-filesize",
            &limit.to_string(),
            "--write-out",
            "%{http_code}",
            "--",
            url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut bytes = Vec::new();
    let copied = child
        .stdout
        .take()
        .context("missing HTTPS response")?
        .take(limit + 4)
        .read_to_end(&mut bytes);
    let status = child.wait()?;
    copied?;
    ensure!(
        status.success() && bytes.ends_with(b"200") && bytes.len() as u64 <= limit + 3,
        "HTTPS update failed or exceeded its size limit ({status})"
    );
    bytes.truncate(bytes.len() - 3);
    Ok(bytes)
}

impl Feed {
    fn entry(&self) -> Result<Entry> {
        let bytes = if let Some(path) = &self.channel {
            let expected = self
                .sha256
                .as_deref()
                .context("pin the offline channel digest")?;
            ensure!(is_digest(expected), "invalid channel SHA-256");
            let bytes = local(path, MAX_CHANNEL)?;
            ensure!(digest(&bytes) == expected, "untrusted offline channel");
            bytes
        } else {
            fetch(CHANNEL, MAX_CHANNEL)?
        };
        let sig = if let Some(path) = &self.channel {
            local(&path.with_file_name(SIGNATURE_NAME), MAX_SIGNATURE)?
        } else {
            fetch(&format!("{BASE}{SIGNATURE_NAME}"), MAX_SIGNATURE)?
        };
        authenticate(&bytes, &sig, &publisher()?)
    }

    fn verify(&self, e: &Entry, stage: &Path) -> Result<Value> {
        let bytes = match &self.channel {
            Some(path) => local(&path.with_file_name(filename(&e.version)), e.bytes)?,
            None => fetch(&e.file, e.bytes)?,
        };
        inspect(&bytes, e, stage)?;
        verify_executable(&stage.join("quilltrace.exe"))
    }
}

fn inspect(bytes: &[u8], e: &Entry, stage: &Path) -> Result<()> {
    ensure!(
        bytes.len() as u64 == e.bytes && digest(bytes) == e.sha256,
        "archive size or SHA-256 mismatch"
    );
    // The publisher emits a flat, comment-free ZIP32. Check the physical count
    // as well as ZipArchive::len because duplicate central names can be folded.
    let expected = package::payload(Vec::new()).len() + 1;
    let tail = bytes.last_chunk::<22>().context("truncated archive")?;
    ensure!(
        &tail[..8] == b"PK\x05\x06\0\0\0\0"
            && tail[20..] == [0, 0]
            && tail[8..10] == (expected as u16).to_le_bytes()
            && tail[10..12] == tail[8..10],
        "unexpected ZIP member count or layout"
    );
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
    ensure!(
        zip.offset() == 0 && zip.len() == expected,
        "unexpected or duplicate ZIP entry"
    );
    let mut names = package::payload(Vec::new());
    names.insert("edition.json", Vec::new());
    for i in 0..zip.len() {
        let mut member = zip.by_index(i)?;
        let (name, _) = names
            .remove_entry(member.name())
            .context("unexpected ZIP member")?;
        ensure!(
            member.name_raw() == name.as_bytes()
                && member.is_file()
                && !member.is_symlink()
                && !member.encrypted()
                && member.enclosed_name().is_some(),
            "invalid ZIP member"
        );
        let cap = match name {
            "quilltrace.exe" => MAX_EXECUTABLE,
            "WINDOWS.md" | "LICENSE" => 1 << 20,
            _ => MAX_CHANNEL,
        };
        let size = member.size();
        ensure!((1..=cap).contains(&size), "invalid member size");
        let mut data = Vec::new();
        member.by_ref().take(size + 1).read_to_end(&mut data)?;
        ensure!(data.len() as u64 == size, "wrong decompressed size");
        if name == "quilltrace.exe" {
            package::windows_x64(&data)?;
            ensure!(
                digest(&data) == e.executable_sha256,
                "executable SHA-256 mismatch"
            );
            let id = format!("quilltrace.web-plugin/{}/windows-x64", e.version);
            ensure!(
                regex::bytes::Regex::new(&regex::escape(&id))?.is_match(&data),
                "missing matching QuillTrace executable version"
            );
        }
        // Only fixed names from our whitelist are ever written to disk.
        crate::save(&stage.join(name), data)?;
    }
    let manifest = stage.join("edition.json");
    package::verify(&manifest, None)?;
    let m = crate::load(&manifest)?;
    ensure!(
        m["sequence"] == e.sequence
            && m["version"] == e.version
            && m["binary_id"] == format!("quilltrace.web-plugin/{}/windows-x64", e.version),
        "release identity mismatch"
    );
    Ok(())
}

pub(super) fn verify_executable(exe: &Path) -> Result<Value> {
    let bytes = local(exe, MAX_EXECUTABLE)?;
    package::windows_x64(&bytes)?;
    crate::windows_signature::verify(&bytes)
}

pub(super) fn pack(exe: &Path, output: &Path, channel: Option<&Path>) -> Result<Value> {
    let Some(channel) = channel else {
        return package::pack(exe, output);
    };
    ensure!(
        channel.file_name().is_some_and(|s| s == "channel.json")
            && channel.with_file_name(filename(VERSION)) == output,
        "expected channel.json and {} in one directory",
        filename(VERSION)
    );
    verify_executable(exe).context("publish only an Authenticode-signed executable")?;
    let mut result = package::pack(exe, output)?;
    let entry = Entry {
        edition: "web-plugin".into(),
        platform: "windows-x64".into(),
        version: VERSION.into(),
        sequence: sequence(VERSION)?,
        bytes: output.metadata()?.len(),
        sha256: sha(output)?,
        executable_sha256: sha(exe)?,
        file: format!("{BASE}{}", filename(VERSION)),
    };
    let stage = tempfile::tempdir()?;
    inspect(&local(output, MAX_ARCHIVE)?, &entry, stage.path())?;
    result["authenticode"] = verify_executable(&stage.path().join("quilltrace.exe"))?;
    save_json(
        channel,
        &Channel {
            format: FORMAT.into(),
            editions: Editions { plugin: entry },
        },
    )?;
    result["needs_signature"] = json!(true);
    result["channel"] = json!(channel);
    result["channel_sha256"] = json!(sha(channel)?);
    Ok(result)
}

pub(super) fn verify(feed: &Feed) -> Result<Value> {
    let e = feed.entry()?;
    let stage = tempfile::tempdir()?;
    let windows = feed.verify(&e, stage.path())?;
    Ok(json!({"status":"verified","release":e,"signature":attestation()?,"authenticode":windows}))
}

fn newer(state: &State, entry: &Entry) -> Result<bool> {
    let live = state.active.as_ref().context("install the plugin first")?;
    let version = sequence(&live.version)?;
    ensure!(
        entry.sequence >= state.updates.high_water.max(version),
        "downgrade blocked"
    );
    if entry.sequence == version {
        ensure!(
            live.files.get(NAME) == Some(&entry.executable_sha256),
            "conflicting release with the same version"
        );
        return Ok(false);
    }
    Ok(true)
}

pub(super) fn check(feed: &Feed, dest: &Path) -> Result<bool> {
    let entry = feed.entry()?;
    let state = read_state(dest)?;
    let status = if state.active.is_none() {
        "not_installed"
    } else if !SUPPORTED {
        "unsupported_platform"
    } else if newer(&state, &entry)? {
        "update_available"
    } else {
        "up_to_date"
    };
    println!(
        "{}",
        serde_json::to_string_pretty(
            &json!({"status":status,"release":entry,"signature":attestation()?})
        )?
    );
    Ok(true)
}

pub(super) fn upgrade(dest: &Path, feed: &Feed, automatic: bool) -> Result<Value> {
    ensure!(SUPPORTED, "installation requires Windows x64");
    let state = read_state(dest)?;
    let live = state.active.as_ref().context("install the plugin first")?;
    if automatic {
        ensure!(state.updates.enabled, "automatic updates disabled");
    }
    let e = feed.entry()?;
    if !newer(&state, &e)? {
        return Ok(json!({"status":"up_to_date","version":e.version}));
    }
    if lock_profile(&live.profile).is_err() {
        return Ok(json!({"status":"update_pending","available":e.version,
            "message":"Stop the workbench before upgrading."}));
    }
    let stage = tempfile::Builder::new()
        .prefix(".upgrade-")
        .tempdir_in(dest)?;
    feed.verify(&e, stage.path())?;
    let program = stage.path().join("quilltrace.exe");
    ensure!(
        sha(&program)? == e.executable_sha256,
        "executable changed after verification"
    );
    // The candidate contains the new skill texts and installer. It repeats the
    // manifest check and checks the active ID and version under the install lock.
    let mut cmd = Command::new(&program);
    cmd.current_dir(stage.path())
        .args(["plugin", "update", "--dest"])
        .arg(dest)
        .arg("--manifest")
        .arg(stage.path().join("edition.json"))
        .arg("--from-id")
        .arg(&live.id);
    if automatic {
        cmd.arg("--automatic");
    }
    let out = cmd.stdin(Stdio::null()).output()?;
    ensure!(
        out.status.success(),
        "release activation failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let after = read_state(dest)?;
    ensure!(
        after.active.as_ref().is_some_and(
            |r| r.version == e.version && r.files.get(NAME) == Some(&e.executable_sha256)
        ),
        "unexpected active release"
    );
    Ok(json!({"status":"updated","version":e.version,"restart_codex":after.registered}))
}

pub(super) fn configure(dest: &Path, enabled: bool) -> Result<Value> {
    ensure!(
        !enabled || SUPPORTED,
        "automatic updates require Windows x64"
    );
    let _lock = lock_installer(dest)?;
    let mut state = read_state(dest)?;
    ensure!(state.active.is_some(), "install the plugin first");
    state.updates.enabled = enabled;
    state.updates.checked_at = 0;
    save_json(&dest.join(RECEIPT), &state)?;
    Ok(json!({"updates":state.updates,"channel":CHANNEL}))
}

fn due(settings: &Settings, now: i64) -> bool {
    settings.enabled
        && (settings.checked_at == 0
            || settings.checked_at > now
            || now.saturating_sub(settings.checked_at) >= INTERVAL)
}

fn scheduled(dest: &Path) -> Result<Value> {
    {
        let _lock = lock_installer(dest)?;
        let mut state = read_state(dest)?;
        if !SUPPORTED || !state.updates.enabled {
            return Ok(json!({"status":"auto_update_off"}));
        }
        let now = chrono::Utc::now().timestamp();
        if !due(&state.updates, now) {
            return Ok(json!({"status":"recently_checked"}));
        }
        // Claim this interval before network I/O so parallel launches and offline
        // starts never repeatedly contact the channel. Manual upgrade bypasses it.
        state.updates.checked_at = now;
        save_json(&dest.join(RECEIPT), &state)?;
    }
    upgrade(dest, &Feed::default(), true)
}

pub(super) fn preflight(dest: &Path) -> Value {
    scheduled(dest)
        .unwrap_or_else(|e| json!({"status":"update_deferred","message":format!("{e:#}")}))
}

pub(crate) fn mcp_preflight() {
    if !SUPPORTED {
        return;
    }
    // Only an installed, active executable opts into the background check.
    let start = || -> Result<()> {
        let exe = env::current_exe()?;
        let root = exe.parent().context("missing executable folder")?;
        let Some(id) = root
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| uuid::Uuid::parse_str(s).is_ok())
        else {
            return Ok(());
        };
        let dest = directory(root.parent().context("missing install folder")?)?;
        background(&dest, Some(id))
    };
    let _ = start();
}

pub(super) fn background(dest: &Path, id: Option<&str>) -> Result<()> {
    let state = read_state(dest)?;
    if let Some(r) = state.active
        && id.is_none_or(|s| r.id == s)
        && due(&state.updates, chrono::Utc::now().timestamp())
    {
        let mut cmd = Command::new(r.root(dest).join(NAME));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let mut child = cmd
            .args(["plugin", "preflight", "--dest"])
            .arg(dest)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        std::thread::Builder::new().spawn(move || {
            let _ = child.wait();
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::Release;
    use super::*;

    #[test]
    fn daily_gate_handles_clock_changes_and_opt_out() {
        let mut config = Settings {
            enabled: true,
            checked_at: 10,
            high_water: 0,
        };
        assert!(!due(&config, 10 + INTERVAL - 1));
        assert!(due(&config, 10 + INTERVAL));
        assert!(due(&config, 5));
        config.enabled = false;
        assert!(!due(&config, 10 + INTERVAL));
    }

    #[test]
    fn signed_channel_requires_exact_bytes_and_expected_publisher() -> Result<()> {
        use ed25519_dalek::{Signer, SigningKey};
        let key = SigningKey::from_bytes(&[7; 32]);
        let wrong = SigningKey::from_bytes(&[8; 32]);
        let data = serde_json::to_string_pretty(
            &json!({"format":FORMAT,"editions":{"web-plugin":{
                "edition":"web-plugin","platform":"windows-x64","version":"0.4.0","sequence":4000,"bytes":100,
                "sha256":digest(b"kit"),"executable_sha256":digest(b"exe"),"file":format!("{BASE}{}",filename("0.4.0"))
            }}}),
        )? + "\n";
        let sig = STANDARD.encode(key.sign(data.as_bytes()).to_bytes());
        let validate =
            |bytes: &[u8], sig: &str| authenticate(bytes, sig.as_bytes(), &key.verifying_key());
        assert!(validate(data.as_bytes(), &sig).is_ok());
        assert!(validate(data.replace('\n', "\r\n").as_bytes(), &format!("{sig}\r\n")).is_ok());
        assert!(validate(data.trim_end().as_bytes(), &sig).is_err());
        assert!(validate(data.replace("100", "101").as_bytes(), &sig).is_err());
        assert!(validate(data.as_bytes(), "").is_err());
        assert!(validate(data.as_bytes(), &sig[..80]).is_err());
        assert!(authenticate(data.as_bytes(), sig.as_bytes(), &wrong.verifying_key()).is_err());
        assert!(authenticate(data.as_bytes(), sig.as_bytes(), &publisher()?).is_err());
        Ok(())
    }
    #[test]
    fn changing_archive_and_repinning_does_not_skip_per_file_checks() -> Result<()> {
        use std::io::Write;
        let d = tempfile::tempdir()?;
        let exe = d.path().join("fake.exe");
        let mut marker = vec![0u8; 512];
        marker[..2].copy_from_slice(b"MZ");
        marker[60] = 64;
        marker[64..70].copy_from_slice(b"PE\0\0\x64\x86");
        marker[86] = 2;
        marker[88..90].copy_from_slice(b"\x0b\x02");
        marker.extend_from_slice(format!("quilltrace.web-plugin/{VERSION}/windows-x64").as_bytes());
        fs::write(&exe, marker)?;
        let archive = d.path().join(filename(VERSION));
        package::pack(&exe, &archive)?;
        let original = fs::read(archive)?;
        let mut entry = Entry {
            edition: "web-plugin".into(),
            platform: "windows-x64".into(),
            version: VERSION.into(),
            sequence: sequence(VERSION)?,
            bytes: original.len() as u64,
            sha256: digest(&original),
            executable_sha256: sha(&exe)?,
            file: format!("{BASE}{}", filename(VERSION)),
        };
        inspect(&original, &entry, tempfile::tempdir()?.path())?;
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
            entry.bytes = mutated.len() as u64;
            entry.sha256 = digest(&mutated);
            let stage = tempfile::tempdir_in(d.path())?;
            assert!(
                inspect(&mutated, &entry, stage.path()).is_err(),
                "accepted {replacement}"
            );
            assert!(!d.path().join("evil.cmd").exists());
        }
        Ok(())
    }

    #[test]
    fn stable_sequence_and_rollback_floor() -> Result<()> {
        for invalid in [
            "0.0.0", "0.01.0", "1.2", "-1.2.3", "1.3.4-rc", "1.2.1000", "1.2.3.4", "2/3/4",
        ] {
            assert!(sequence(invalid).is_err());
        }
        let exe = digest(b"installed");
        let mut state = State {
            active: Some(Release {
                version: "0.2.0".into(),
                profile: "/local".into(),
                id: "active".into(),
                files: [(NAME.to_owned(), exe.clone())].into(),
            }),
            ..Default::default()
        };
        let mut entry = Entry {
            version: "0.2.0".into(),
            sequence: 2000,
            executable_sha256: exe,
            edition: "web-plugin".into(),
            platform: "windows-x64".into(),
            file: String::new(),
            bytes: 1,
            sha256: digest(b"kit"),
        };
        assert!(!newer(&state, &entry)?);
        entry.executable_sha256 = digest(b"altered");
        assert!(newer(&state, &entry).is_err());
        entry.sequence = 1000;
        assert!(newer(&state, &entry).is_err());
        entry.sequence = 3000;
        assert!(newer(&state, &entry)?);
        state.updates.high_water = 4000;
        assert!(newer(&state, &entry).is_err());
        Ok(())
    }

    #[test]
    fn offline_and_unsafe_channels_are_rejected() {
        let mut entry = Entry {
            version: "0.3.0".into(),
            sequence: 3000,
            executable_sha256: digest(b"exe"),
            edition: "web-plugin".into(),
            platform: "windows-x64".into(),
            file: format!("{BASE}{}", filename("0.3.0")),
            bytes: 4000,
            sha256: digest(b"zip"),
        };
        let encode = |e: &Entry| {
            serde_json::to_vec(&json!({"format":FORMAT,"editions":{"web-plugin":e}})).unwrap()
        };
        assert!(parse_channel(&encode(&entry)).is_ok());
        for url in [
            "http://raw.githubusercontent.com/file",
            "https://raw.githubusercontent.com/other/repo/file",
            "file:///tmp/qt.zip",
            &format!("{BASE}../file.zip"),
            &format!("{BASE}{}?url=https://example.org", filename("0.3.0")),
        ] {
            entry.file = url.to_string();
            assert!(parse_channel(&encode(&entry)).is_err());
        }
        let feed = Feed {
            channel: Some("https://example.org/file".into()),
            sha256: Some(digest(b"")),
        };
        assert!(feed.entry().is_err());
    }
}
