//! Local rendering and review. A layout measurement cannot approve a paper.
use crate::{load, save, save_json, sha, within};
use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use serde_json::{Value as V, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
const PAGE: &[&str] = &[
    "title_author_header_bounds",
    "media_crop_box",
    "clipping",
    "blank_or_float_only",
    "readability",
];
const FIGURE: &[&str] = &[
    "method_names",
    "panel_labels",
    "baselines",
    "metrics",
    "datasets",
    "caption_text_alignment",
    "story_claim_alignment",
    "panel_role_alignment",
    "claim_boundary_respected",
];
#[derive(clap::Subcommand)]
pub enum Commands {
    /// Render and inspect a PDF or validate manual review receipts. Requires Poppler.
    #[command(alias = "visual_readiness_check")]
    VisualReadinessCheck {
        #[arg(default_value = "paper_rewriting_output")]
        output_dir: PathBuf,
        #[arg(long, conflicts_with = "inspect_pdf")]
        prepare: bool,
        #[arg(long)]
        inspect_pdf: Option<PathBuf>,
        #[arg(long,default_value_t=1,value_parser=clap::value_parser!(u8).range(1..=2))]
        columns: u8,
        #[arg(long,default_value_t=144,value_parser=clap::value_parser!(u32).range(36..=600))]
        dpi: u32,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        markdown: bool,
        #[arg(long)]
        write: bool,
    },
    /// Locate text in user-declared PDF header/footer bands with pdftotext -bbox.
    #[command(alias = "pdf_reserved_band_probe")]
    PdfReservedBandProbe {
        pdf: PathBuf,
        #[arg(long)]
        report: PathBuf,
        #[arg(long)]
        header_mm: Option<f64>,
        #[arg(long)]
        footer_mm: Option<f64>,
        #[arg(long)]
        allow_text_regex: Option<String>,
        #[arg(long)]
        fail_on_candidates: bool,
    },
}
fn run(cmd: &mut Command) -> Result<Vec<u8>> {
    let o = cmd
        .env("LC_ALL", "C")
        .output()
        .with_context(|| format!("install Poppler ({:?})", cmd.get_program()))?;
    ensure!(
        o.status.success(),
        "Poppler failed: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    Ok(o.stdout)
}
fn info(pdf: &Path) -> Result<(usize, String)> {
    ensure!(
        pdf.metadata()?.len() <= 128 * 1024 * 1024,
        "PDF inspection limit 128 MiB"
    );
    let p = pdf.canonicalize()?;
    let report = String::from_utf8_lossy(&run(Command::new("pdfinfo").arg(&p))?).into_owned();
    let n = Regex::new(r"(?m)^Pages:\s+(\d+)")?
        .captures(&report)
        .context("no page count")?[1]
        .parse::<usize>()?;
    ensure!((1..=500).contains(&n), "expected 1–500 pages");
    let boxes = run(Command::new("pdfinfo")
        .args(["-box", "-f", "1", "-l", &n.to_string()])
        .arg(&p))?;
    let text = String::from_utf8_lossy(&boxes).into_owned();
    for k in ["CropBox:", "MediaBox:"] {
        let mut count = 0;
        for line in text.lines().filter_map(|l| l.split_once(k)) {
            let v = line
                .1
                .split_whitespace()
                .map(str::parse::<f64>)
                .collect::<Result<Vec<_>, _>>()?;
            ensure!(
                v.len() == 4 && v.iter().all(|x| x.is_finite()) && v[2] > v[0] && v[3] > v[1],
                "invalid {k}"
            );
            count += 1;
        }
        ensure!(count == n, "missing {k}");
    }
    Ok((n, text))
}
fn measure(data: &[u8], w: usize, h: usize, left: usize, right: usize) -> V {
    let x0 = w * left / 100;
    let x1 = w * right / 100;
    let min = 2.max(((x1 - x0) * 6).div_ceil(1000));
    let (mut occupied, mut longest, mut gap, mut start) = (0, 0, 0, 0);
    let top = h * 8 / 100;
    let bottom = h * 92 / 100;
    for y in top..bottom {
        if data[y * w + x0..y * w + x1]
            .iter()
            .filter(|b| **b < 225)
            .take(min)
            .count()
            >= min
        {
            occupied += 1;
            gap = 0
        } else {
            gap += 1;
            if gap > longest {
                longest = gap;
                start = y + 1 - gap;
            }
        }
    }
    let rows = (bottom - top) as f64;
    json!({"occupied_row_fraction":occupied as f64/rows,"largest_void_fraction":longest as f64/rows,"largest_void_y_normalized":[start as f64/h as f64,(start+longest)as f64/h as f64],"bbox_normalized":[left as f64/100.,0.08,right as f64/100.,0.92]})
}
fn inspect(pdf: &Path, columns: u8) -> Result<V> {
    let (n, _) = info(pdf)?;
    let hash = sha(pdf)?;
    let mut pages = vec![];
    let mut findings = vec![];
    let tmp = tempfile::tempdir()?;
    let p = tmp.path().join("page");
    let re = regex::bytes::Regex::new(r"^P5\s+(\d+)\s+(\d+)\s+255\n")?;
    for i in 1..=n {
        run(Command::new("pdftoppm")
            .args([
                "-gray",
                "-f",
                &i.to_string(),
                "-l",
                &i.to_string(),
                "-singlefile",
                "-scale-to",
                "1200",
            ])
            .arg(pdf.canonicalize()?)
            .arg(&p))?;
        let data = fs::read(p.with_extension("pgm"))?;
        let header = re.captures(&data).context("invalid PGM data")?;
        let w = std::str::from_utf8(&header[1])?.parse::<usize>()?;
        let h = std::str::from_utf8(&header[2])?.parse::<usize>()?;
        let pixels = &data[header[0].len()..];
        ensure!(
            (10..=1201).contains(&w) && (10..=1201).contains(&h) && pixels.len() == w * h,
            "invalid page dimensions"
        );
        let mut regions = json!({"body":measure(pixels,w,h,8,92)});
        if columns == 2 {
            regions["left_column"] = measure(pixels, w, h, 8, 48);
            regions["right_column"] = measure(pixels, w, h, 52, 92);
        }
        let context = if i == 1 {
            "first_page"
        } else if i == n {
            "last_page"
        } else {
            "interior_page"
        };
        for (key, value) in regions.as_object().unwrap() {
            let occ = value["occupied_row_fraction"].as_f64().unwrap();
            let gap = value["largest_void_fraction"].as_f64().unwrap();
            let code = if occ < 0.025 {
                "nearly_empty_region"
            } else if gap > 0.2 {
                "large_vertical_void"
            } else if occ < 0.28 && gap > 0.12 {
                "sparse_region"
            } else {
                continue;
            };
            findings
                .push(json!({"page":i,"context":context,"region":key,"code":code,"metrics":value}));
        }
        pages.push(json!({"page":i,"context":context,"regions":regions}));
    }
    ensure!(hash == sha(pdf)?, "PDF changed during inspection");
    Ok(
        json!({"status":if findings.is_empty(){"no_layout_signals"}else{"review_required"},"pdf":pdf,"sha256":hash,"expected_columns":columns,"page_count":n,"pages_analyzed":n,"pages":pages,"findings":findings,"quality_approval":false,"errors":[]}),
    )
}
fn bands(pdf: &Path, head: Option<f64>, foot: Option<f64>, allow: Option<String>) -> Result<V> {
    ensure!(
        head.is_some() || foot.is_some(),
        "declare at least one band"
    );
    for v in [head, foot].into_iter().flatten() {
        ensure!(v.is_finite() && v > 0., "invalid band");
    }
    let (n, boxes) = info(pdf)?;
    let rotations = Regex::new(r"rot:\s+(-?\d+)")?;
    ensure!(
        rotations.captures_iter(&boxes).count() == n
            && rotations.captures_iter(&boxes).all(|c| &c[1] == "0"),
        "rotated or unknown page orientation"
    );
    let bytes = run(Command::new("pdftotext")
        .args(["-bbox", "-cropbox"])
        .arg(pdf.canonicalize()?)
        .arg("-"))?;
    let body = std::str::from_utf8(&bytes)?;
    let doc = roxmltree::Document::parse(&body[body.find("<html").context("no bbox HTML")?..])?;
    let rx = allow
        .as_ref()
        .map(|s| Regex::new(&format!("^(?:{s})$")))
        .transpose()?;
    let mut pages = vec![];
    let mut count = 0;
    let header = head.unwrap_or_default() * 72. / 25.4;
    let footer = foot.unwrap_or_default() * 72. / 25.4;
    for page in doc.descendants().filter(|x| x.has_tag_name("page")) {
        let height = page
            .attribute("height")
            .context("no height")?
            .parse::<f64>()?;
        ensure!(
            height.is_finite() && height > header + footer,
            "reserved bands consume page"
        );
        let mut found = vec![];
        let mut allowed = vec![];
        for word in page.descendants().filter(|x| x.has_tag_name("word")) {
            let text = word.text().unwrap_or_default();
            let bbox = ["xMin", "yMin", "xMax", "yMax"]
                .iter()
                .map(|k| Ok(word.attribute(*k).context("no bbox")?.parse::<f64>()?))
                .collect::<Result<Vec<_>>>()?;
            let mut hits = vec![];
            if head.is_some() && bbox[1] < header {
                hits.push("header");
            }
            if foot.is_some() && bbox[3] > height - footer {
                hits.push("footer");
            }
            if hits.is_empty() {
                continue;
            }
            let item = json!({"text":text,"bbox":bbox,"bands":hits});
            if rx.as_ref().is_some_and(|r| r.is_match(text)) {
                allowed.push(item)
            } else {
                found.push(item);
                count += 1;
            }
        }
        pages.push(
            json!({"page":pages.len()+1,"candidates":found,"caller_regex_exemptions":allowed}),
        );
    }
    ensure!(pages.len() == n, "page count mismatch");
    Ok(
        json!({"schema":"pdf-reserved-band-probe/2","execution_error":null,"input":pdf,"declared_header_mm":head,"declared_footer_mm":foot,"caller_allow_regex":allow,"candidate_count":count,"pages":pages,"quality_approval":false,"limitations":"Word bounding boxes only. No OCR or graphics analysis."}),
    )
}
fn checks(names: &[&str]) -> V {
    let mut v = json!({});
    for &name in names {
        v[name] = json!({"status":"pending","note":""});
    }
    v
}
fn optional_hash(root: &Path, file: &str) -> Result<String> {
    if root.join(file).exists() {
        sha(&within(root, file)?)
    } else {
        Ok(String::new())
    }
}
fn inventory(root: &Path) -> Result<Vec<String>> {
    if !root.join("final_paper/main.tex").is_file() {
        return Ok(vec![]);
    }
    let text = fs::read_to_string(within(root, "final_paper/main.tex")?)?;
    let re = Regex::new(r"\\includegraphics(?:\[[^\]]*\])?\{([^}]+)\}")?;
    let mut files = vec![];
    for line in text.lines() {
        for m in re.captures_iter(line.split('%').next().unwrap_or("")) {
            let file = format!("final_paper/{}", &m[1]);
            let Some(path) = ["", ".pdf", ".png", ".jpg", ".jpeg", ".svg"]
                .iter()
                .map(|e| format!("{file}{e}"))
                .find(|f| within(root, f).is_ok())
            else {
                bail!("missing figure {file}")
            };
            files.push(path);
        }
    }
    Ok(files)
}
fn prepare(root: &Path, dpi: u32) -> Result<V> {
    let pdf = within(root, "final_paper/paper.pdf")?;
    let hash = sha(&pdf)?;
    let (n, boxes) = info(&pdf)?;
    let render = |path: &Path, index: usize, rel: &str| -> Result<String> {
        let base = root.join(rel);
        run(Command::new("pdftoppm")
            .args([
                "-png",
                "-singlefile",
                "-r",
                &dpi.to_string(),
                "-f",
                &index.to_string(),
                "-l",
                &index.to_string(),
            ])
            .arg(path)
            .arg(&base))?;
        Ok(format!("{rel}.png"))
    };
    let manifest = root.join("visual_audit_manifest.json");
    let folder = format!("visual_audit/{}", uuid::Uuid::new_v4().simple());
    ensure!(
        !root.join("visual_audit").is_symlink(),
        "invalid audit folder"
    );
    fs::create_dir_all(root.join(&folder))?;
    let mut pages = vec![];
    let mut figures = vec![];
    for i in 1..=n {
        let path = render(&pdf, i, &format!("{folder}/page-{i:03}"))?;
        pages.push(json!({"page":i,"render_path":path,"render_sha256":sha(&within(root,&path)?)?,"checks":checks(PAGE),"status":"pending","issues":[]}));
    }
    for (i, file) in inventory(root)?.iter().enumerate() {
        let asset = within(root, file)?;
        let path = if file.to_lowercase().ends_with(".pdf") {
            render(&asset, 1, &format!("{folder}/figure-{i:03}"))?
        } else {
            file.clone()
        };
        figures.push(json!({"figure_id":i+1,"asset_path":file,"asset_sha256":sha(&asset)?,"render_path":path,"render_sha256":sha(&within(root,&path)?)?,"checks":checks(FIGURE),"status":"pending","issues":[]}));
    }
    ensure!(hash == sha(&pdf)?, "document changed");
    let data = json!({"schema_version":"1.1","paper_pdf":"final_paper/paper.pdf","paper_pdf_sha256":hash,"main_tex_sha256":optional_hash(root,"final_paper/main.tex")?,"figure_requests_sha256":optional_hash(root,"figure_requests.json")?,"renderer":{"status":"pass","box_probe_status":"pass","box_probe_note":boxes,"dpi":dpi},"review":{"status":"pending","reviewer":"","reviewed_at":""},"pages":pages,"figures":figures,"unresolved_conflicts":[]});
    if manifest.exists() {
        fs::copy(&manifest, root.join(&folder).join("previous.json"))?;
    }
    save_json(&manifest, &data)?;
    Ok(
        json!({"manifest":manifest,"status":"pending","page_count":pages.len(),"figure_count":figures.len(),"quality_approval":false}),
    )
}
fn validate(root: &Path) -> Result<V> {
    let data = load(&within(root, "visual_audit_manifest.json")?)?;
    let mut issues = Vec::new();
    let pdf = within(root, "final_paper/paper.pdf")?;
    let count = info(&pdf)?.0;
    for (file, key) in [
        ("final_paper/paper.pdf", "paper_pdf_sha256"),
        ("final_paper/main.tex", "main_tex_sha256"),
        ("figure_requests.json", "figure_requests_sha256"),
    ] {
        if data[key] != optional_hash(root, file)? {
            issues.push(format!("{file} changed"));
        }
    }
    let pass = |v: &V| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case("pass"));
    let review = &data["review"];
    if !pass(&review["status"])
        || ["reviewer", "reviewed_at"]
            .iter()
            .any(|k| review[*k].as_str().is_none_or(|x| x.trim().is_empty()))
    {
        issues.push("overall review incomplete".into());
    }
    if !pass(&data["renderer"]["status"]) || !pass(&data["renderer"]["box_probe_status"]) {
        issues.push("renderer or box inspection incomplete".into());
    }
    if data["unresolved_conflicts"] != json!([]) {
        issues.push("unresolved conflicts".into());
    }
    let assets = inventory(root)?;
    let mut seen = std::collections::BTreeSet::new();
    for (key, expected, names) in [("pages", count, PAGE), ("figures", assets.len(), FIGURE)] {
        let rows = data[key]
            .as_array()
            .context("expected pages and figures arrays")?;
        if rows.len() != expected {
            issues.push(format!("{key}: count mismatch"));
        }
        for (i, row) in rows.iter().enumerate() {
            let label = format!("{key} {}", i + 1);
            if !pass(&row["status"]) || row["issues"] != json!([]) {
                issues.push(format!("{label}: outstanding review"));
            }
            for &k in names {
                if !pass(&row["checks"][k]["status"]) {
                    issues.push(format!("{label}: {k} pending"));
                }
            }
            let render = within(root, row["render_path"].as_str().context("missing render")?)?;
            if row["render_sha256"] != sha(&render)? {
                issues.push(format!("{label} changed"));
            }
            if key == "pages" {
                if row["page"] != i + 1 || !seen.insert(render) {
                    issues.push(format!("invalid {label}"));
                }
            } else if let Some(asset) = assets.get(i)
                && (row["asset_path"] != *asset
                    || row["asset_sha256"] != sha(&within(root, asset)?)?)
            {
                issues.push(format!("{label} changed asset"));
            }
        }
    }
    Ok(
        json!({"ok":issues.is_empty(),"page_count":count,"figure_count":assets.len(),"findings":issues}),
    )
}
impl Commands {
    pub fn run(self) -> Result<bool> {
        match self {
            Self::PdfReservedBandProbe {
                pdf,
                report,
                header_mm,
                footer_mm,
                allow_text_regex,
                fail_on_candidates,
            } => {
                ensure!(
                    !report.exists() || report.canonicalize()? != pdf.canonicalize()?,
                    "report aliases input"
                );
                let v = bands(&pdf, header_mm, footer_mm, allow_text_regex)?;
                save_json(&report, &v)?;
                println!("{v}");
                Ok(!fail_on_candidates || v["candidate_count"] == 0)
            }
            Self::VisualReadinessCheck {
                output_dir,
                prepare: make,
                inspect_pdf,
                columns,
                dpi,
                json,
                markdown,
                write,
            } => {
                let v = if let Some(pdf) = inspect_pdf {
                    inspect(&pdf, columns)?
                } else if make {
                    prepare(&output_dir, dpi)?
                } else {
                    validate(&output_dir)?
                };
                let detail = serde_json::to_string_pretty(&v)?;
                let md = format!("# Visual diagnostics\n\n```json\n{detail}\n```\n");
                if write {
                    save(&output_dir.join("visual_readiness_check.md"), &md)?;
                }
                if json {
                    println!("{detail}");
                }
                if markdown || !json {
                    print!("{md}");
                }
                Ok(v["ok"] != false)
            }
        }
    }
}
