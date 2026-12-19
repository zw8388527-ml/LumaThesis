use crate::{config, documents, evidence, load, save, save_json, sha, within};
use anyhow::{Context, Result, ensure};
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(clap::Subcommand)]
pub enum Commands {
    /// Audit a manuscript folder and its required evidence, exports and translations.
    #[command(alias = "artifact_check")]
    ArtifactCheck(Artifact),
    /// Check a revision against original text and exact exemplar and evidence passages.
    Followwriting {
        original: PathBuf,
        revised: PathBuf,
        /// JSON array with original, revised, exemplar, reference, evidence, and source fields.
        #[arg(long)]
        anchors: PathBuf,
        #[arg(long)]
        output: Option<PathBuf>,
    },
}
#[derive(clap::Args)]
pub struct Artifact {
    #[arg(default_value = "paper_rewriting_output")]
    output_dir: PathBuf,
    #[arg(long,value_parser=["rewrite_existing","build_from_materials"])]
    workflow: Option<String>,
    #[arg(long,value_parser=["flash","pro"])]
    tier: Option<String>,
    #[arg(long,default_value="auto",value_parser=["always","auto","never"])]
    pdf_policy: String,
    #[arg(long,default_value="auto",value_parser=["always","auto","never"])]
    word_policy: String,
    #[arg(long)]
    write: bool,
    #[arg(long)]
    markdown: bool,
    #[arg(long)]
    json: bool,
}
fn string(v: &Value) -> &str {
    v.as_str().unwrap_or("").trim()
}
impl Artifact {
    fn run(self) -> Result<bool> {
        let root = &self.output_dir;
        let cfg = config(root)?;
        let rules = crate::legacy::artifacts();
        let tier = self
            .tier
            .as_deref()
            .or(cfg["tier"].as_str())
            .unwrap_or("flash");
        let workflow = self
            .workflow
            .as_deref()
            .or(cfg["workflow"].as_str())
            .unwrap_or("rewrite_existing");
        ensure!(
            matches!(workflow, "rewrite_existing" | "build_from_materials")
                && matches!(tier, "flash" | "pro"),
            "invalid workflow or tier"
        );
        let build = workflow == "build_from_materials";
        let strict = cfg["review_policy"] == "strict";
        let zh = cfg["output_language"] == "zh";
        let translate = cfg["output_language"] == "en" && cfg["translation_package"] == "zh";
        let journal = matches!(
            string(&cfg["scene"]),
            "journal" | "competition" | "conference"
        );
        let engine = ["latexmk", "xelatex", "pdflatex"].into_iter().find(|e| {
            std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
                .any(|p| p.join(e).is_file() || p.join(format!("{e}.exe")).is_file())
        });
        let voice = &cfg["author_voice_restoration"];
        let check_voice = if voice.is_null() {
            matches!(string(&cfg["humanize_tier"]), "light" | "medium" | "heavy")
        } else {
            voice != false
                && voice["enabled"] != false
                && !matches!(
                    string(voice),
                    "off" | "none" | "false" | "no" | "0" | "disabled"
                )
        };
        let word = cfg["word_output"] != false
            && !matches!(string(&cfg["word_output"]), "none" | "false" | "no" | "0");
        let mut sets = vec![
            "project",
            "research",
            "decisions",
            "manuscript",
            "tex",
            if build { "new" } else { "revision" },
        ];
        if strict {
            sets.push("strict");
        }
        if journal {
            sets.push("results");
        }
        if check_voice {
            sets.push("voice");
        }
        if self.pdf_policy == "always" || self.pdf_policy == "auto" && engine.is_some() {
            sets.push("pdf");
        }
        if self.word_policy == "always"
            || self.word_policy == "auto" && (word || root.join("final_paper/paper.docx").exists())
        {
            if !zh {
                sets.push("word");
            }
            if zh || translate {
                sets.push("word_zh");
            }
        }
        let mut required: Vec<&str> = sets
            .into_iter()
            .flat_map(|set| &rules.sets[set])
            .map(String::as_str)
            .collect();
        if translate {
            required.extend(rules.translated(build, journal).filter(|file| {
                strict
                    || !file.ends_with("/writing_rationale_matrix.zh.md")
                        && !file.ends_with("/reviewer_audit.zh.md")
            }));
        }
        let (mut missing, mut issues, mut warnings) = (Vec::new(), Vec::new(), Vec::new());
        for &rel in &required {
            let Ok(path) = within(root, &crate::legacy::input_name(root, rel)) else {
                missing.push(rel);
                continue;
            };
            if path.metadata()?.len() == 0 {
                issues.push(format!("{rel} is empty"));
                continue;
            }
            if rel.ends_with(".json") && load(&path).is_err() {
                issues.push(format!("invalid JSON in {rel}"));
            }
            if rel.ends_with(".md") || rel.ends_with(".tex") {
                let text = fs::read_to_string(&path)?;
                if text.contains('�') || text.trim().is_empty() {
                    issues.push(format!("{rel} has damaged or missing text"));
                }
                if tier == "pro"
                    && rules
                        .min_chars
                        .get(rel)
                        .is_some_and(|&n| text.chars().count() < n)
                {
                    warnings.push(format!("check depth of {rel}"));
                }
                if rel == "writing_rationale_matrix.md"
                    && (text.chars().count() < 320
                        || text.lines().filter(|l| l.matches('|').count() >= 3).count() < 10)
                {
                    issues.push("incomplete writing rationale matrix".into());
                }
                if rel == "citation_support_bank.md"
                    && !text.lines().any(|l| l.matches('|').count() >= 3)
                {
                    issues.push("citation support table missing".into());
                }
                if rel == "final_artifact_manifest.md"
                    && text.contains(if build {
                        "rewrite_existing"
                    } else {
                        "build_from_materials"
                    })
                {
                    issues.push("workflow conflict in manifest".into());
                }
            }
        }
        for (output, sources) in rules
            .prerequisites
            .iter()
            .chain(rules.strict_prerequisites.iter().filter(|_| strict))
        {
            if root.join(output).is_file() {
                for source in sources {
                    if !root.join(source).is_file() {
                        issues.push(format!("{output} is missing prerequisite {source}"));
                    }
                }
            }
        }
        for marker in &rules.generator_markers {
            if root.join(marker).exists() {
                warnings.push(format!("check generated artifacts from {marker}"));
            }
        }
        let master = root.join("final_paper/main.pdf");
        let pdf = root.join("final_paper/paper.pdf");
        if master.exists() && pdf.exists() && sha(&master)? != sha(&pdf)? {
            issues.push("stale paper.pdf differs from main.pdf".into());
        }
        for (conflict, paths) in [
            (zh, ["final_paper/paper.docx", "word_report.md"]),
            (
                cfg["output_language"] == "en" && cfg["translation_package"] == "none",
                ["final_paper/paper.zh.docx", "word_report.zh.md"],
            ),
        ] {
            if conflict {
                for file in paths {
                    if root.join(file).exists() {
                        issues.push(format!("{file} conflicts with language policy"));
                    }
                }
            }
        }
        if strict
            && let (Ok(review), Ok(tex)) = (
                within(root, "evidence_review.json"),
                within(root, "final_paper/main.tex"),
            )
            && let Ok(c) = load(&review)
        {
            let v = evidence::validate(&c, Some(&tex))?;
            issues.extend(
                v["errors"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|x| format!("evidence_review.json: {x}")),
            );
            if v["synthesis"] != "PASS" {
                issues.push("unresolved review blockers".into());
            }
        }
        let ok = missing.is_empty() && issues.is_empty();
        let mut md = format!(
            "# Artifact check\n\n{} · {workflow} · {tier}\n",
            if ok { "PASS" } else { "FAIL" }
        );
        for (label, items) in [
            ("Missing", missing.iter().map(|s| s.to_string()).collect()),
            ("Content issues", issues.clone()),
            ("Warnings", warnings.clone()),
        ] {
            md.push_str(&format!("\n## {label}\n"));
            for item in items {
                md.push_str(&format!("\n- {item}\n"));
            }
        }
        if self.write {
            save(&root.join("artifact_check.md"), &md)?;
        }
        if self.json {
            println!(
                "{}",
                serde_json::to_string_pretty(
                    &json!({"ok":ok,"required":required,"missing":missing,"content_issues":issues,"warnings":warnings,"workflow":workflow,"tier":tier,"output_dir":root,"translation_required":translate,"pdf_policy":self.pdf_policy,"word_policy":self.word_policy,"tex_engine":engine.unwrap_or("not found")})
                )?
            );
        }
        if self.markdown || !self.json {
            print!("{md}");
        }
        Ok(ok)
    }
}
fn locate(path: &Path, phrase: &str) -> Result<Value> {
    ensure!(!phrase.trim().is_empty(), "missing passage");
    let text = documents::text(path)?;
    let start = text
        .find(phrase)
        .with_context(|| format!("passage missing in {}", path.display()))?;
    Ok(
        json!({"sha256":sha(path)?,"line":1+text[..start].matches('\n').count(),"matches":text.matches(phrase).count()}),
    )
}
fn numbers(re: &Regex, s: &str) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for m in re.find_iter(s) {
        *counts.entry(m.as_str().to_owned()).or_default() += 1;
    }
    counts
}
impl Commands {
    pub fn run(self) -> Result<bool> {
        match self {
            Self::ArtifactCheck(a) => a.run(),
            Self::Followwriting {
                original,
                revised,
                anchors,
                output,
            } => {
                let records = load(&anchors)?;
                let items = records.as_array().context("anchors must be a JSON array")?;
                ensure!(!items.is_empty(), "empty comparison");
                let root = anchors.canonicalize()?.parent().unwrap().to_owned();
                let mut results = vec![];
                let mut changes = vec![];
                let re = Regex::new(r"[+−-]?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?%?")?;
                for (i, r) in items.iter().enumerate() {
                    let before = string(&r["original"]);
                    let after = string(&r["revised"]);
                    let reference = within(&root, string(&r["reference"]))?;
                    let source = within(&root, string(&r["source"]))?;
                    ensure!(
                        reference != source,
                        "keep the writing exemplar and study evidence separate"
                    );
                    let a = numbers(&re, before);
                    let b = numbers(&re, after);
                    if a != b {
                        changes.push(json!({"row":i+1,"before":a,"after":b}));
                    }
                    results.push(json!({"original":locate(&original,before)?,"revised":locate(&revised,after)?,"exemplar":locate(&reference,string(&r["exemplar"]))?,"evidence":locate(&source,string(&r["evidence"]))?,"passages":r}));
                }
                let report = json!({"anchors":results,"numeric_changes":changes,"ok":changes.is_empty(),"quality_approval":false});
                if let Some(path) = output {
                    ensure!(!path.exists(), "write report to a new file");
                    save_json(&path, &report)?;
                }
                println!("{}", serde_json::to_string_pretty(&report)?);
                Ok(changes.is_empty())
            }
        }
    }
}
