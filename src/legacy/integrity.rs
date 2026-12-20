use super::*;

struct Dimension {
    name: &'static str,
    prefix: &'static str,
    findings: Vec<Value>,
}
impl Dimension {
    fn new(name: &'static str, prefix: &'static str) -> Self {
        Self {
            name,
            prefix,
            findings: vec![],
        }
    }
    fn issue(
        &mut self,
        id: usize,
        severity: &str,
        what: impl AsRef<str>,
        cause: &str,
        fix: &str,
        impact: &str,
    ) {
        self.findings.push(json!({"id":format!("{}-{id:03}",self.prefix),"severity":severity,"what":what.as_ref(),
            "root_cause":cause,"fix":fix,"downstream":impact,"teaching":if severity=="INFO"{String::new()}else{format!("{cause} {fix}")}}));
    }
    fn finish(mut self, clean: &str) -> Value {
        if self.findings.is_empty() && !clean.is_empty() {
            self.issue(0, "INFO", clean, "", "", "");
        }
        let has = |severity: &str| self.findings.iter().any(|v| v["severity"] == severity);
        let status = if has("BLOCKER") {
            "BLOCKED"
        } else if has("WARNING") {
            "WARNINGS"
        } else {
            "CLEAN"
        };
        json!({"name":self.name,"status":status,"findings":self.findings})
    }
}
fn chain(root: &Path, strict: bool, rewrite: bool) -> Value {
    let mut required = vec![
        "lumathesis_config.json",
        "research_dossier.md",
        "exemplar_learning_dossier.md",
        "citation_support_bank.md",
        "confirmed_motivation.md",
        "section_blueprints.md",
    ];
    if strict {
        required.push("writing_rationale_matrix.md");
    }
    if rewrite {
        required.extend([
            "original_logic_map.md",
            "evidence_bank.md",
            "rewrite_matrix.md",
            "logic_transfer_audit.md",
        ]);
    } else {
        required.push("source_inventory.md");
    }
    let mut d = Dimension::new("Artifact Chain", "ART");
    for (i, path) in required.iter().enumerate() {
        if !root.join(path).is_file()
            && !(*path == "lumathesis_config.json" && crate::compat::config_path(root).is_file())
        {
            d.issue(
                i + 1,
                "BLOCKER",
                format!("Required artifact {path} is missing"),
                "A workflow artifact is unavailable.",
                "Revisit the producing stage and regenerate it from source materials.",
                "Later checks cannot establish provenance.",
            );
        }
    }
    d.finish("All required artifacts present")
}

fn depth(root: &Path, strict: bool) -> Result<Value> {
    let mut d = Dimension::new("Reasoning Depth", "RSN");
    if !strict {
        return Ok(d.finish("Balanced review does not grade a rationale matrix."));
    }
    let path = root.join("writing_rationale_matrix.md");
    if !path.is_file() {
        d.issue(
            1,
            "BLOCKER",
            "writing_rationale_matrix.md not found",
            "Strict review requires documented reasoning.",
            "Prepare the rationale matrix.",
            "Reasoning depth is unknown.",
        );
    } else {
        let raw = text(&path)?;
        let rows = rows(&raw);
        if rows.len() < 2 {
            d.issue(
                2,
                "BLOCKER",
                "No parseable Markdown data rows in writing_rationale_matrix.md",
                "Missing table or data rows.",
                "Provide a header and one row per writing unit.",
                "The writing plan cannot be checked.",
            );
        } else {
            let lengths = rows
                .iter()
                .skip(1)
                .map(|r| r.join(" ").chars().count())
                .collect::<Vec<_>>();
            if lengths[0] < 300 {
                d.issue(
                    3,
                    "WARNING",
                    "The first rationale row has fewer than 300 characters.",
                    "The design may be underexplained.",
                    "Explain the motivating gap and the planned change.",
                    "Later rows may lack context.",
                );
            }
            let n = lengths.iter().filter(|&&n| n < 80).count();
            if n > 0 {
                let block = n > 2 && 10 * n > 3 * lengths.len();
                d.issue(
                    if block { 4 } else { 5 },
                    if block { "BLOCKER" } else { "WARNING" },
                    format!("{n} of {} rows are shallow (< 80 chars)", lengths.len()),
                    "Short rows may be placeholders.",
                    "Identify the problem, evidence and intended change per row.",
                    "Reviewers may miss the rationale for a change.",
                );
            }
        }
    }
    Ok(d.finish("All rationale rows meet depth thresholds."))
}

fn evidence(root: &Path, rewrite: bool) -> Result<Value> {
    let mut d = Dimension::new("Evidence Chain", "EVD");
    if rewrite {
        let m = optional(&root.join("rewrite_matrix.md"))?;
        let pattern = re(r"(?i)unsupported|no evidence|\[verify\]|tbd|todo");
        let n = rows(&m)
            .iter()
            .skip(1)
            .filter(|r| pattern.is_match(&r.join(" ")))
            .count();
        if n > 0 {
            d.issue(
                1,
                "WARNING",
                format!("{n} rewrite matrix rows flagged as unsupported or unverified"),
                "Evidence links are pending.",
                "Provide sources or narrow the claims.",
                "Unsupported claims may survive into the final text.",
            );
        }
        let bank = root.join("evidence_bank.md");
        if bank.is_file() && text(&bank)?.chars().count() < 300 {
            d.issue(
                2,
                "WARNING",
                "evidence_bank.md is very short",
                "Claims may lack evidence entries.",
                "Check each claim against the available material.",
                "Reviewers may be unable to locate primary evidence.",
            );
        }
    }
    Ok(d.finish("No evidence-chain issue detected."))
}
fn process(tex: &str) -> Value {
    let mut d = Dimension::new("Process-Language Leak", "PRL");
    let cut = re(r"\\begin\{thebibliography\}|\\bibliography\b");
    let body = cut.split(tex).next().unwrap_or_default();
    if body.trim().is_empty() {
        return d.finish("");
    }
    let patterns = [
        r"(?:导师|老师|审稿人|评审专家?|审稿专家)[^。\n]{0,12}(?:审阅|意见|批注|反馈|建议)",
        r"初稿[^。\n]{0,10}(?:审阅|意见|修改|问题|不足)",
        r"(?:针对|根据|按照|围绕)[^。\n]{0,16}(?:审阅意见|修改意见|审稿意见|导师[^。\n]{0,6}意见)",
        r"本文[^。\n]{0,12}(?:重新组织|重组|沿一条主线)",
        r"(?:针对|根据|按照)[^。\n]{0,16}(?:意见|建议|反馈)[^。\n]{0,10}(?:重写|重新组织|重组|调整结构|重新撰写)",
        r"(?i)\b(?:supervisor|advisor|reviewer)s?['’]?s?\s+(?:comment|feedback|suggestion|note|review|critique)",
        r"(?i)\b(?:earlier|previous|prior|first|initial)\s+(?:draft|version)\s+(?:of (?:the|this) (?:paper|manuscript)|lacked|had|was|did not)",
        r"(?i)\b(?:reorganiz|restructur)(?:e|ed|ing)\s+(?:the|this)\s+(?:paper|manuscript|introduction|draft|section)",
        r"(?i)\bin response to (?:the )?(?:supervisor|advisor|reviewer|feedback|comment)",
    ];
    let hits = patterns
        .iter()
        .filter_map(|p| re(p).find(body).map(|m| m.as_str()))
        .take(4)
        .collect::<Vec<_>>();
    if !hits.is_empty() {
        d.issue(
            1,
            "BLOCKER",
            format!(
                "Manuscript body contains writing-process language: {}",
                hits.join(", ")
            ),
            "Drafting notes may have entered the manuscript.",
            "Move editorial explanations to the response letter.",
            "This can distract readers from the research.",
        );
    }
    d.finish("No writing-process language detected.")
}

fn patterns(tex: &str, bib: Option<&str>) -> Value {
    let mut d = Dimension::new("Integrity Patterns", "INT");
    if tex.trim().is_empty() {
        d.issue(
            1,
            "WARNING",
            "No manuscript text to scan for integrity patterns",
            "Missing TeX manuscript.",
            "Prepare final_paper and repeat the audit.",
            "Text quality remains unverified.",
        );
        return d.finish("");
    }
    if let Some(bib) = bib {
        let keys = re(r"@\w+\s*\{\s*([^,]+)")
            .captures_iter(bib)
            .map(|c| c[1].trim().to_owned())
            .collect::<BTreeSet<_>>();
        let mut missing = BTreeSet::new();
        for c in re(r"\\cite\w*\*?(?:\[[^\]]*\])*\{([^}]+)\}").captures_iter(tex) {
            for key in c[1].split(',').map(str::trim) {
                if !key.is_empty() && !keys.contains(key) {
                    missing.insert(key.to_owned());
                }
            }
        }
        if !missing.is_empty() {
            d.issue(
                1,
                "BLOCKER",
                format!(
                    "Orphan citations: {}",
                    missing.into_iter().collect::<Vec<_>>().join(", ")
                ),
                "No matching BibTeX record.",
                "Correct the citation or provide the verified source.",
                "Citations cannot be resolved.",
            );
        }
    }
    if re(r"p\s*[<>=]\s*0\.0[15](?:\D|$)").is_match(tex) {
        d.issue(
            d.findings.len() + 1,
            "WARNING",
            "Check threshold p-values.",
            "A threshold alone omits the test details.",
            "State the test, statistic and degrees of freedom where applicable.",
            "Statistical interpretation may be incomplete.",
        );
    }
    let lower = tex.to_lowercase();
    let weak = [
        "clearly",
        "obviously",
        "undoubtedly",
        "without a doubt",
        "it is clear that",
    ]
    .into_iter()
    .filter(|w| lower.contains(w))
    .collect::<Vec<_>>();
    if !weak.is_empty() {
        d.issue(
            d.findings.len() + 1,
            "WARNING",
            format!("Weak assertion words: {}", weak.join(", ")),
            "A rhetorical assertion can obscure the support.",
            "Replace it with specific observations.",
            "Readers may question unsupported certainty.",
        );
    }
    let n: usize = [
        "therefore",
        "thus",
        "hence",
        "consequently",
        "it follows that",
    ]
    .iter()
    .map(|&w| lower.matches(w).count())
    .sum();
    let paragraphs = lower.matches("\n\n").count() + 1;
    if 2 * n > 3 * paragraphs {
        d.issue(
            d.findings.len() + 1,
            "WARNING",
            format!("High logical-leap density: {n} connectors in {paragraphs} paragraphs"),
            "The text makes frequent deductions.",
            "Explain the intermediate steps.",
            "A conclusion may appear ungrounded.",
        );
    }
    d.finish("No significant integrity patterns detected.")
}
pub(super) fn run(a: Directory) -> Result<bool> {
    let root = &a.output_dir;
    ensure!(root.is_dir(), "output directory not found");
    let cfg = config(root)?;
    let strict = string(&cfg["review_policy"])
        .trim()
        .eq_ignore_ascii_case("strict");
    let rewrite = cfg["workflow"].as_str().unwrap_or("rewrite_existing") == "rewrite_existing";
    let dir = root.join("final_paper");
    let mut tex = String::new();
    let mut bib = String::new();
    let mut has_bib = false;
    if dir.is_dir() {
        let mut paths = fs::read_dir(dir)?
            .map(|e| e.map(|e| e.path()))
            .collect::<std::io::Result<Vec<_>>>()?;
        paths.sort();
        for p in paths.into_iter().filter(|p| p.is_file()) {
            match p.extension().and_then(|x| x.to_str()) {
                Some("tex") => tex += &(text(&p)? + "\n"),
                Some("bib") => {
                    has_bib = true;
                    bib += &(text(&p)? + "\n");
                }
                _ => (),
            }
        }
    }
    let dimensions = [
        chain(root, strict, rewrite),
        depth(root, strict)?,
        evidence(root, rewrite)?,
        patterns(&tex, has_bib.then_some(&bib)),
        process(&tex),
    ];
    let blocked = dimensions.iter().any(|d| d["status"] == "BLOCKED");
    let total: usize = dimensions.iter().map(|d| list(&d["findings"]).len()).sum();
    let mut md = format!(
        "# Integrity Audit\n\n- Status: {}\n- Findings: {total}\n",
        if blocked { "BLOCKED" } else { "PASS" }
    );
    for dim in &dimensions {
        md += &format!(
            "\n## {} — {}\n",
            string(&dim["name"]),
            string(&dim["status"])
        );
        for f in list(&dim["findings"]) {
            md += &format!(
                "\n- {} {} — {}\n",
                string(&f["id"]),
                string(&f["severity"]),
                string(&f["what"])
            );
            if f["severity"] != "INFO" {
                md += &format!(
                    "  - {}\n  - {}\n",
                    string(&f["teaching"]),
                    string(&f["downstream"])
                );
            }
        }
    }
    a.report("integrity_audit.md",&json!({"output_dir":root,"blocked":blocked,"total_findings":total,"dimensions":dimensions}),&md,!blocked)
}
