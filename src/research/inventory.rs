use super::{OUTPUT, md, pretty, write};
use anyhow::{Result, ensure};
use chrono::{DateTime, SecondsFormat, Utc};
use serde::Serialize;
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};
use walkdir::WalkDir;

#[derive(clap::Args)]
pub struct Materials {
    materials_dir: PathBuf,
    #[arg(long, default_value = OUTPUT)]
    output_dir: PathBuf,
    #[arg(long)]
    markdown: bool,
    #[arg(long)]
    json: bool,
}

#[derive(clap::Args)]
pub struct References {
    #[arg(default_value = ".")]
    paths: Vec<PathBuf>,
    #[arg(long, default_value = OUTPUT)]
    output_dir: PathBuf,
    /// Only local files are indexed. Web mode identifies them as research seeds.
    #[arg(long, default_value="local_first", value_parser=["local_first","specified_paths","web"])]
    mode: String,
    #[arg(long, default_value_t = 200)]
    max_files: usize,
    #[arg(long)]
    json: bool,
}

#[derive(Serialize)]
struct Item {
    path: String,
    extension: String,
    file_type: &'static str,
    role_hint: &'static str,
    size_bytes: u64,
    mtime_ns: i64,
    mtime_utc: String,
}

fn file_type(ext: &str) -> &'static str {
    match ext {
        "png" | "jpg" | "jpeg" | "svg" | "webp" | "tif" | "tiff" => "image",
        "pdf" => "pdf",
        "docx" | "doc" | "txt" | "md" | "rtf" => "word_text",
        "tex" | "bib" | "bst" | "cls" | "sty" => "latex",
        "csv" | "tsv" | "xlsx" | "xls" | "json" | "yaml" | "yml" => "data",
        "py" | "r" | "m" | "ipynb" | "sh" | "ps1" | "rs" => "code",
        _ => "other",
    }
}

fn reference_type(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "pdf" => "paper_pdf",
        "caj" => "paper_caj",
        "kdh" => "paper_kdh",
        "nh" => "paper_nh",
        "bib" | "ris" | "enw" => "bibliography",
        "txt" | "md" => "note",
        "doc" | "docx" => "document",
        "tex" | "cls" | "bst" => "template_or_latex",
        "png" | "jpg" | "jpeg" | "webp" => "image",
        _ => return None,
    })
}

fn role(name: &str) -> &'static str {
    let name = name.to_lowercase();
    let options: &[(&str, &[&str])] = &[
        ("draft", &["draft", "manuscript", "paper", "initial"]),
        (
            "result",
            &["result", "figure", "table", "experiment", "metric", "plot"],
        ),
        (
            "research",
            &["survey", "literature", "reference", "review", "background"],
        ),
        (
            "method",
            &[
                "method", "protocol", "setting", "setup", "pipeline", "workflow",
            ],
        ),
        (
            "requirement",
            &["rubric", "guideline", "requirement", "rules", "template"],
        ),
    ];
    options
        .iter()
        .find(|(_, tokens)| tokens.iter().any(|t| name.contains(t)))
        .map_or("material", |&(r, _)| r)
}

fn extension(p: &Path) -> String {
    p.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
}

impl Materials {
    pub fn run(self) -> Result<bool> {
        let root = &self.materials_dir;
        ensure!(
            root.is_dir(),
            "Materials directory not found: {}",
            root.display()
        );
        let excluded = self
            .output_dir
            .canonicalize()
            .ok()
            .filter(|p| root.canonicalize().is_ok_and(|r| p != &r));
        let mut items = vec![];
        for entry in WalkDir::new(root)
            .follow_root_links(true)
            .into_iter()
            .filter_entry(|e| {
                !e.file_type().is_dir()
                    || excluded
                        .as_ref()
                        .is_none_or(|p| e.path().canonicalize().as_ref().ok() != Some(p))
            })
        {
            let e = entry?;
            if !e.file_type().is_file() {
                continue;
            }
            let p = e.path();
            let name = p
                .strip_prefix(root)?
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/");
            let meta = e.metadata()?;
            let dt: DateTime<Utc> = meta.modified()?.into();
            let ext = extension(p);
            items.push(Item {
                path: name,
                extension: if ext.is_empty() {
                    String::new()
                } else {
                    format!(".{ext}")
                },
                file_type: file_type(&ext),
                role_hint: role(&e.file_name().to_string_lossy()),
                size_bytes: meta.len(),
                mtime_ns: dt
                    .timestamp_nanos_opt()
                    .ok_or_else(|| anyhow::anyhow!("mtime out of range for {}", p.display()))?,
                mtime_utc: dt.to_rfc3339_opts(SecondsFormat::Micros, true),
            });
        }
        items.sort_by(|a, b| a.path.cmp(&b.path));
        let mut table = format!(
            "# Source Inventory\n\n- Materials directory: {}\n- Files found: {}\n\n| Path | Type | Role Hint | Size Bytes | Modified UTC | mtime ns |\n|---|---|---|---:|---|---:|\n",
            root.display(),
            items.len()
        );
        for i in &items {
            table.push_str(&format!(
                "| {} | {} | {} | {} | {} | {} |\n",
                md(&i.path),
                i.file_type,
                i.role_hint,
                i.size_bytes,
                i.mtime_utc,
                i.mtime_ns
            ));
        }
        let json = pretty(&items)?;
        write(&self.output_dir.join("source_inventory.json"), &json)?;
        write(&self.output_dir.join("source_inventory.md"), &table)?;
        if self.json {
            print!("{json}")
        }
        if self.markdown || !self.json {
            print!("{table}")
        }
        Ok(true)
    }
}

#[derive(Serialize)]
struct Reference {
    source_id: String,
    kind: &'static str,
    title: String,
    origin: String,
    why_included: &'static str,
    local_file: String,
    used_for: &'static str,
}

impl References {
    pub fn run(self) -> Result<bool> {
        let mut seen = HashSet::new();
        let mut items = vec![];
        let dest = self.output_dir.join("reference_materials/source_index.md");
        let index = dest.canonicalize().ok();
        let why = match self.mode.as_str() {
            "web" => "User-provided local seed for web-supported reference research.",
            "specified_paths" => "User-specified local reference material.",
            _ => "Local/current-folder reference material collected before web supplementation.",
        };
        'roots: for root in self.paths {
            if !root.try_exists()? {
                continue;
            }
            for entry in WalkDir::new(root)
                .sort_by_file_name()
                .into_iter()
                .filter_entry(|e| {
                    !e.path()
                        .components()
                        .any(|p| p.as_os_str() == ".git" || p.as_os_str() == OUTPUT)
                })
            {
                if items.len() >= self.max_files {
                    break 'roots;
                }
                let e = entry?;
                if !e.file_type().is_file() {
                    continue;
                }
                let p = e.path();
                let Some(kind) = reference_type(&extension(p)) else {
                    continue;
                };
                let resolved = fs::canonicalize(p)?;
                if index.as_ref() == Some(&resolved) || !seen.insert(resolved) {
                    continue;
                }
                let origin = p.to_string_lossy().into_owned();
                items.push(Reference {
                    source_id:format!("REF{:03}",items.len()+1),
                    kind, title:p.file_stem().unwrap_or_default().to_string_lossy().replace(['_','-']," "),
                    local_file:origin.clone(),origin, why_included:why,
                    used_for:"reference reading, source indexing, citation support, or target-scene learning",
                });
            }
        }
        let mut table = format!(
            "# Source Index\n\n- Reference mode: {}\n- Indexed items: {}\n\n| Source ID | Type | Title/Name | Origin/URL/Path | Why Included | Local File/Note | Used For |\n|---|---|---|---|---|---|---|\n",
            self.mode,
            items.len()
        );
        for i in &items {
            table.push_str(&format!(
                "| {} | {} | {} | {} | {} | {} | {} |\n",
                i.source_id,
                i.kind,
                md(&i.title),
                md(&i.origin),
                i.why_included,
                md(&i.local_file),
                i.used_for
            ));
        }
        write(&dest, table)?;
        if self.json {
            print!("{}", pretty(&items)?)
        } else {
            println!(
                "Wrote {} with {} indexed reference items.",
                dest.display(),
                items.len()
            )
        }
        Ok(true)
    }
}
