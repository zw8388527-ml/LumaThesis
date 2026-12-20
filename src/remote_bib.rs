//! Import explicitly approved online BibTeX sources as pinned local files.
//! Normal manuscript status, edits, restores and builds never call a downloader.
mod records;
mod refresh;
mod transport;
pub use refresh::Refresh;

use crate::{service::files, tex_syntax};
use anyhow::{Context, Result, ensure};
use regex::Regex;
use serde::de::{self, Deserializer, Visitor};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Write},
    path::{Path, PathBuf},
};

const LIMIT: usize = 4 << 20;
const TEX_LIMIT: usize = 8 << 20;
const IMPORT: &str = "lumathesis.biber-import/1";

fn prior_import() -> String {
    format!("{}.biber-import/1", crate::compat::V11)
}

type Pins = BTreeMap<String, String>;

#[derive(clap::Args)]
pub struct Import {
    /// TeX file with literal \addbibresource declarations.
    input: PathBuf,
    /// New sibling .tex file. Existing files are never replaced.
    #[arg(long)]
    output: PathBuf,
    /// JSON object mapping each approved HTTPS URL to its SHA-256.
    #[arg(long)]
    pins: PathBuf,
    /// Permit HTTPS for missing snapshots. Default is strictly offline.
    #[arg(long)]
    allow_network: bool,
    /// Trust an operator-managed Fake-IP network (198.18.0.0/15) only for
    /// pinned .bib URLs on raw.githubusercontent.com with a full commit hash.
    #[arg(long, requires = "allow_network")]
    allow_github_fake_ip: bool,
}

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn is_digest(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

fn filename(hash: &str) -> String {
    format!("qt-bib-{hash}.bib")
}

// Reserve only the hashed filename pattern. Other .bib files stay editable.
pub(crate) fn snapshot(path: &Path, digest: &str) -> Result<bool> {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if let Some(pin) = name
        .strip_prefix("qt-bib-")
        .and_then(|s| s.strip_suffix(".bib"))
        .filter(|s| is_digest(s))
    {
        ensure!(
            pin == digest,
            "remote bibliography snapshot SHA-256 mismatch"
        );
        return Ok(true);
    }
    Ok(false)
}

fn pins(bytes: &[u8]) -> Result<Pins> {
    // A normal JSON object deserializer silently keeps the last duplicate.
    struct Unique;
    impl<'de> Visitor<'de> for Unique {
        type Value = Pins;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a URL to SHA-256 map")
        }

        fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> Result<Pins, A::Error> {
            let mut result = Pins::new();
            while let Some((url, hash)) = map.next_entry::<String, String>()? {
                if !is_digest(&hash) || result.insert(url, hash.to_ascii_lowercase()).is_some() {
                    return Err(de::Error::custom("invalid SHA-256 or duplicate URL"));
                }
            }
            Ok(result)
        }
    }
    let mut de = serde_json::Deserializer::from_slice(
        bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes),
    );
    let result = de.deserialize_map(Unique)?;
    de.end()?;
    ensure!(
        (1..=16).contains(&result.len()),
        "expected 1 to 16 pinned URLs"
    );
    for url in result.keys() {
        transport::host(url)?;
    }
    Ok(result)
}

fn localize(src: &str, pins: &Pins) -> Result<String> {
    let clean = tex_syntax::visible(src)?;
    let token = Regex::new(r"\\(?:[a-zA-Z@]+|.)")?;
    let declaration = Regex::new(r"^\s*(?:\[([^\[\]]*)\]\s*)?\{([^{}]+)\}")?;
    let mut used = BTreeSet::new();
    let mut out = String::new();
    let mut start = 0;
    let mut count = 0;
    for cmd in token
        .find_iter(&clean)
        .filter(|m| m.as_str() == r"\addbibresource")
    {
        count += 1;
        ensure!(count <= 512, "too many bibliography declarations");
        let cap = declaration
            .captures(&clean[cmd.end()..])
            .context("expected a literal bibliography declaration")?;
        let opts = cap.get(1).map_or("", |m| m.as_str());
        let url = cap.get(2).context("bibliography URL")?.as_str().trim();
        if !url.contains(':')
            && !opts
                .split_whitespace()
                .collect::<String>()
                .contains("location=remote")
        {
            continue;
        }
        transport::host(url)?;
        let hash = pins
            .get(url)
            .context("unapproved URL in bibliography declaration")?;
        ensure!(cmd.start() >= start, "nested bibliography declaration");
        let mut kept = Vec::new();
        let mut keys = BTreeSet::new();
        for option in opts.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let (key, value) = option
                .split_once('=')
                .context("unsupported bibliography option")?;
            let (key, value) = (key.trim(), value.trim());
            ensure!(keys.insert(key), "duplicate bibliography option");
            match (key, value) {
                ("location", "remote") => continue,
                ("datatype", "bibtex") | ("glob", "false") => (),
                ("label", label)
                    if !label.is_empty()
                        && label
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) => {}
                _ => anyhow::bail!("unsupported remote bibliography option"),
            }
            kept.push(format!("{key}={value}"));
        }
        out.push_str(&src[start..cmd.end()]);
        if !kept.is_empty() {
            out.push_str(&format!("[{}]", kept.join(",")));
        }
        out.push_str(&format!("{{{}}}", filename(hash)));
        start = cmd.end() + cap[0].len();
        used.insert(url);
    }
    ensure!(
        used.len() == pins.len(),
        "unused bibliography URL in pins file"
    );
    out.push_str(&src[start..]);
    ensure!(out.len() <= TEX_LIMIT, "localized TeX too large");
    Ok(out)
}

fn validate(data: &[u8], pin: &str) -> Result<()> {
    ensure!(
        data.len() <= LIMIT && sha(data) == pin,
        "bibliography too large or SHA-256 mismatch"
    );
    let text = std::str::from_utf8(data)?.trim_start_matches('\u{feff}');
    ensure!(
        !text.contains('\0')
            && !text.contains("^^")
            && !Regex::new(r"(?i)@\s*preamble\b")?.is_match(text)
            && Regex::new(r"(?m)^\s*@[a-zA-Z]+\s*[\{(]\s*[^,\s{}()]+\s*,")?.is_match(text),
        "expected UTF-8 BibTeX records without executable preambles"
    );
    tex_syntax::check_bibliography(text)
}

fn parent(p: &Path) -> Result<PathBuf> {
    Ok(p.parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?)
}

fn name(p: &Path) -> Result<&str> {
    let name = p
        .file_name()
        .and_then(|s| s.to_str())
        .context("expected a UTF-8 filename")?;
    files::relative_path(name)?;
    Ok(name)
}

fn read(p: &Path, limit: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    files::open(&parent(p)?, name(p)?)?
        .take((limit + 1) as u64)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= limit, "oversized input file");
    Ok(bytes)
}

fn create(p: &Path, data: &[u8]) -> Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(parent(p)?)?;
    temp.write_all(data)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(p)?;
    Ok(())
}

impl Import {
    pub fn run(self) -> Result<bool> {
        let dir = parent(&self.input)?;
        let receipt = self.output.with_extension("biber.json");
        ensure!(
            self.input
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("tex"))
                && self
                    .output
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("tex"))
                && dir == parent(&self.output)?,
            "input and output must be sibling TeX files"
        );
        let input = name(&self.input)?;
        let output = name(&self.output)?;
        let tex = read(&self.input, TEX_LIMIT)?;
        let pins = pins(&read(&self.pins, 128 << 10)?)?;
        let local = localize(std::str::from_utf8(&tex)?, &pins)?;
        let mut sources = Vec::new();
        let mut missing = BTreeMap::new();
        let mut seen = BTreeMap::new();
        let mut total = 0;
        for (url, pin) in &pins {
            let file = filename(pin);
            let path = dir.join(&file);
            let size = if let Some(&size) = seen.get(pin) {
                size
            } else {
                let cached = path.try_exists()?;
                let bytes = if cached {
                    read(&path, LIMIT)?
                } else {
                    ensure!(
                        self.allow_network,
                        "missing {file}; pass --allow-network to fetch pinned bibliographies"
                    );
                    transport::fetch(url, self.allow_github_fake_ip)?
                };
                validate(&bytes, pin)?;
                let size = bytes.len();
                total += size;
                ensure!(total <= 16 << 20, "combined bibliography exceeds 16 MiB");
                if !cached {
                    missing.insert(path, bytes);
                }
                seen.insert(pin, size);
                size
            };
            sources.push(json!({"url":url,"sha256":pin,"file":file,"bytes":size}));
        }
        let report = json!({
            "contract":IMPORT,"input":input,"input_sha256":sha(&tex),
            "output":output, "output_sha256":sha(local.as_bytes()), "sources":sources
        });
        let body = serde_json::to_string_pretty(&report)? + "\n";
        let old = self.output.try_exists()?;
        let locked = receipt.try_exists()?;
        ensure!(
            !old || read(&self.output, TEX_LIMIT)? == local.as_bytes(),
            "refusing to overwrite TeX output"
        );
        if locked {
            // Permit exactly the old serialization too. Re-importing must not
            // rewrite the receipt covered by an existing service approval.
            let stored = read(&receipt, 128 << 10)?;
            if stored != body.as_bytes() {
                let mut previous = report;
                previous["contract"] = json!(prior_import());
                ensure!(
                    stored == (serde_json::to_string_pretty(&previous)? + "\n").as_bytes(),
                    "refusing to overwrite the import receipt"
                );
            }
        }
        // Publish the TeX file last, after every snapshot is available.
        for (path, bytes) in &missing {
            create(path, bytes)?;
        }
        if !locked {
            create(&receipt, body.as_bytes())?;
        }
        if !old {
            create(&self.output, local.as_bytes())?;
        }
        println!("{body}");
        Ok(true)
    }
}
