//! Source-bound charts and flow diagrams. Never infer observations from prose.
use super::*;
use resvg::usvg;
use std::fmt::Write;
mod panels;

const FONT: &str = "Arial, Liberation Sans, DejaVu Sans, Microsoft YaHei, PingFang SC, sans-serif";

const PALETTE: [&str; 4] = ["#196a85", "#c05428", "#64539d", "#0a7459"];
const INK: &str = "#173044";
const MID: &str = "#435a6e";

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn width(s: &str) -> usize {
    s.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum()
}
fn label(s: &str, limit: usize) -> Result<String> {
    ensure!(
        !s.trim().is_empty() && !s.chars().any(char::is_control) && width(s) <= limit,
        "missing or oversized figure label: {}",
        s.chars().take(48).collect::<String>()
    );
    Ok(s.trim().to_owned())
}
struct Canvas(String);
impl Canvas {
    fn new(physical: f64, height: f64, title: &str) -> Self {
        let mut svg = Self(format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{physical}mm" height="{}mm" viewBox="0 0 960 {height}" font-family="{FONT}"><title>{}</title><rect width="960" height="{height}" fill="white"/>"#,
            height * physical / 960.,
            escape(title)
        ));
        svg.0.push_str(r#"<g id="heading">"#);
        svg.text(30., 47., 28., "start", title, INK);
        svg.0.push_str("</g>");
        svg
    }
    fn text(&mut self, x: f64, y: f64, size: f64, anchor: &str, text: &str, color: &str) {
        let weight = if size >= 24. { 700 } else { 400 };
        write!(self.0,r#"<text x="{x:.2}" y="{y:.2}" text-anchor="{anchor}" font-weight="{weight}" font-size="{size}" fill="{color}">{}</text>"#,escape(text)).unwrap();
    }
    fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, color: &str) {
        write!(
            self.0,
            r#"<rect x="{x:.3}" y="{y:.3}" width="{w:.3}" height="{h:.3}" fill="{color}"/>"#
        )
        .unwrap();
    }
    fn line(&mut self, from: (f64, f64), to: (f64, f64), color: &str, weight: f64) {
        write!(self.0,r#"<path d="M {:.2} {:.2} L {:.2} {:.2}" fill="none" stroke="{color}" stroke-width="{weight}"/>"#,from.0,from.1,to.0,to.1).unwrap();
    }
    fn finish(mut self) -> String {
        self.0.push_str("</svg>");
        self.0
    }
}

struct Table {
    x: String,
    names: Vec<String>,
    groups: Vec<String>,
    values: Vec<Vec<f64>>,
}
impl Table {
    fn load(root: &Path, name: &str, fig: &V) -> Result<Self> {
        let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        ensure!(
            matches!(ext.as_str(), "csv" | "tsv"),
            "expected CSV or TSV source"
        );
        Self::read(&read(root, name, 2 << 20)?, ext == "tsv", fig)
    }
    fn verify(&self, xml: &str, prefix: &str) -> Result<usize> {
        let doc = roxmltree::Document::parse(xml)?;
        let marks = doc
            .descendants()
            .filter_map(|node| Some((node.attribute("data-observation")?, node)))
            .collect::<std::collections::HashMap<_, _>>();
        ensure!(
            marks.len() == self.groups.len() * self.names.len(),
            "missing observations"
        );
        for (i, row) in self.values.iter().enumerate() {
            for (j, value) in row.iter().enumerate() {
                let mark = marks
                    .get(format!("{prefix}{i}:{j}").as_str())
                    .context("missing data mark")?;
                ensure!(
                    mark.attribute("data-value")
                        .and_then(|s| s.parse::<f64>().ok())
                        == Some(*value),
                    "observation mismatch"
                );
                if !prefix.is_empty() {
                    ensure!(
                        mark.attribute("data-x") == Some(self.groups[i].as_str()),
                        "x binding mismatch"
                    );
                }
            }
        }
        Ok(marks.len())
    }

    fn read(bytes: &[u8], tsv: bool, figure: &V) -> Result<Self> {
        let mut reader = csv::ReaderBuilder::new()
            .delimiter(if tsv { b'\t' } else { b',' })
            .trim(csv::Trim::All)
            .from_reader(bytes);
        let headers = reader.headers()?.clone();
        let mut unique = HashSet::new();
        ensure!(
            (2..=128).contains(&headers.len())
                && headers.iter().all(|s| !s.is_empty() && unique.insert(s)),
            "expected distinct column names"
        );
        let column = |s: &str| {
            headers
                .iter()
                .position(|v| v == s)
                .with_context(|| format!("unknown column {s}"))
        };
        let k = if figure.get("x").is_some() {
            column(string(figure, "x")?)?
        } else {
            0
        };
        let x = label(&headers[k], 18)?;
        let ys = if figure.get("y").is_some() {
            strings(figure, "y")?
                .into_iter()
                .map(column)
                .collect::<Result<Vec<_>>>()?
        } else {
            (0..headers.len()).filter(|i| *i != k).collect()
        };
        ensure!(
            (1..=4).contains(&ys.len())
                && !ys.contains(&k)
                && ys.iter().collect::<HashSet<_>>().len() == ys.len(),
            "select 1–4 distinct numeric y columns"
        );
        let limit = match ys.len() {
            1 => 40,
            2 => 26,
            3 => 18,
            _ => 12,
        };
        let names = ys
            .iter()
            .map(|&i| label(&headers[i], limit))
            .collect::<Result<Vec<_>>>()?;
        let mut groups = Vec::new();
        let mut values = Vec::new();
        for line in reader.records() {
            let rec = line?;
            let group = label(&rec[k], 18)?;
            ensure!(
                figure["chart"] == "scatter" || !groups.contains(&group),
                "duplicate group {group}; provide one observation per group and series"
            );
            let mut row = Vec::new();
            for &i in &ys {
                let v = rec[i]
                    .parse::<f64>()
                    .with_context(|| format!("invalid observation in {group}/{}", &headers[i]))?;
                ensure!(
                    v.is_finite() && (v == 0. || (1e-10..=1e12).contains(&v.abs())),
                    "non-finite or out-of-range value in {group}/{}",
                    &headers[i]
                );
                row.push(v);
            }
            groups.push(group);
            values.push(row);
            let limit = if figure["chart"] == "scatter" || figure["chart"] == "line" {
                128
            } else {
                16
            };
            ensure!(
                groups.len() <= limit,
                "at most {limit} groups for this chart; subset or aggregate first"
            );
        }
        ensure!(groups.len() >= 2, "at least two groups required");
        Ok(Self {
            x,
            names,
            groups,
            values,
        })
    }
    fn spec(&self) -> V {
        json!({"x":self.x,"y":self.names,"groups":self.groups,"values":self.values,"aggregation":"none"})
    }
    fn draw(&self, variant: &str, physical: f64, title: &str) -> String {
        let count = self.groups.len();
        let n = self.names.len() as f64;
        let bars = variant == "A";
        let ranked = variant == "C";
        let row = if bars {
            (n * 18. + 23.).max(58.)
        } else if ranked {
            54.
        } else {
            (n * 14. + 18.).max(54.)
        };
        let top = if ranked { 130. } else { 136. };
        let bottom = top + count as f64 * row;
        let mut svg = Canvas::new(physical, bottom + if ranked { 30. } else { 64. }, title);
        let left = if ranked {
            293.
        } else {
            (self
                .groups
                .iter()
                .map(|s| width(s))
                .max()
                .unwrap_or(1)
                .max(width(&self.x)) as f64
                * 12.
                + 55.)
                .clamp(140., 285.)
        };
        let right = if ranked { 932. } else { 893. };
        let cell = (right - left) / n;
        let min = self
            .values
            .iter()
            .flatten()
            .copied()
            .reduce(f64::min)
            .unwrap_or(0.);
        let max = self
            .values
            .iter()
            .flatten()
            .copied()
            .reduce(f64::max)
            .unwrap_or(0.);
        let (lo, hi) = if max == min && max == 0. {
            (-1., 1.)
        } else if bars || ranked || max == min {
            (min.min(0.), max.max(0.))
        } else {
            (min - (max - min) * 0.08, max + (max - min) * 0.08)
        };
        let x = |v: f64| left + (right - left) * (v - lo) / (hi - lo);
        let y = |i: usize| top + (i as f64 + 0.5) * row;
        svg.0.push_str(r#"<g id="axes">"#);
        svg.line((30., 70.), (930., 70.), INK, 1.6);
        svg.text(
            if ranked { 91. } else { 30. },
            109.,
            19.,
            "start",
            &self.x,
            MID,
        );
        if ranked {
            svg.text(30., 109., 18., "start", "#", MID);
        }
        for (j, name) in self.names.iter().enumerate() {
            let cx = left + cell * j as f64;
            svg.rect(cx, 94., 13., 13., PALETTE[j]);
            svg.text(cx + 21., 108., 18., "start", name, INK);
        }
        svg.line((30., 126.), (930., 126.), "#b8c5cf", 1.);
        if !ranked {
            let step = (hi - lo) / 4.;
            let digits = (1. - step.abs().log10().floor()).clamp(0., 8.) as usize;
            for i in 0..=4 {
                let v = lo + i as f64 * step;
                let s = if step < 1e-4 || v.abs() >= 1e6 {
                    format!("{v:.3e}")
                } else {
                    format!("{v:.digits$}")
                };
                svg.line((x(v), top), (x(v), bottom), "#d9e2e8", 1.);
                svg.text(x(v), bottom + 32., 18., "middle", &s, MID);
            }
            if lo <= 0. && hi >= 0. {
                svg.line((x(0.), top), (x(0.), bottom), "#657b8a", 1.8);
            }
        }
        svg.0.push_str("</g>");
        let mut order = (0..count).collect::<Vec<_>>();
        if ranked {
            let j = self.names.len() - 1;
            order.sort_by(|&a, &b| self.values[b][j].total_cmp(&self.values[a][j]));
        }
        for (i, &group) in order.iter().enumerate() {
            let cy = y(i);
            write!(svg.0, r#"<g id="group-{group}">"#).unwrap();
            if ranked {
                if i % 2 == 0 {
                    svg.rect(30., cy - row / 2., 900., row, "#f0f5f8");
                }
                svg.text(35., cy + 6., 18., "start", &(i + 1).to_string(), MID);
            }
            svg.text(
                if ranked { 91. } else { 30. },
                cy + 6.,
                19.,
                "start",
                &self.groups[group],
                INK,
            );
            let points = &self.values[group];
            let offset = |j: usize| (j as f64 - (n - 1.) / 2.) * if bars { 18. } else { 14. };
            if !ranked && !bars && points.len() == 2 {
                svg.line(
                    (x(points[0]), cy + offset(0)),
                    (x(points[1]), cy + offset(1)),
                    "#97aebb",
                    2.5,
                );
            }
            for (j, &v) in points.iter().enumerate() {
                write!(
                    svg.0,
                    r#"<g id="point-{group}-{j}" data-observation="{group}:{j}" data-value="{v}">"#
                )
                .unwrap();
                let color = PALETTE[j];
                if bars {
                    let start = x(0.).min(x(v));
                    svg.rect(start, cy + offset(j) - 7., (x(v) - x(0.)).abs(), 14., color);
                } else if ranked {
                    let cx = left + cell * j as f64;
                    let pos = |val: f64| cx + (cell - 25.) * (val - lo) / (hi - lo);
                    svg.rect(
                        pos(0.).min(pos(v)),
                        cy + 11.,
                        (pos(v) - pos(0.)).abs(),
                        4.,
                        color,
                    );
                    let mut s = v.to_string();
                    if s.len() > 11 {
                        s = format!("{v:.4e}");
                    }
                    svg.text(cx, cy + 3., 19., "start", &s, INK);
                } else {
                    write!(
                        svg.0,
                        r#"<circle cx="{:.3}" cy="{:.3}" r="6.5" fill="{color}"/>"#,
                        x(v),
                        cy + offset(j)
                    )
                    .unwrap();
                }
                svg.0.push_str("</g>");
            }
            svg.0.push_str("</g>");
        }
        svg.finish()
    }
}

fn flow(steps: &[String], variant: &str, physical: f64, title: &str) -> String {
    let rows = if variant == "B" {
        steps.len().div_ceil(2)
    } else {
        steps.len()
    };
    let mut svg = Canvas::new(physical, 100. + rows as f64 * 108., title);
    let position = |i: usize| match variant {
        "A" => (480., 119. + 108. * i as f64, 650.),
        "B" => (
            if i.is_multiple_of(4) || i % 4 == 3 {
                249.
            } else {
                711.
            },
            119. + 108. * (i / 2) as f64,
            394.,
        ),
        _ => (443. + (i % 2) as f64 * 74., 119. + 108. * i as f64, 700.),
    };
    for (i, step) in steps.iter().enumerate() {
        let (cx, cy, w) = position(i);
        let color = PALETTE[i % 4];
        let x = cx - w / 2.;
        write!(
            svg.0,
            r#"<g id="step-{i}" data-observation="{i}" data-value="{}">"#,
            escape(step)
        )
        .unwrap();
        svg.rect(x, cy - 32., w, 64., "#eff4f7");
        svg.rect(x, cy - 32., 6., 64., color);
        svg.text(
            x + 22.,
            cy + 7.,
            20.,
            "start",
            &format!("{:02}", i + 1),
            color,
        );
        svg.text(x + 68., cy + 7., 20., "start", step, INK);
        if i + 1 < steps.len() {
            let (nx, ny, _) = position(i + 1);
            let d = if ny == cy {
                let side = (nx - cx).signum();
                let end = nx - side * (w / 2. + 5.);
                format!(
                    "M {} {cy} H {end} m {} -6 l {} 6 l {} 6",
                    cx + side * w / 2.,
                    -side * 8.,
                    side * 8.,
                    -side * 8.
                )
            } else {
                format!(
                    "M {cx} {} V {} H {nx} V {} m -6 -8 l 6 8 l 6 -8",
                    cy + 32.,
                    cy + 54.,
                    ny - 36.
                )
            };
            write!(svg.0,r#"<path d="{d}" data-connector="true" data-source="step-{i}" data-target="step-{}" stroke="{MID}" stroke-width="2.5" fill="none"/>"#,i+1).unwrap();
        }
        svg.0.push_str("</g>");
    }
    svg.finish()
}

pub(super) fn request_digest(figure: &V) -> String {
    let mut fig = figure.clone();
    if let Some(obj) = fig.as_object_mut() {
        for key in [
            "auto_accept",
            "quality_profile",
            "complexity_gate",
            "reference_guard",
        ] {
            obj.remove(key);
        }
    }
    digest(fig.to_string())
}

pub(super) fn inputs(root: &Path, fig: &V) -> Result<V> {
    let mut hashes = json!({});
    for key in [
        "source_data",
        "data_evidence",
        "reference_assets",
        "candidate_reference_assets",
    ] {
        let paths = strings(fig, key)?;
        ensure!(
            paths.len() <= if key == "source_data" { 8 } else { 4 },
            "too many {key} files"
        );
        for path in paths {
            hashes[path] = json!(digest(read(root, path, 8 << 20)?));
        }
    }
    for path in panels::sources(fig)? {
        if hashes.get(path).is_none() {
            hashes[path] = json!(digest(read(root, path, 2 << 20)?));
        }
    }
    if matches!(fig["decision"].as_str(), Some("improve" | "redesign")) {
        let path = string(fig, "current_figure")?;
        let sha = digest(read(root, path, 32 << 20)?);
        if let Some(declared) = fig.get("current_figure_sha256") {
            ensure!(
                declared
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case(&sha)),
                "current_figure_sha256 mismatch"
            );
        }
        hashes[path] = json!(sha);
    }
    Ok(hashes)
}

enum Content {
    Data(Table),
    Flow(Vec<String>),
    Panels(panels::Composition),
}
impl Content {
    fn load(root: &Path, fig: &V, hashes: &V) -> Result<Self> {
        let count = fig["panels"].as_array().map_or(1, Vec::len);
        ensure!(
            fig.get("panel_count")
                .is_none_or(|n| n == "auto" || n.as_u64() == Some(count as u64)),
            "panel_count does not match panels"
        );
        if let Some(p) = fig["panels"].as_array()
            && (p.len() > 1
                || ["chart", "nodes", "steps", "bbox", "grid"]
                    .iter()
                    .any(|k| p[0].get(k).is_some()))
        {
            return Ok(Self::Panels(panels::Composition::load(root, fig, hashes)?));
        }
        let paths = strings(fig, "source_data")?;
        if fig["figure_kind"] == "data" {
            ensure!(paths.len() == 1, "provide one CSV or TSV source");
            return Ok(Self::Data(Table::load(root, paths[0], fig)?));
        }
        ensure!(
            fig.get("schematic_pipeline")
                .is_none_or(|p| p == "direct_vector"),
            "only direct vector schematics are available"
        );
        let data = match paths.as_slice() {
            [] => fig.clone(),
            [name] if fig.get("steps").is_none() => read_json(root, name)?,
            _ => bail!("provide steps or one JSON steps file"),
        };
        let steps = strings(&data, "steps")?
            .into_iter()
            .map(|s| label(s, 26))
            .collect::<Result<Vec<_>>>()?;
        ensure!(
            (2..=10).contains(&steps.len()),
            "provide 2–10 explicit ordered steps for schematics"
        );
        Ok(Self::Flow(steps))
    }
}

fn export(
    dir: &Path,
    name: &str,
    xml: &str,
    tree: &usvg::Tree,
    image: &resvg::tiny_skia::Pixmap,
) -> Result<[String; 3]> {
    let pdf = svg2pdf::to_pdf(tree, Default::default(), Default::default())
        .map_err(|e| anyhow::anyhow!("PDF conversion failed: {e}"))?;
    ensure!(pdf.starts_with(b"%PDF-"), "invalid PDF");
    let png = image
        .encode_png()
        .map_err(|e| anyhow::anyhow!("PNG conversion failed: {e}"))?;
    let names = ["svg", "pdf", "png"].map(|ext| format!("{name}.{ext}"));
    save(&dir.join(&names[0]), xml)?;
    save(&dir.join(&names[1]), pdf)?;
    save(&dir.join(&names[2]), png)?;
    Ok(names)
}
pub(super) fn generate(
    root: &Path,
    base: &Path,
    fig: &V,
    count: usize,
    opts: &usvg::Options,
) -> Result<()> {
    let hashes = inputs(root, fig)?;
    let content = Content::load(root, fig, &hashes)?;
    let title = label(
        fig["title"]
            .as_str()
            .or_else(|| fig["caption"].as_str().filter(|s| width(s) <= 48))
            .unwrap_or(string(fig, "figure_id")?),
        48,
    )?;
    let size = &fig["final_size_context"];
    let mm = fraction(size, "physical_width_mm", 170., 350.)?;
    let dpi = fraction(size, "render_dpi", 300., 1200.)?;
    ensure!(
        mm >= 50. && dpi >= 72. && dpi.fract() == 0.,
        "invalid final size"
    );
    let mut refs = Vec::new();
    for key in ["reference_assets", "candidate_reference_assets"] {
        for path in strings(fig, key)? {
            refs.push(audit::Visual::reference(&read(root, path, 8 << 20)?, opts)?);
        }
    }
    for (index, &id) in IDS[..count].iter().enumerate() {
        let dir = base.join(id);
        fs::create_dir_all(&dir)?;
        let mut manifest = json!({"panel_count":1,"panels":fig.get("panels").cloned().unwrap_or_else(||json!([{"panel_id":"a","role":"main"}]))});
        let (xml, style, checked, source) = match &content {
            Content::Data(t) => {
                let xml = t.draw(id, mm, &title);
                let checked = t.verify(&xml, "")?;
                (
                    xml,
                    ["grouped-bars", "paired-dots", "ranked-values"][index],
                    checked,
                    t.spec(),
                )
            }
            Content::Flow(steps) => {
                let xml = flow(steps, id, mm, &title);
                let doc = roxmltree::Document::parse(&xml)?;
                let marks = doc
                    .descendants()
                    .filter_map(|node| node.attribute("data-value"))
                    .collect::<Vec<_>>();
                ensure!(marks == *steps, "ordered steps changed");
                (
                    xml,
                    ["linear-flow", "two-column-flow", "staggered-flow"][index],
                    steps.len(),
                    json!({"steps":steps}),
                )
            }
            Content::Panels(batch) => {
                let rendered = batch.render(index, mm, dpi, &title, &dir, opts)?;
                manifest = rendered.manifest;
                (
                    rendered.xml,
                    ["panel-comparison", "panel-distribution", "panel-values"][index],
                    rendered.checked,
                    rendered.source,
                )
            }
        };
        let summary = audit::svg(&xml, true)?;
        let tree = usvg::Tree::from_str(&xml, opts)?;
        let image = audit::render(&tree, (mm * dpi / 25.4).round() as u32)?;
        let mut layout = audit::inspect(&tree, &image, &summary, &refs)?;
        if matches!(content, Content::Panels(_)) {
            panels::annotate(&mut layout, &manifest)?;
        }
        export(&dir, "figure", &xml, &tree, &image)?;
        let binding = json!({"input_sha256":hashes,"marks_checked":checked,"comparison":"exact source values, node text and directed edges","analysis":"none"});
        let spec = json!({"figure_id":fig["figure_id"],"strategy":style,"title":title,"width_mm":mm,"render_dpi":dpi,"source":source,"binding":binding});
        save_json(&dir.join("figure_spec.json"), &spec)?;
        save_json(&dir.join("layout_report.json"), &layout)?;
        save_json(
            &dir.join("authoring_report.json"),
            &json!({"engine":ENGINE,"strategy":style,"status":layout["status"],"svg_audit":summary,"exports":{"svg":"figure.svg","pdf":"figure.pdf","png":"figure.png"},"quality_approval":false}),
        )?;
        save_json(&dir.join("panel_manifest.json"), &manifest)?;
        let mut exports = json!({});
        for name in [
            "figure.svg",
            "figure.pdf",
            "figure.png",
            "figure_spec.json",
            "layout_report.json",
            "authoring_report.json",
            "panel_manifest.json",
        ] {
            exports[name] = json!(crate::sha(&dir.join(name))?);
        }
        let manifest = json!({"engine":ENGINE,"candidate_id":id,"figure_id":fig["figure_id"],"strategy":style,
            "svg":"figure.svg","pdf":"figure.pdf","png":"figure.png","figure_spec":"figure_spec.json","panel_count":manifest["panel_count"],
            "request_sha256":request_digest(fig),"source_sha256":hashes,"exports_sha256":exports,"data_binding":binding,
            "verification":{"scientific_status":"PASS","scientific_scope":"source binding only; claim and interpretation require review","programmatic_status":layout["status"]},
            "reference_similarity":layout["metrics"]["reference_similarity"],"scores":layout["scores"],"quality_approval":false});
        save_json(&dir.join("candidate.json"), &manifest)?;
    }
    ensure!(hashes == inputs(root, fig)?, "source changed while drawing");
    Ok(())
}
