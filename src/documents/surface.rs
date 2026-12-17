use super::{re, text, word};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(clap::Args)]
pub struct Args {
    #[arg(default_value = "paper_rewriting_output")]
    output_dir: PathBuf,
    /// Scan selected files instead of discovering final manuscripts.
    #[arg(long,num_args=1..)]
    source: Vec<PathBuf>,
    #[arg(long)]
    markdown: bool,
    #[arg(long)]
    json: bool,
    #[arg(long)]
    write: bool,
}

#[derive(Default, serde::Serialize)]
pub(super) struct Report {
    files: Vec<PathBuf>,
    pub ok: bool,
    findings: Vec<String>,
    matches: Vec<Value>,
    errors: Vec<String>,
    status: &'static str,
    limitations: Vec<&'static str>,
    extractions: Vec<Value>,
}
impl Report {
    fn markdown(&self) -> String {
        let mut s = format!(
            "# Publication Surface Check\n\n- Status: {} ({})\n- Manuscript source files read: {}\n\n{}\n\n## Sources\n\n",
            if self.ok { "PASS" } else { "FAIL" },
            self.status,
            self.files.len(),
            self.limitations.join("\n\n")
        );
        for f in &self.files {
            s.push_str(&format!("- {}\n", f.display()));
        }
        s.push_str("\n## Findings\n\n");
        if self.findings.is_empty() {
            s.push_str("- No rule matches. Human scientific review remains required.\n");
        }
        for f in &self.findings {
            s.push_str(&format!("- {f}\n"));
        }
        s
    }
    pub fn write(&self, out: &Path, sources: &[PathBuf]) -> Result<PathBuf> {
        fs::create_dir_all(out)?;
        let report = out.join("publication_surface_check.md");
        let resolved = report
            .canonicalize()
            .unwrap_or(out.canonicalize()?.join("publication_surface_check.md"));
        ensure!(
            !sources
                .iter()
                .chain(&self.files)
                .any(|s| s.canonicalize().unwrap_or_else(|_| s.to_owned()) == resolved),
            "Report would overwrite manuscript"
        );
        let mut tmp = tempfile::NamedTempFile::new_in(out)?;
        tmp.write_all(self.markdown().as_bytes())?;
        tmp.persist(&report)?;
        Ok(report)
    }
}
const RULES: &[(&str, &str)] = &[
    (
        "inline audit tag",
        r"\[(?:claim|evidence|source|numeric|method|outcome|result)\s*:\s*[SCNMOR]\d+[^\]]*\]",
    ),
    (
        "workflow artifact name",
        r"\b(?:writing_rationale_matrix|scientific_evidence_ledger|results_validation|reviewer_audit|claim_register)\.(?:md|json)\b",
    ),
    (
        "audit identifier prose",
        r"\b(?:claim|evidence|numeric|method|outcome|result)\s+ID\s*[:=]\s*[SCNMOR]\d+",
    ),
    (
        "internal gate narration",
        r"\b(?:artifact_check|progress_check|citation_bank_check|publication_surface_check)\.py\b",
    ),
    (
        "user selection production narrative",
        r"\b(?:figures?|figs?\.?|captions?|manuscript|draft|figure plan|motivation)\b[^.!?;。！？；\n]{0,160}?(?:(?:reflect|follow|use|incorporate|based on|according to|correspond to) (?:(?:the|on) )*(?:confirmed|saved|user[- ]confirmed|user[- ]saved) (?:user(?:'s)? )?(?:figure )?(?:selections?|choices?)|(?:adopted|approved|confirmed) by (?:the )?user|(?:use|uses|follow) (?:the )?versions? (?:accepted|confirmed|selected|saved) in (?:the )?web workspace)\b",
    ),
    (
        "user selection production narrative (Chinese)",
        r"(?:图(?:件|表|注)?|圖(?:件|表|注)?|正文|稿件|研究动机|研究動機)[^。！？；\n]{0,100}?(?:(?:反映|体现|體現|采用|採用|依据|依據|根据|根據|遵循)(?:了)?(?:用户|用戶)(?:已经|已經|已)?(?:确认|確認|保存)的(?:选择|選擇|选图|選圖)|(?:已经|已經|已)?(?:由|被)?(?:用户|用戶)(?:已经|已經|已)?(?:确认|確認|采用|採用|选定|選定))",
    ),
    (
        "export review production narrative",
        r"\b(?:the )?reviewer has (?:now )?marked (?:the )?current export complete\b",
    ),
    (
        "user selection status",
        r"^(?:confirmed|saved) user (?:figure )?(?:selections?|choices?)\s*(?:[:：.。]|$)",
    ),
    (
        "draft status production block",
        r"^(?:(?:draft|review|delivery|production|manuscript production) status|(?:草稿|制稿|製稿|生产|生產|审阅|審閱|交付)(?:状态|狀態))\s*(?:[:：.。]|$)",
    ),
    (
        "review pending production status",
        r"(?:^|[；;])\s*(?:(?:(?:independent|scientific|manuscript) )?review\s*(?::\s*|is )?pending\b|(?:独立|獨立|科学|科學|稿件)?(?:审阅|審閱|审核|審核)\s*[:：]?\s*(?:待完成|待进行|待進行|待处理|待處理|尚未完成)|待(?:审阅|審閱|审核|審核)(?:[:：。；]|$))",
    ),
    (
        "layout check production narrative",
        r"\b(?:the )?(?:layout|page layout) (?:(?:has been|was|is) )?visually checked\b|(?:版式|排版|布局|佈局)(?:已经|已經|已)?(?:完成)?(?:视觉|視覺|目视|目視)(?:检查|檢查|核查)",
    ),
    (
        "submission disclaimer production narrative",
        r"\bno submission(?: or publication)? (?:is )?implied\b|(?:不代表|不意味着|不意味著|不表示|不暗示)(?:已经|已經|已)?(?:投稿|提交期刊)(?:或发表|或發表)?",
    ),
];
fn extract(path: &Path) -> Result<(&'static str, Vec<String>)> {
    let ext = path
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "md" | "markdown" | "tex" => {
            let mut s = text(path)?;
            if ext != "tex" {
                s = re(r"(?s)<!--.*?-->")
                    .replace_all(&s, |c: &regex::Captures<'_>| {
                        "\n".repeat(c[0].matches('\n').count())
                    })
                    .into_owned();
            } else {
                s = super::latex::strip_comments(&s);
                s = re(r"\\(?:textbf|textit|emph|caption|section|subsection)\*?\{([^{}]*)\}")
                    .replace_all(&s, "$1")
                    .into_owned();
            }
            Ok(("line", s.lines().map(str::to_owned).collect()))
        }
        "docx" => Ok((
            "paragraph",
            word::extract(path)?.lines().map(str::to_owned).collect(),
        )),
        "pdf" => {
            let out = Command::new("pdftotext")
                .args(["-enc", "UTF-8"])
                .arg(path)
                .arg("-")
                .output()
                .context("Install Poppler pdftotext for PDF inspection")?;
            ensure!(
                out.status.success(),
                "pdftotext failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            Ok((
                "page",
                String::from_utf8(out.stdout)?
                    .split('\x0c')
                    .map(str::to_owned)
                    .collect(),
            ))
        }
        _ => bail!("Unsupported manuscript format. Use .tex, .md, .docx or .pdf"),
    }
}
pub(super) fn validate(paths: &[PathBuf]) -> Report {
    let mut r = Report {
        limitations: vec![
            "Heuristics can miss or misclassify notes. Review each match in context.",
            "Only visible DOCX body text and literal TeX text are scanned. Includes, headers, footers and macros require manual inspection. PDF inspection uses Poppler without OCR.",
        ],
        ..Default::default()
    };
    let mut seen = BTreeSet::new();
    if paths.is_empty() {
        r.errors
            .push("No final manuscript source was found. Specify --source.".into());
    }
    let rules = RULES
        .iter()
        .map(|(name, pattern)| (*name, re(&format!("(?im){pattern}"))))
        .collect::<Vec<_>>();
    let context = re(
        r"(?i)\b(?:participants?|respondents?|experimental task|interaction logs?|clickstream|usability study)\b|受试者|受試者|参与者|參與者|交互日志|交互日誌|可用性实验|可用性實驗",
    );
    let heading = re(r"(?m)^[ \t]*(?:#{1,6}|[-+>])\s+");
    let spaces = re(r"[^\S\n]+");
    for source in paths {
        let path = source.canonicalize().unwrap_or_else(|_| source.to_owned());
        if !seen.insert(path.clone()) {
            continue;
        }
        let (kind, units) = match extract(&path) {
            Ok(value) => value,
            Err(e) => {
                r.errors
                    .push(format!("{}: extraction incomplete: {e:#}", path.display()));
                continue;
            }
        };
        if units.iter().all(|s| s.trim().is_empty()) {
            r.errors.push(format!(
                "{}: no manuscript text was extracted",
                path.display()
            ));
            continue;
        }
        r.files.push(path.clone());
        r.extractions
            .push(json!({"path":path,"extractor":kind,"text_units":units.len()}));
        for (index, unit) in units.iter().enumerate() {
            let raw = unit.replace(['*', '\x60', '\u{ad}'], "");
            let stripped = heading.replace_all(raw.trim(), "");
            let value = spaces.replace_all(&stripped, " ");
            for (rule, pat) in &rules {
                for m in pat.find_iter(&value) {
                    let breaks = ['.', '!', '?', '。', '！', '？', '\n'];
                    let before = value[..m.start()].rsplit(breaks).next().unwrap_or("");
                    let after = value[m.end()..].split(breaks).next().unwrap_or("");
                    if rule.starts_with("user selection")
                        && context.is_match(&format!("{before}{}{after}", m.as_str()))
                    {
                        continue;
                    }
                    let excerpt = m.as_str().trim().chars().take(240).collect::<String>();
                    let mut item = json!({"path":path,"rule":rule,"excerpt":excerpt});
                    item[kind] = json!(index + 1);
                    r.matches.push(item);
                    r.findings.push(format!(
                        "{}: {kind} {}: {rule} ({excerpt})",
                        path.display(),
                        index + 1
                    ));
                }
            }
        }
    }
    r.findings.extend(r.errors.iter().cloned());
    r.ok = r.findings.is_empty();
    r.status = if !r.errors.is_empty() {
        "extraction_incomplete"
    } else if r.ok {
        "no_rule_matches"
    } else {
        "review_required"
    };
    r
}
pub(super) fn run(a: Args) -> Result<bool> {
    let paths = if a.source.is_empty() {
        [
            "final_paper/main.tex",
            "final_paper/paper.md",
            "final_paper.md",
        ]
        .iter()
        .map(|s| a.output_dir.join(s))
        .filter(|p| p.is_file())
        .collect()
    } else {
        a.source
    };
    let report = validate(&paths);
    if a.write {
        report.write(&a.output_dir, &paths)?;
    }
    if a.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    }
    if a.markdown || !a.json {
        print!("{}", report.markdown());
    }
    Ok(report.ok)
}
