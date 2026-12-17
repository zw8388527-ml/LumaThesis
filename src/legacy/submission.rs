use super::*;
use std::io::Read;
use zip::ZipArchive;

#[derive(Args)]
pub struct Options {
    #[arg(default_value = "paper_rewriting_output/submission_package")]
    output_dir: PathBuf,
    #[arg(long, default_value_t = 3)]
    min: usize,
    #[arg(long, default_value_t = 5)]
    max: usize,
    #[arg(long, default_value_t = 85)]
    max_chars: usize,
    #[command(flatten)]
    format: Format,
    #[arg(long)]
    write: bool,
    /// Apply default Word fonts and page geometry before checking.
    #[arg(long)]
    fix_fonts: bool,
}

#[derive(Default)]
struct Report {
    issues: Vec<String>,
    warnings: Vec<String>,
    pending: BTreeSet<String>,
    files: Vec<String>,
}
impl Report {
    fn highlights(&mut self, name: &str, raw: &str, opt: &Options) -> usize {
        let bullet = re(r"^(?:[-*+]\s+|\d+[.)]\s+)(.+)$");
        let rationale = re(r"(?i)^rationale[: ]");
        let cite = re(
            r"\\cite[a-zA-Z]*\s*\{|\[@[\w:.\-]+(?:\s*;\s*@[\w:.\-]+)*\]|\[\d{1,3}(?:\s*[,;\-]\s*\d{1,3})*\]",
        );
        let pending = re(r"(?i)\bTODO\b|\[\[|\]\]");
        let mut n = 0;
        for line in raw.lines().map(str::trim) {
            let item = bullet.captures(line);
            if rationale.is_match(line) || item.as_ref().is_some_and(|v| rationale.is_match(&v[1]))
            {
                self.issues.push(format!(
                    "{name} contains a rationale line. Keep only final bullets."
                ));
                continue;
            }
            if let Some(c) = item {
                n += 1;
                let chars = c[1].trim().chars().count();
                if chars > opt.max_chars {
                    self.issues.push(format!(
                        "{name} highlight {n} is too long: {chars} chars > {}.",
                        opt.max_chars
                    ));
                }
                if cite.is_match(&c[1]) {
                    self.issues
                        .push(format!("highlight {n} contains a citation marker."));
                }
                if pending.is_match(&c[1]) {
                    self.issues.push(format!(
                        "highlight {n} contains TODO or a double-bracket placeholder."
                    ));
                }
            }
        }
        if !(opt.min..=opt.max).contains(&n) {
            self.issues.push(format!(
                "{name} has {n} highlights, expected {}-{}.",
                opt.min, opt.max
            ));
        }
        if cite.is_match(raw) {
            self.issues
                .push(format!("{name} contains citation markers."));
        }
        if pending.is_match(raw) {
            self.issues.push(format!(
                "{name} contains TODO or a double-bracket placeholder."
            ));
        }
        n
    }

    fn cover(&mut self, name: &str, raw: &str) -> usize {
        let mut words = re("[A-Za-z]+(?:[-'][A-Za-z]+)?").find_iter(raw).count();
        if words < 50 {
            words = words.max(re("[一-鿿]").find_iter(raw).count() / 2);
        }
        if words < 60 {
            self.issues.push(format!(
                "{name} has only {words} words and appears truncated."
            ));
        }
        if words > 0 && !(250..=400).contains(&words) {
            self.warnings.push(format!(
                "{name} has {words} words. Typical cover letters have 250–400 words."
            ));
        }
        if !re(r"(?i)\boriginal(?:ity)?\b|not\s+been\s+(?:previously\s+)?published|previously\s+unpublished\b|unpublished\s+(?:work|manuscript|material|results?)\b|原创|未(?:曾|经)?(?:公开)?发表").is_match(raw){
            self.issues.push(format!("{name} must include an originality statement."));
        }
        if !re(r"(?i)not\s+(?:currently\s+)?(?:being\s+)?(?:under|in)\s+(?:active\s+)?(?:consideration|review)|not\s+being\s+considered\b|(?:will\s+not\s+be|not\s+(?:been\s+)?)(?:concurrently\s+|simultaneously\s+)?submitted\s+(?:to\s+|for\s+)?(?:any\s+)?(?:other|another|elsewhere)|\bno\s+(?:simultaneous|concurrent|duplicate)\s+submission|\b(?:exclusively|solely)\s+(?:submitted|to)\b|未一稿多投|未同时投稿|未投他刊|未(?:同时)?(?:向|在)?其他?(?:刊物|期刊|杂志)").is_match(raw){
            self.issues.push(format!("{name} must include a no simultaneous submission statement."));
        }
        let placeholders = re(r"\[[A-Z][A-Z0-9 /._-]{2,}\]");
        if placeholders.is_match(raw) {
            self.warnings.push(format!(
                "{name} contains pending fields. Complete before submission."
            ));
            self.pending
                .extend(placeholders.find_iter(raw).map(|m| m.as_str().to_owned()));
        }
        words
    }

    fn docx(&mut self, name: &str, path: &Path, fix: bool) -> Result<()> {
        const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
        let zh = name.ends_with(".zh.docx");
        ensure!(!text(path)?.trim().is_empty(), "no readable text");
        let mut zip = ZipArchive::new(fs::File::open(path)?)?;
        ensure!(
            zip.index_for_name("[Content_Types].xml").is_some(),
            "missing required DOCX parts"
        );
        if fix {
            drop(zip);
            crate::documents::submission_fonts(path)?;
            zip = ZipArchive::new(fs::File::open(path)?)?;
        }
        let font = if zh { "SimSun" } else { "Times New Roman" };
        let mut set = false;
        for part in ["word/document.xml", "word/styles.xml"] {
            if zip.index_for_name(part).is_none() {
                continue;
            }
            let mut raw = String::new();
            let member = zip.by_name(part)?;
            ensure!(member.size() <= 32 * 1024 * 1024, "oversized XML");
            member.take(32 * 1024 * 1024).read_to_string(&mut raw)?;
            let doc = roxmltree::Document::parse(&raw)?;
            set |= doc.descendants().any(|node| {
                node.has_tag_name((W, "rFonts")) && node.attributes().any(|a| a.value() == font)
            });
            if part == "word/document.xml" {
                if let Some(section) = doc.descendants().find(|n| n.has_tag_name((W, "sectPr"))) {
                    for (tag, label) in [("pgSz", "size"), ("pgMar", "margins")] {
                        if !section.children().any(|n| n.has_tag_name((W, tag))) {
                            self.warnings
                                .push(format!("{name} does not set page {label}."));
                        }
                    }
                } else {
                    self.warnings
                        .push(format!("{name} does not set page section properties."));
                }
            }
        }
        if !set {
            self.warnings.push(format!("{name} does not set {font}."));
        }
        self.files.push(name.into());
        Ok(())
    }
}

pub(super) fn run(opt: Options) -> Result<bool> {
    ensure!(opt.min <= opt.max, "--min exceeds --max");
    let root = &opt.output_dir;
    let cfg = if root.join("paper_spine_config.json").is_file() {
        config(root)?
    } else {
        config(root.parent().unwrap_or(root))?
    };
    let language = cfg["output_language"]
        .as_str()
        .unwrap_or("en")
        .to_lowercase();
    let mut r = Report::default();
    let mut counts = [[0; 2]; 2];
    let need_zh =
        language == "zh" || string(&cfg["translation_package"]).eq_ignore_ascii_case("zh");
    for (i, (lang, required)) in [("en", language != "zh"), ("zh", need_zh)]
        .into_iter()
        .enumerate()
    {
        for (j, stem) in ["highlights", "cover_letter"].iter().enumerate() {
            for ext in ["md", "docx"] {
                let name = format!("{stem}.{lang}.{ext}");
                let p = root.join(&name);
                if !p.is_file() {
                    if required {
                        r.issues.push(format!("{name} is missing."));
                    }
                    continue;
                }
                if ext == "docx" {
                    if let Err(err) = r.docx(&name, &p, opt.fix_fonts) {
                        r.issues.push(format!("{name}: {err:#}"));
                    }
                } else {
                    let raw = text(&p)?;
                    counts[i][j] = if j == 0 {
                        r.highlights(&name, &raw, &opt)
                    } else {
                        r.cover(&name, &raw)
                    };
                }
            }
        }
    }
    let pass = r.issues.is_empty();
    let data = json!({"output_dir":root,"ok":pass,"language":language,"highlights_required":true,
        "highlight_count":counts[0][0],"cover_word_count":counts[0][1],"zh_highlight_count":counts[1][0],"zh_cover_word_count":counts[1][1],
        "docx_files":r.files,"warnings":r.warnings,"findings":r.issues,"pending_items":r.pending});
    let mut md = format!(
        "# Submission Check\n\n- Status: {}\n- Language: {language}\n- English highlights: {}\n- English cover letter words: {}\n- Chinese highlights: {}\n- Chinese cover letter words: {}\n",
        if pass { "PASS" } else { "FAIL" },
        counts[0][0],
        counts[0][1],
        counts[1][0],
        counts[1][1]
    );
    for (key, title) in [
        ("docx_files", "Word documents"),
        ("findings", "Findings"),
        ("warnings", "Warnings"),
        ("pending_items", "待填清单"),
    ] {
        md += &format!("\n## {title}\n\n");
        for item in list(&data[key]) {
            md += &format!("- {}\n", string(item));
        }
        if list(&data[key]).is_empty() {
            md += "- None\n";
        }
    }
    opt.format.report(
        &data,
        &md,
        opt.write
            .then(|| root.join("submission_check.md"))
            .as_deref(),
        pass,
    )
}
