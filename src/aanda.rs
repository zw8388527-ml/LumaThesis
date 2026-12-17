//! The A&A class and line numbering package live only in private engine jobs.
//! The frozen project can be shared without republishing either package.
use crate::{
    journal::tex_log,
    service::{self, files},
    tex_runtime::Resolve,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
};

// Two byte-identical copies were checked. See AANDA.md for provenance.
// Never insert class or package bytes on the strength of a version string.
pub(crate) const FILES: [(&str, &str); 2] = [
    (
        "aa.cls",
        "79bc49e070cdb44a246c4536490dff7f4d5c447fa5ee752d6afb4fba4f03587b",
    ),
    (
        "linenoaa.sty",
        "d674156fb82b8a880129201249ebc9b49d316c1b6a8a6e88ac16cbc93827b2e0",
    ),
];

#[derive(clap::Args)]
pub struct Build {
    /// Trusted A&A manuscript, with a literal aa document class.
    main: PathBuf,
    /// Directory containing the reviewed aa.cls and linenoaa.sty.
    #[arg(long)]
    template_dir: PathBuf,
    /// New directory for the frozen project, PDF and runtime.json.
    #[arg(long)]
    output: PathBuf,
    /// Explicit dependency relative to the main manuscript. Repeat as needed.
    #[arg(long)]
    include: Vec<String>,
    /// Allow four isolated, offline Tectonic runs followed by PDF text checks.
    #[arg(long)]
    allow_engine: bool,
}

impl Build {
    pub fn run(self) -> Result<bool> {
        ensure!(
            self.allow_engine,
            "--allow-engine is required for a trusted A&A project"
        );
        for name in &self.include {
            ensure!(
                !FILES.iter().any(|(p, _)| name.eq_ignore_ascii_case(p)),
                "use --template-dir instead of --include for {name}"
            );
        }
        let template = Template::read(&self.template_dir)?;
        let run = Resolve {
            main: self.main,
            output: self.output,
            include: self.include,
            allow_engine: self.allow_engine,
            allow_static: true,
            word: false,
        };
        let report = run.resolve_with_template(Some(template))?;
        println!("{}", serde_json::to_string_pretty(&report)?);
        Ok(true)
    }
}

pub(crate) struct Template {
    files: Vec<Vec<u8>>,
}

impl Template {
    fn read(dir: &Path) -> Result<Self> {
        let mut files = Vec::new();
        for (name, digest) in FILES {
            let mut data = String::new();
            files::open(dir, name)
                .with_context(|| format!("missing A&A v9.4 companion {name}"))?
                .take(1 << 20)
                .read_to_string(&mut data)?;
            // Allow Windows text checkouts, then stage exactly the verified bytes.
            let bytes = data.replace("\r\n", "\n").into_bytes();
            ensure!(
                format!("{:x}", Sha256::digest(&bytes)) == digest,
                "expected the reviewed A&A v9.4 bytes for {name} (SHA-256 {digest})"
            );
            files.push(bytes);
        }
        Ok(Self { files })
    }

    pub(crate) fn stage(&self, dir: &Path) -> Result<()> {
        for ((name, _), data) in FILES.iter().zip(&self.files) {
            File::create_new(dir.join(name))?.write_all(data)?;
        }
        Ok(())
    }

    pub(crate) fn verify(&self, dir: &Path, main: &str, log: &str) -> Result<Value> {
        let class = log
            .lines()
            .find(|line| line.starts_with("Document Class: "));
        ensure!(
            class.is_some_and(
                |line| line.starts_with("Document Class: aa ") && line.contains(" v9.4{}")
            ) && log.contains("Package: linenoaa 2023/03/12 v0.02"),
            "expected the A&A v9.4 class and linenoaa v0.02 in the final TeX log"
        );
        let mut warnings = Vec::new();
        let mut aliases = std::collections::BTreeMap::<String, usize>::new();
        let mut previous = "";
        let mut underfull = 0;
        for (i, line) in log.lines().map(str::trim_start).enumerate() {
            if let Some((requested, used)) = txfonts_alias(previous, line) {
                *aliases.entry(format!("{requested} -> {used}")).or_default() += 1;
            } else if let Some(issue) = tex_log::blocking_issue(line) {
                anyhow::bail!("A&A final TeX log line {} ({issue}): {line}", i + 1);
            }
            previous = line;
            if line.starts_with("Underfull \\") {
                underfull += 1;
            } else if line.contains("Warning:") && warnings.len() < 40 {
                warnings.push(line);
            }
        }
        let pdf = service::read_runtime_pdf(dir, main)?;
        let sha256 = FILES
            .into_iter()
            .collect::<std::collections::BTreeMap<_, _>>();
        Ok(json!({
            "id":"aanda", "class":"aa", "version":"9.4",
            "sha256":sha256, "log_sha256":format!("{:x}", Sha256::digest(log)),
            "txfonts_aliases":aliases, "log_warnings": warnings, "underfull_boxes":underfull, "pdf":inspect(&pdf)?,
        }))
    }
}

// These are explicit ssub entries in the txfonts .fd files. Only an
// informational pair inside the same family qualifies. Warnings and all
// other substitutions remain blocking in the shared TeX log inspector.
fn txfonts_alias<'a>(previous: &'a str, line: &'a str) -> Option<(&'a str, &'a str)> {
    let (requested, detail) = previous
        .strip_prefix("LaTeX Font Info:")?
        .trim_start()
        .strip_prefix("Font shape `")?
        .split_once("' in size ")?;
    let (used, _) = line
        .strip_prefix("(Font)")?
        .trim_start()
        .strip_prefix("Font shape `")?
        .split_once("' tried instead")?;
    (detail.ends_with("not available")
        && matches!(
            (requested, used),
            ("T1/txss/b/n", "T1/txss/bx/n")
                | ("T1/txss/m/it", "T1/txss/m/sl")
                | ("T1/txr/b/n", "T1/txr/bx/n")
        ))
    .then_some((requested, used))
}

// In v9.4 a long list is printed when the appendix starts. A successful TeX
// run can still silently omit the list if the paper lacks the closing section.
fn inspect(text: &str) -> Result<Value> {
    let text = text
        .replace('ﬃ', "ffi")
        .replace('ﬁ', "fi")
        .replace('ﬀ', "ff");
    let pages: Vec<_> = text.trim_end_matches('\u{c}').split('\u{c}').collect();
    let first = pages[0].split_whitespace().collect::<Vec<_>>().join(" ");
    ensure!(!first.is_empty(), "missing text on the A&A title page");
    let heading = |needle: &str| {
        pages
            .iter()
            .position(|p| p.lines().any(|line| line.trim() == needle))
            .map(|n| n + 1)
    };
    let references = heading("References");
    let authors = heading("Authors and affiliations");
    let layout = if first.contains("Full author list and affiliations") {
        ensure!(
            references.zip(authors).is_some_and(|(r, a)| a > r),
            "A&A longauth omitted or misplaced the full author list after References. Check the bibliography and appendix in the v9.4 template"
        );
        "full_list_after_references"
    } else if first.contains("Affiliations can be found after the references") {
        ensure!(
            references.is_some(),
            "A&A longauth should print affiliations after References"
        );
        "affiliations_after_references"
    } else {
        "standard"
    };
    Ok(json!({
        "pages":pages.len(), "author_layout":layout,
        "references_page": references, "full_author_list_page":authors,
        "abstract_on_title_page":first.contains("ABSTRACT"),
        "keywords_on_title_page":first.contains("Key words."),
        "correspondence_page":pages.iter().position(|p|p.contains("Corresponding author:")).map(|n|n+1),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_font_replacements_still_block_publication() {
        let info = "LaTeX Font Info:    Font shape `T1/txss/b/n' in size <9> not available";
        let mapped = "(Font)  Font shape `T1/txss/bx/n' tried instead on input line 22.";
        assert!(txfonts_alias(info, mapped).is_some());
        assert!(txfonts_alias(&info.replace("Info", "Warning"), mapped).is_none());
        let replaced = mapped.replace("txss", "cmr");
        assert!(txfonts_alias(info, &replaced).is_none());
        assert_eq!(tex_log::blocking_issue(&replaced), Some("font_warning"));
    }

    #[test]
    fn long_author_heading_must_follow_references_in_rendered_text() {
        let note = "A. Alder et al.\n(Full author list and aﬃliations details can be found after the references)\n";
        let title = format!("{note}References\n");
        assert!(inspect(&title).is_err());
        assert!(
            inspect(&format!(
                "{note}\u{c}Authors and affiliations\u{c}References"
            ))
            .is_err()
        );
        let report = inspect(&format!(
            "{title}\u{c}Authors and afﬁliations\nA. Alder, B. Birch\u{c}"
        ))
        .unwrap();
        assert_eq!(report["full_author_list_page"], 2);
        assert_eq!(report["references_page"], 1);
        assert_eq!(report["pages"], 2);
    }
}
