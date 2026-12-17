use super::*;

const SECTIONS: &[&str] = &[
    "title|标题|题目",
    "abstract|摘要",
    "introduction|引言|绪论|导论|介绍",
    "method|approach|方法|模型|算法",
    "experiment|实验|评测|评估",
    "result|结果|性能",
    "discussion|讨论|分析",
    "conclusion|结论|总结",
    "figure|fig.|图",
    "table|表",
    "caption|图注|表注|图 |表 ",
    "limitation|局限|不足|限制",
    "acknowledgement|acknowledgment|致谢|鸣谢",
    "appendix|附录",
];
const TABLES: &[&str] = &[
    "writing_rationale_matrix",
    "citation_support_bank",
    "section_blueprints",
    "research_dossier",
    "exemplar_learning_dossier",
    "sota_gap_map",
    "contribution_options_after_research",
    "confirmed_contribution",
    "results_validation",
    "reviewer_audit",
    "original_logic_map",
    "rewrite_matrix",
    "source_inventory",
    "evidence_bank",
    "claim_register",
];

#[derive(Default)]
struct Findings(Vec<Value>);
impl Findings {
    fn add(&mut self, id: &str, severity: &str, what: impl AsRef<str>, fix: &str) {
        self.0
            .push(json!({"id":id,"severity":severity,"what":what.as_ref(),"fix":fix}));
    }
    fn full(&mut self, path: &Path) -> Result<()> {
        if !path.is_file() {
            self.add(
                "FULL-001",
                "BLOCKER",
                "full_paper_translation.zh.md is missing",
                "Translate the full paper including captions and appendices.",
            );
            return Ok(());
        }
        let s = text(path)?.to_lowercase();
        let has_title = re(r"(?m)^#{1,4}\s+.+").is_match(&s);
        let missing = SECTIONS
            .iter()
            .skip(usize::from(has_title))
            .filter(|entry| !entry.split('|').any(|key| s.contains(key)))
            .map(|entry| entry.split('|').next().unwrap())
            .collect::<Vec<_>>();
        if !missing.is_empty() {
            self.add(
                "FULL-002",
                if missing.len() > 3 {
                    "BLOCKER"
                } else {
                    "WARNING"
                },
                format!("Possible missing sections: {}", missing.join(", ")),
                "Check each heading and caption against the manuscript.",
            );
        }
        if s.chars().count() < 1000 {
            self.add(
                "FULL-003",
                "BLOCKER",
                "Full paper translation is shorter than 1000 characters",
                "Translate all sections.",
            );
        } else if missing.is_empty() {
            self.add("FULL-000", "INFO", "Full paper section keywords found", "");
        }
        Ok(())
    }
    fn quality(&mut self, raw: &str, docx: bool, marker: &Regex) {
        let zh = re("[一-鿿]").find_iter(raw).count();
        let n = zh + re("[a-zA-Z]{3,}").find_iter(raw).count();
        let (name, prefix) = if docx {
            ("paper.zh.docx", "ZH-DOCX")
        } else {
            ("full_paper_translation.zh.md", "ZH")
        };
        if n > 100 && 10 * zh < 3 * n {
            self.add(
                &format!("{prefix}-RATIO-001"),
                "BLOCKER",
                format!("Less than 30% Chinese text in {name}"),
                "Check for untranslated paragraphs.",
            );
        }
        if marker.is_match(raw) {
            self.add(
                &format!("{prefix}-MARKDOWN-001"),
                "BLOCKER",
                format!("Raw Markdown emphasis in {name}"),
                "Render emphasis in the output format.",
            );
        }
    }
}
pub(super) fn run(args: Directory) -> Result<bool> {
    let root = &args.output_dir;
    ensure!(root.is_dir(), "output directory not found");
    let cfg = config(root)?;
    let dir = root.join("translation_zh");
    let mut groups = vec!["TRANSLATION_COMMON"];
    if matches!(
        string(&cfg["scene"]).trim().to_lowercase().as_str(),
        "journal" | "conference" | "competition"
    ) {
        groups.push("TRANSLATION_EVIDENCE_BEARING");
    }
    groups.push(
        if cfg["workflow"].as_str().unwrap_or("rewrite_existing") == "rewrite_existing" {
            "TRANSLATION_REWRITE"
        } else {
            "TRANSLATION_BUILD"
        },
    );
    let registry = artifacts();
    let required = groups
        .iter()
        .flat_map(|g| list(&registry[*g]))
        .map(string)
        .collect::<Vec<_>>();
    let mut f = Findings::default();
    for path in &required {
        if !root.join(path).is_file() {
            f.add(
                &format!("FILE-{:03}", f.0.len() + 1),
                "BLOCKER",
                format!("Missing translation: {path}"),
                "Translate the complete source artifact.",
            );
        }
    }
    if f.0.is_empty() {
        f.add("FILE-000", "INFO", "All required translations present", "");
    }
    let (mut structure, mut density, mut tables) = (0, 0, 0);
    for name in registry
        .as_object()
        .unwrap()
        .iter()
        .filter(|(k, _)| k.starts_with("TRANSLATION_"))
        .flat_map(|(_, a)| list(a))
        .map(string)
    {
        let Some(short) = name.strip_prefix("translation_zh/") else {
            continue;
        };
        let before = root.join(short.replace(".zh.md", ".md"));
        let after = root.join(name);
        if !before.is_file() || !after.is_file() {
            continue;
        }
        let (src, tr) = (text(&before)?, text(&after)?);
        if TABLES.contains(&short.trim_end_matches(".zh.md")) {
            tables += 1;
            let (a, b) = (rows(&src).len(), rows(&tr).len());
            if b < a {
                structure += 1;
                f.add(
                    &format!("STRUCT-{structure:03}"),
                    "BLOCKER",
                    format!("{name} missing {} table rows", a - b),
                    "Preserve rows individually.",
                );
            }
        }
        let (a, b) = (src.chars().count(), tr.chars().count());
        if a >= 300 && 2 * b < a {
            density += 1;
            f.add(
                &format!("DENS-{density:03}"),
                if 4 * b < a { "BLOCKER" } else { "WARNING" },
                format!("{name} low content density ({b}/{a})"),
                "Check for omitted passages.",
            );
        }
    }
    if tables > 0 && structure == 0 {
        f.add("STRUCT-000", "INFO", "Tabular row counts preserved", "");
    }
    if density == 0 {
        f.add(
            "DENS-000",
            "INFO",
            "No low density detected in paired files",
            "",
        );
    }
    let full = dir.join("full_paper_translation.zh.md");
    f.full(&full)?;
    let manifest = dir.join("manifest.md");
    if manifest.is_file() {
        let m = text(&manifest)?;
        let missing = required
            .iter()
            .filter(|v| !m.contains(v.rsplit('/').next().unwrap()))
            .count();
        let gaps = re("(?i)missing|partial|not translated|缺失|未翻译|部分翻译").is_match(&m);
        if missing > 0 {
            f.add(
                "MANIFEST-002",
                "WARNING",
                format!("{missing} files absent from manifest"),
                "List each translation.",
            );
        }
        if gaps {
            f.add(
                "MANIFEST-003",
                "BLOCKER",
                "Manifest reports incomplete translations",
                "Resolve each gap and update the manifest.",
            );
        }
        if !gaps && missing == 0 {
            f.add("MANIFEST-000", "INFO", "Manifest complete", "");
        }
    } else {
        f.add(
            "MANIFEST-001",
            "BLOCKER",
            "Missing translation manifest",
            "Create translation_zh/manifest.md.",
        );
    }
    let doc = root.join("final_paper/paper.zh.docx");
    let report = root.join("word_report.zh.md");
    if cfg["word_output"] != false
        && cfg["word_output"] != 0
        && !matches!(
            string(&cfg["word_output"]).trim().to_lowercase().as_str(),
            "false" | "no" | "0" | "none"
        )
    {
        if full.is_file() && !doc.is_file() {
            f.add(
                "DOCX-001",
                "BLOCKER",
                "Missing final_paper/paper.zh.docx",
                "Export the Chinese manuscript to DOCX.",
            );
        }
        if doc.is_file() {
            if !report.is_file() {
                f.add(
                    "DOCX-002",
                    "BLOCKER",
                    "Missing word_report.zh.md",
                    "Run word-guard on the Chinese document.",
                );
            } else {
                f.add(
                    "DOCX-000",
                    "INFO",
                    "Chinese DOCX and report are present",
                    "",
                );
            }
        }
    }
    if ["translation_package", "output_language"]
        .iter()
        .any(|&key| string(&cfg[key]).eq_ignore_ascii_case("zh"))
    {
        let marker = re(
            r"\*\*[^*\n]+\*\*|(?:^|[^A-Za-z0-9_])\*[A-Za-z][^*\n]*[A-Za-z]\*(?:$|[^A-Za-z0-9_])",
        );
        let start = f.0.len();
        f.quality(&optional(&full)?, false, &marker);
        if doc.is_file() {
            match text(&doc) {
                Ok(raw) if !raw.trim().is_empty() => f.quality(&raw, true, &marker),
                _ => f.add(
                    "ZH-DOCX-READ",
                    "BLOCKER",
                    "Cannot read visible Chinese DOCX text",
                    "Regenerate and verify the document.",
                ),
            }
        }
        if marker.is_match(&optional(&report)?) {
            f.add(
                "ZH-MARKDOWN-002",
                "WARNING",
                "Markdown emphasis in Chinese Word report",
                "Inspect exported formatting.",
            );
        }
        if start == f.0.len() {
            f.add(
                "ZH-QUALITY-000",
                "INFO",
                "No language or emphasis issue detected",
                "",
            );
        }
    }
    let blocked = f.0.iter().any(|v| v["severity"] == "BLOCKER");
    let mut md = format!(
        "# Translation Guard Report\n\n- Output directory: {}\n- Status: {}\n",
        root.display(),
        if blocked { "BLOCKED" } else { "PASS" }
    );
    for v in &f.0 {
        md += &format!(
            "\n### {} — {}\n\n{}\n\n{}\n",
            string(&v["id"]),
            string(&v["severity"]),
            string(&v["what"]),
            string(&v["fix"])
        );
    }
    if args.write {
        ensure!(!dir.is_symlink(), "translation_zh is a symlink");
    }
    args.report(
        "translation_zh/translate_guard_report.md",
        &json!({"output_dir":root,"blocked":blocked,"total_findings":f.0.len(),"findings":f.0}),
        &md,
        !blocked,
    )
}
