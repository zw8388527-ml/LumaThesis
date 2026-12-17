//! Build a portable Windows kit. The native installer generates its marketplace
//! on the user's computer so it never ships workspaces or builder-specific paths.
use super::{VERSION, fs, json, load, sha};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io::Write, path::Path};
use zip::{ZipWriter, write::SimpleFileOptions};

pub(super) const FORMAT: &str = "quilltrace.web-plugin/1";
const BINARY_ID: &str = concat!(
    "quilltrace.web-plugin/",
    env!("CARGO_PKG_VERSION"),
    "/windows-x64"
);
const LAUNCHERS: &[(&str, &str)] = &[
    (
        "Install.cmd",
        "install --activate --manifest \"%~dp0edition.json\"",
    ),
    ("Launch.cmd", "launch"),
    ("Update.cmd", "update --manifest \"%~dp0edition.json\""),
    ("Rollback.cmd", "rollback"),
    ("Doctor.cmd", "doctor"),
    ("Stop.cmd", "stop"),
    ("Uninstall.cmd", "uninstall"),
    ("Verify.cmd", "check \"%~dp0edition.json\""),
    ("MCP.cmd", "mcp"),
];

pub(super) fn windows_x64(bytes: &[u8]) -> Result<()> {
    ensure!(
        bytes.len() >= 64 && &bytes[..2] == b"MZ",
        "expected a Windows executable"
    );
    let offset = u32::from_le_bytes(bytes[60..64].try_into()?) as usize;
    let header = bytes.get(offset..).context("invalid PE header offset")?;
    ensure!(
        header.len() >= 26
            && &header[..6] == b"PE\0\0\x64\x86"
            && &header[24..26] == b"\x0b\x02"
            && header[22] & 2 != 0
            && header[23] & 0x20 == 0,
        "expected a Windows x64 PE32+ executable"
    );
    Ok(())
}

pub(super) fn payload(exe: Vec<u8>) -> BTreeMap<&'static str, Vec<u8>> {
    let mut result = BTreeMap::from([
        ("quilltrace.exe", exe),
        ("LICENSE", include_bytes!("../LICENSE").to_vec()),
        ("WINDOWS.md", include_bytes!("../WINDOWS.md").to_vec()),
    ]);
    for &(file, action) in LAUNCHERS {
        let pause = if file == "MCP.cmd" { "" } else { "pause\r\n" };
        let cmd = format!(
            "@echo off\r\nsetlocal DisableDelayedExpansion\r\n\"%~dp0quilltrace.exe\" plugin {action}\r\nset \"rc=%errorlevel%\"\r\n{pause}exit /b %rc%\r\n"
        );
        result.insert(file, cmd.into_bytes());
    }
    result
}

pub(super) fn pack(exe: &Path, output: &Path) -> Result<Value> {
    let binary = fs::read(exe)?;
    windows_x64(&binary)?;
    let folder = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(folder)?;
    let mut tmp = tempfile::NamedTempFile::new_in(folder)?;
    let mut zip = ZipWriter::new(tmp.as_file_mut());
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut files = BTreeMap::new();
    for (name, data) in payload(binary) {
        zip.start_file(name, options)?;
        zip.write_all(&data)?;
        files.insert(
            name,
            json!({"bytes":data.len(),"sha256":format!("{:x}",Sha256::digest(&data))}),
        );
    }
    let manifest = json!({"format":FORMAT,"edition":"web-plugin","platform":"windows-x64",
        "version":VERSION,"sequence":super::update::sequence(VERSION)?,"binary_id":BINARY_ID,"files":files});
    zip.start_file("edition.json", options)?;
    serde_json::to_writer_pretty(&mut zip, &manifest)?;
    zip.finish()?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(output)
        .context("refusing to overwrite an existing ZIP")?;
    Ok(
        json!({"output":output,"bytes":output.metadata()?.len(),"sha256":sha(output)?,"version":VERSION}),
    )
}

pub(super) fn verify(path: &Path, source: Option<&Path>) -> Result<Value> {
    let root = path.parent().context("provide the path to edition.json")?;
    let data = load(path)?;
    ensure!(
        data["format"] == FORMAT
            && data["edition"] == "web-plugin"
            && data["platform"] == "windows-x64",
        "unsupported edition"
    );
    let files = data["files"].as_object().context("missing file list")?;
    let names = payload(Vec::new());
    ensure!(files.len() == names.len(), "wrong file count");
    // Only known names reach the filesystem. Never join arbitrary manifest keys.
    for name in names.keys() {
        let path = root.join(name);
        let expected = files
            .get(*name)
            .with_context(|| format!("missing {name}"))?;
        ensure!(
            path.is_file()
                && !path.is_symlink()
                && expected["bytes"] == path.metadata()?.len()
                && expected["sha256"] == sha(&path)?,
            "invalid package file {name}"
        );
    }
    if let Some(source) = source {
        ensure!(
            data["version"] == VERSION && files["quilltrace.exe"]["sha256"] == sha(source)?,
            "run the installer from the selected distribution"
        );
    }
    Ok(json!({"version":data["version"],"verified_files":files.len()}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portable_windows_kit_checks_binary_and_payload() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let exe = temp.path().join("fixture.exe");
        let zip_path = temp.path().join("test.zip");
        fs::write(&exe, b"not an executable")?;
        assert!(pack(&exe, &zip_path).is_err());
        let mut pe = [0u8; 128];
        pe[..2].copy_from_slice(b"MZ");
        pe[60] = 64;
        pe[64..70].copy_from_slice(b"PE\0\0\x64\x86");
        pe[86] = 2;
        pe[88..90].copy_from_slice(b"\x0b\x02");
        fs::write(&exe, pe)?;
        pack(&exe, &zip_path)?;
        assert!(pack(&exe, &zip_path).is_err());
        let mut zip = zip::ZipArchive::new(fs::File::open(zip_path)?)?;
        zip.extract(temp.path())?;
        let path = temp.path().join("edition.json");
        verify(&path, Some(&exe))?;
        let cmd = fs::read_to_string(temp.path().join("MCP.cmd"))?;
        assert!(!cmd.contains("pause"));
        fs::write(temp.path().join("Launch.cmd"), b"modified")?;
        assert!(verify(&path, None).is_err());
        Ok(())
    }
}
