//! Manuscript readers, structural guards, and editable exports.
use anyhow::{Context, Result};
use std::path::Path;

mod export;
mod latex;
mod native;
mod surface;
mod word;
pub(crate) use word::submission_fonts;

#[derive(clap::Subcommand)]
pub enum Commands {
    /// Check TeX structure, citations, labels, and figure paths.
    #[command(alias = "latex_guard")]
    LatexGuard(latex::Args),
    /// Inspect rendered Word text, references, and figure placements.
    #[command(alias = "word_guard")]
    WordGuard(word::Args),
    /// Convert Markdown to editable Word/TeX and optional PDF.
    #[command(alias = "manuscript_export")]
    ManuscriptExport(export::Args),
    /// Locate likely production notes in manuscripts without editing them.
    #[command(alias = "publication_surface_check")]
    PublicationSurfaceCheck(surface::Args),
}

impl Commands {
    pub fn run(self) -> Result<bool> {
        match self {
            Self::LatexGuard(a) => latex::run(a),
            Self::WordGuard(a) => word::run(a),
            Self::ManuscriptExport(a) => export::run(a),
            Self::PublicationSurfaceCheck(a) => surface::run(a),
        }
    }
}

pub fn text(path: &Path) -> Result<String> {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("docx"))
    {
        return word::extract(path).with_context(|| format!("Cannot read {}", path.display()));
    }
    let bytes = std::fs::read(path).with_context(|| format!("Cannot read {}", path.display()))?;
    let bytes = bytes.strip_prefix(&[239, 187, 191]).unwrap_or(&bytes);
    if let Ok(s) = std::str::from_utf8(bytes) {
        return Ok(s.to_owned());
    }
    let (s, _, errors) = encoding_rs::GB18030.decode(bytes);
    Ok(if errors {
        bytes.iter().copied().map(char::from).collect()
    } else {
        s.into_owned()
    })
}

fn re(s: &str) -> regex::Regex {
    regex::Regex::new(s).expect("static pattern")
}
const NUMERIC: &str = r"\[\d+(?:\s*[,–-]\s*\d+)*\]";
