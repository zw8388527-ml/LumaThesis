use super::{hash_file, pretty, write};
use anyhow::{Context, Result, ensure};
use chrono::{SecondsFormat, Utc};
use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    path::{Component, Path, PathBuf},
};
use walkdir::WalkDir;

const CONTRACT: &str = "lumathesis.execution-receipt";
const SCHEMA: &str = "1.0";

#[derive(clap::Args)]
pub struct Receipt {
    #[arg(value_parser=["record","check"])]
    action: String,
    #[arg(long)]
    receipt: PathBuf,
    #[arg(long)]
    operation: String,
    #[arg(long)]
    tool: String,
    #[arg(long, required = true)]
    input: Vec<PathBuf>,
    #[arg(long, required = true)]
    output: Vec<PathBuf>,
    #[arg(long)]
    json: bool,
}

// Alphabetical field order is part of the upstream compact JSON digest.
#[derive(Serialize)]
struct Member {
    path: String,
    sha256: String,
    size_bytes: u64,
}

fn relative(path: &Path, root: &Path) -> Result<String> {
    Ok(path
        .strip_prefix(root)?
        .to_str()
        .context("non-UTF-8 file name")?
        .replace(std::path::MAIN_SEPARATOR, "/"))
}

fn snapshots(paths: &[PathBuf]) -> Result<Vec<Value>> {
    let mut seen = HashSet::new();
    let mut snapshots = vec![];
    for path in paths {
        ensure!(
            !path.is_symlink(),
            "links are not valid receipt inputs or outputs: {}",
            path.display()
        );
        let path = path
            .canonicalize()
            .with_context(|| format!("reading {}", path.display()))?;
        ensure!(
            seen.insert(path.to_str().context("non-UTF-8 file name")?.to_lowercase()),
            "duplicate paths are not allowed"
        );
        if path.is_file() {
            snapshots.push(json!({"path":path,"kind":"file","size_bytes":path.metadata()?.len(),"sha256":hash_file(&path)?}));
            continue;
        }
        ensure!(path.is_dir(), "invalid receipt path: {}", path.display());
        let mut members = vec![];
        for member in WalkDir::new(&path) {
            let m = member?;
            ensure!(
                !m.path_is_symlink(),
                "links are not valid receipt members: {}",
                m.path().display()
            );
            if m.file_type().is_file() {
                members.push(Member {
                    path: relative(m.path(), &path)?,
                    sha256: hash_file(m.path())?,
                    size_bytes: m.metadata()?.len(),
                });
            }
        }
        members.sort_by(|a, b| a.path.cmp(&b.path));
        let digest = format!("{:x}", Sha256::digest(serde_json::to_vec(&members)?));
        snapshots.push(json!({"path":path,"kind":"directory","file_count":members.len(),"sha256":digest,"members":members}));
    }
    Ok(snapshots)
}

impl Receipt {
    fn record(&self) -> Result<Value> {
        ensure!(
            !self.operation.trim().is_empty() && !self.tool.trim().is_empty(),
            "operation and tool identity must be non-empty"
        );
        ensure!(!self.receipt.is_symlink(), "receipt must not be a symlink");
        let inputs = snapshots(&self.input)?;
        let outputs = snapshots(&self.output)?;
        let absolute = std::path::absolute(&self.receipt)?;
        let parent = absolute
            .parent()
            .context("missing receipt parent directory")?;
        fs::create_dir_all(parent)?;
        let dest = parent
            .canonicalize()?
            .join(absolute.file_name().context("missing receipt name")?);
        for snapshot in inputs.iter().chain(&outputs) {
            let root = Path::new(snapshot["path"].as_str().context("invalid snapshot path")?);
            ensure!(
                !dest.starts_with(root),
                "receipt must be outside the input and output snapshots"
            );
        }
        let receipt = json!({
            "contract":CONTRACT,"schema_version":SCHEMA,"operation":self.operation.trim(),
            "tool_identity":self.tool.trim(),"created_at":Utc::now().to_rfc3339_opts(SecondsFormat::Micros,true),
            "inputs":inputs,"outputs":outputs,"scientific_readiness_inferred":false,"visual_readiness_inferred":false,
        });
        write(&dest, pretty(&receipt)?)?;
        Ok(json!({"status":"RECORDED","reusable":true,"receipt":dest}))
    }

    fn check(&self) -> Vec<String> {
        let source = match fs::read_to_string(&self.receipt) {
            Ok(source) => source,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return vec!["receipt does not exist".into()];
            }
            Err(e) => return vec![format!("receipt is unreadable: {e}")],
        };
        let receipt = match serde_json::from_str::<Value>(source.trim_start_matches('\u{feff}')) {
            Ok(v) if v.is_object() => v,
            Ok(_) => return vec!["receipt must be a JSON object".into()],
            Err(e) => return vec![format!("receipt is unreadable: {e}")],
        };
        let mut findings = vec![];
        if !crate::compat::marker(&receipt["contract"], CONTRACT)
            || receipt["schema_version"] != SCHEMA
        {
            findings.push("receipt contract or schema version differs".into())
        }
        if receipt["operation"] != self.operation.trim() {
            findings.push("operation differs".into())
        }
        if receipt["tool_identity"] != self.tool.trim() {
            findings.push("tool identity differs".into())
        }
        for (key, paths, label) in [
            ("inputs", &self.input, "input"),
            ("outputs", &self.output, "output"),
        ] {
            match snapshots(paths) {
                Err(e) => findings.push(format!("current snapshot is incomplete: {e:#}")),
                Ok(s) => {
                    if receipt[key] != Value::Array(s) {
                        findings.push(format!("{label} snapshot differs"))
                    }
                }
            }
        }
        findings
    }

    pub fn run(self) -> Result<bool> {
        let result = if self.action == "record" {
            match self.record() {
                Ok(v) => v,
                Err(e) => {
                    if self.json {
                        print!(
                            "{}",
                            pretty(
                                &json!({"status":"ERROR","reusable":false,"error":format!("{e:#}")})
                            )?
                        )
                    }
                    return Err(e);
                }
            }
        } else {
            let findings = self.check();
            let ok = findings.is_empty();
            let path = self
                .receipt
                .canonicalize()
                .or_else(|_| std::path::absolute(&self.receipt))?;
            json!({"status":if ok{"REUSABLE"}else{"MISS"},"reusable":ok,"receipt":path,"findings":findings})
        };
        if self.json {
            print!("{}", pretty(&result)?)
        } else {
            println!("{}", result["status"].as_str().unwrap_or_default());
            if let Some(findings) = result["findings"].as_array() {
                for finding in findings {
                    println!("- {}", finding.as_str().unwrap_or_default())
                }
            }
        }
        Ok(result["reusable"] == true)
    }
}

#[derive(clap::Args)]
pub struct Preserve {
    #[arg(long)]
    paper_root: PathBuf,
    #[arg(long)]
    revision: String,
    /// Repeat for each source, data or figure file.
    #[arg(long, required = true)]
    file: Vec<PathBuf>,
}

impl Preserve {
    pub fn run(self) -> Result<bool> {
        let root = self.paper_root.canonicalize()?;
        ensure!(
            root.is_dir()
                && Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,79}$")?.is_match(&self.revision),
            "Use an existing paper directory and a simple revision name"
        );
        let archive = root.join("figure-versions");
        ensure!(
            !archive.is_symlink(),
            "The revision directory must stay inside this paper"
        );
        let dest = archive.join(&self.revision);
        ensure!(
            !dest.try_exists()? && !dest.is_symlink(),
            "Preserved revision already exists: {}",
            dest.display()
        );
        let mut inputs = vec![];
        let mut seen = HashSet::new();
        for name in self.file {
            let rel: PathBuf = name
                .components()
                .filter(|c| *c != Component::CurDir)
                .collect();
            ensure!(
                rel.components().all(|c| matches!(c, Component::Normal(_)))
                    && !rel.as_os_str().is_empty(),
                "Use a paper-relative file: {}",
                name.display()
            );
            ensure!(
                !rel.to_string_lossy()
                    .eq_ignore_ascii_case("revision-manifest.json"),
                "revision-manifest.json is reserved for archive metadata"
            );
            if !seen.insert(rel.clone()) {
                continue;
            }
            let source = root.join(&rel).canonicalize()?;
            ensure!(
                source.is_file() && source.starts_with(&root) && !source.starts_with(&archive),
                "File is outside active paper work: {}",
                name.display()
            );
            inputs.push((source, rel));
        }
        fs::create_dir_all(&archive)?;
        let staging = tempfile::Builder::new()
            .prefix(".preserving-")
            .tempdir_in(&archive)?;
        let mut records = vec![];
        for (source, rel) in &inputs {
            let copy = staging.path().join(rel);
            fs::create_dir_all(copy.parent().context("missing archive parent")?)?;
            let mut dest = fs::File::create_new(&copy)?;
            let bytes = std::io::copy(&mut fs::File::open(source)?, &mut dest)?;
            let digest = hash_file(&copy)?;
            ensure!(
                hash_file(source)? == digest,
                "Source changed during preservation: {}",
                rel.display()
            );
            records.push(json!({"file":relative(&copy,staging.path())?,"source_file":relative(source,&root)?,"bytes":bytes,"sha256":digest}));
        }
        for ((source, rel), record) in inputs.iter().zip(&records) {
            ensure!(
                record["sha256"] == hash_file(source)?,
                "Input set changed during preservation: {}",
                rel.display()
            );
        }
        let mut manifest = json!({"revision":self.revision,"files":records});
        write(
            &staging.path().join("revision-manifest.json"),
            pretty(&manifest)?,
        )?;
        ensure!(
            !dest.try_exists()? && !dest.is_symlink(),
            "Preserved revision already exists: {}",
            dest.display()
        );
        fs::rename(staging.path(), &dest)?;
        manifest["revision_directory"] = json!(dest);
        print!("{}", pretty(&manifest)?);
        Ok(true)
    }
}
