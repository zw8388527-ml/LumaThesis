//! Maintainer-only tool. The installed updater needs only the public key.
#[path = "../src/windows_signature.rs"]
mod windows_signature;
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use clap::{Parser, Subcommand};
use ed25519_dalek::{
    Signer, SigningKey, VerifyingKey,
    pkcs8::{DecodePublicKey, EncodePublicKey, spki::der::pem::LineEnding},
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

#[derive(Parser)]
struct Cli {
    /// Absolute, private directory outside this checkout.
    #[arg(long)]
    key_dir: PathBuf,
    #[arg(long, default_value = "distribution")]
    distribution: PathBuf,
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
    /// Create a fresh Ed25519 seed in a new owner-only directory on Unix.
    Init,
    /// Sign only the checked release for this version with the existing key.
    Sign {
        #[arg(long)]
        sha256: String,
    },
}

const KEY: &str = "lumathesis-release-v1.seed";
fn write_new(path: &Path, bytes: &[u8], private: bool) -> Result<()> {
    let mut options = fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(if private { 0o600 } else { 0o644 });
    }
    #[cfg(not(unix))]
    ensure!(!private, "initialize keys on a Unix signing host");
    let mut f = options.open(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

fn init(dir: &Path, public: &Path) -> Result<VerifyingKey> {
    ensure!(
        cfg!(unix),
        "use a Unix signing host with owner-only permissions"
    );
    ensure!(
        !public.try_exists()? && !public.is_symlink(),
        "public key already exists"
    );
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir).context("use a new private directory")?;
    let mut seed = Zeroizing::new([0u8; 32]);
    getrandom::fill(seed.as_mut()).map_err(|_| anyhow::anyhow!("OS random source unavailable"))?;
    let key = SigningKey::from_bytes(&seed);
    let vk = key.verifying_key();
    let pem = vk.to_public_key_pem(LineEnding::LF)?;
    write_new(&dir.join(KEY), seed.as_ref(), true)?;
    write_new(public, pem.as_bytes(), false)?;
    Ok(vk)
}
fn load_key(dir: &Path) -> Result<SigningKey> {
    let current = dir.join(KEY);
    // Accept an existing release identity in its original private directory.
    // Never replace a new key or follow a dangling link on fallback.
    let path = if current.try_exists()? || current.is_symlink() {
        current
    } else {
        dir.join("quilltrace-release-v1.seed")
    };
    ensure!(
        !dir.is_symlink() && dir.is_dir() && !path.is_symlink() && path.is_file(),
        "invalid private key path"
    );
    let mut f = fs::File::open(path)?;
    let md = f.metadata()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            dir.metadata()?.mode() & 0o077 == 0 && md.mode() & 0o077 == 0 && md.nlink() == 1,
            "private directory or key permissions too broad"
        );
    }
    ensure!(md.len() == 32, "wrong seed length");
    let mut seed = Zeroizing::new([0u8; 32]);
    f.read_exact(seed.as_mut())?;
    Ok(SigningKey::from_bytes(&seed))
}

fn sign(root: &Path, key: &SigningKey, vk: &VerifyingKey, expected: &str) -> Result<()> {
    ensure!(&key.verifying_key() == vk, "publisher key mismatch");
    let path = root.join("channel.json");
    ensure!(
        path.is_file() && !path.is_symlink() && path.metadata()?.len() < 65536,
        "invalid channel"
    );
    let bytes = fs::read(&path)?;
    ensure!(
        !bytes.contains(&b'\r'),
        "use LF line endings for the release channel"
    );
    let channel: serde_json::Value = serde_json::from_slice(&bytes)?;
    let e = &channel["editions"]["web-plugin"];
    let version = env!("CARGO_PKG_VERSION");
    let name = format!("LumaThesis-{version}-windows-x64.zip");
    let sequence = version.split('.').try_fold(0u64, |n, s| {
        Ok::<_, anyhow::Error>(1000 * n + s.parse::<u64>()?)
    })?;
    ensure!(
        channel["format"] == "lumathesis-editions/1"
            && e["edition"] == "web-plugin"
            && e["platform"] == "windows-x64"
            && e["version"] == version
            && e["sequence"] == sequence
            && e["file"]
                == format!(
                    "https://raw.githubusercontent.com/zw8388527-ml/LumaThesis/main/distribution/{name}"
                ),
        "unexpected release metadata"
    );
    let archive = root.join(name);
    ensure!(
        !archive.is_symlink() && archive.is_file() && archive.metadata()?.len() <= 128 << 20,
        "invalid release archive"
    );
    let mut file = fs::File::open(archive)?;
    let mut hash = Sha256::new();
    let size = std::io::copy(&mut file, &mut hash)?;
    ensure!(
        size == e["bytes"]
            && e["sha256"] == expected
            && format!("{:x}", hash.finalize()) == expected,
        "release digest mismatch"
    );
    let mut zip = zip::ZipArchive::new(file)?;
    let mut exe = zip.by_name("lumathesis.exe")?;
    ensure!(exe.size() <= 192 << 20, "invalid executable size");
    let mut buf = Vec::new();
    let size = exe.size();
    exe.by_ref().take(size + 1).read_to_end(&mut buf)?;
    ensure!(
        buf.len() as u64 == size && e["executable_sha256"] == format!("{:x}", Sha256::digest(&buf)),
        "executable mismatch"
    );
    windows_signature::verify(&buf).context("untrusted Windows code signature")?;
    let signature = key.sign(&bytes);
    vk.verify_strict(&bytes, &signature)?;
    let mut tmp = tempfile::NamedTempFile::new_in(root)?;
    writeln!(tmp, "{}", STANDARD.encode(signature.to_bytes()))?;
    tmp.as_file().sync_all()?;
    tmp.persist(root.join("channel.json.sig"))?;
    Ok(())
}
fn main() -> Result<()> {
    let opt = Cli::parse();
    let root = opt.distribution.canonicalize()?;
    let public = root.join("release-ed25519.pem");
    let dir = &opt.key_dir;
    ensure!(
        dir.is_absolute() && dir.file_name().is_some(),
        "absolute key directory required"
    );
    let parent = dir.parent().context("parent")?.canonicalize()?;
    ensure!(
        !parent.starts_with(Path::new(env!("CARGO_MANIFEST_DIR")).canonicalize()?)
            && !parent.starts_with(&root),
        "keep the private key outside the project and distribution"
    );
    let vk = match opt.command {
        Action::Init => init(dir, &public)?,
        Action::Sign { sha256 } => {
            let vk = VerifyingKey::from_public_key_pem(&fs::read_to_string(&public)?)?;
            sign(&root, &load_key(dir)?, &vk, &sha256)?;
            vk
        }
    };
    println!(
        "Ed25519 public key SHA-256 (raw key): {:x}",
        Sha256::digest(vk.as_bytes())
    );
    Ok(())
}
