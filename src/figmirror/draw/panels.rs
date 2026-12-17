//! Mixed vector panels. Coordinates below are local SVG units on a 960-wide page.
use super::*;
mod chart;
mod graph;
mod layout;

#[derive(Clone, Copy, Debug)]
struct Box2d {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}
impl Box2d {
    fn normalize(raw: &V, parent: Self) -> Result<Self> {
        let b: [f64; 4] =
            serde_json::from_value(raw.clone()).context("bbox must contain x, y, width, height")?;
        let [x, y, w, h] = b;
        ensure!(
            x >= 0. && y >= 0. && w > 0. && h > 0. && x + w <= 1.000001 && y + h <= 1.000001,
            "bbox outside normalized frame"
        );
        Ok(Self {
            x: parent.x + x * parent.w,
            y: parent.y + y * parent.h,
            w: w * parent.w,
            h: h * parent.h,
        })
    }
    fn overlaps(self, o: Self) -> bool {
        self.x < o.x + o.w - 0.001
            && o.x < self.x + self.w - 0.001
            && self.y < o.y + o.h - 0.001
            && o.y < self.y + self.h - 0.001
    }
    fn bbox(self) -> [f64; 4] {
        [self.x, self.y, self.w, self.h].map(audit::round)
    }
}

fn identifier(raw: &str) -> Result<()> {
    files::relative_path(raw)?;
    ensure!(
        raw.len() <= 48
            && raw
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            && raw
                .bytes()
                .all(|v| v.is_ascii_alphanumeric() || b"._-".contains(&v)),
        "invalid panel or node id"
    );
    Ok(())
}

const COLORS: [[&str; 4]; 3] = [
    PALETTE,
    ["#514890", "#00816b", "#b14e21", "#426582"],
    ["#174f64", "#a33d69", "#916000", "#226954"],
];
enum Body {
    Graph(graph::Diagram),
    Data(Table),
}
struct Panel {
    id: String,
    letter: String,
    title: String,
    kind: String,
    body: Body,
    binding: V,
    request: V,
}
pub(super) struct Composition {
    items: Vec<Panel>,
    frames: layout::Layout,
}
pub(super) struct Rendered {
    pub xml: String,
    pub manifest: V,
    pub source: V,
    pub checked: usize,
}

pub(super) fn sources(fig: &V) -> Result<Vec<&str>> {
    let mut result = Vec::new();
    if let Some(panels) = fig.get("panels") {
        let list = panels.as_array().context("panels must be an array")?;
        ensure!((1..=8).contains(&list.len()), "expected 1–8 panels");
        for item in list {
            let paths = strings(item, "source_data")?;
            ensure!(paths.len() <= 1, "provide one input per panel");
            result.extend(paths);
        }
    }
    Ok(result)
}

impl Composition {
    pub(super) fn load(root: &Path, fig: &V, hashes: &V) -> Result<Self> {
        let list = fig["panels"].as_array().context("missing panels")?;
        let mut items = vec![];
        let mut ids = HashSet::new();
        let mut letters = HashSet::new();
        let mut used = HashSet::new();
        let parent = strings(fig, "source_data")?;
        let mut has_data = false;
        for (i, item) in list.iter().enumerate() {
            let id = string(item, "panel_id")?;
            identifier(id)?;
            ensure!(ids.insert(id.to_ascii_lowercase()), "duplicate panel ID");
            let letter = if let Some(value) = item.get("label") {
                label(value.as_str().context("invalid panel label")?, 5)?
            } else {
                char::from(b'a' + i as u8).to_string()
            };
            ensure!(
                letters.insert(letter.to_lowercase()),
                "duplicate panel label"
            );
            let title = label(item["title"].as_str().unwrap_or(id), 48)?;
            let chart = match item.get("chart") {
                Some(v) => v.as_str().context("invalid panel chart")?,
                None if item.get("nodes").is_some()
                    || item.get("steps").is_some()
                    || item["figure_kind"] == "schematic" =>
                {
                    "schematic"
                }
                None => "auto",
            };
            let mut paths = strings(item, "source_data")?;
            let inline = item.get("nodes").is_some() || item.get("steps").is_some();
            if paths.is_empty() && !inline && parent.len() == 1 {
                paths = parent.clone();
            }
            let binding = if let Some(path) = paths.first() {
                used.insert(*path);
                json!({"file":path,"sha256":hashes[path]})
            } else {
                json!({"inline_sha256":digest(item.to_string())})
            };
            let body = if chart == "schematic" {
                ensure!(
                    fig.get("schematic_pipeline")
                        .is_none_or(|v| v == "direct_vector"),
                    "only direct-vector panels are supported"
                );
                let graph = match paths.as_slice() {
                    [] if inline => item.clone(),
                    [path] if !inline => read_json(root, path)?,
                    _ => bail!("panel {id}: specify nodes and edges, steps, or one JSON source"),
                };
                Body::Graph(graph::Diagram::load(&graph).with_context(|| format!("panel {id}"))?)
            } else {
                ensure!(
                    matches!(
                        chart,
                        "auto" | "bar" | "dot" | "scatter" | "line" | "heatmap"
                    ) && !inline,
                    "invalid chart or mixed data and graph inputs for {id}"
                );
                ensure!(paths.len() == 1, "panel {id} requires one table");
                let mut local = item.clone();
                for key in ["x", "y"] {
                    if local.get(key).is_none()
                        && let Some(value) = fig.get(key)
                    {
                        local[key] = value.clone();
                    }
                }
                has_data = true;
                Body::Data(
                    Table::load(root, paths[0], &local).with_context(|| format!("panel {id}"))?,
                )
            };
            items.push(Panel {
                id: id.into(),
                letter,
                title,
                kind: chart.into(),
                body,
                binding,
                request: item.clone(),
            });
        }
        ensure!(
            has_data || fig["figure_kind"] != "data",
            "data figure has no data panel"
        );
        ensure!(
            parent.iter().all(|path| used.contains(path)),
            "unused source_data: bind each input explicitly to a panel"
        );
        let frames = layout::Layout::load(fig, list)?;
        Ok(Self { items, frames })
    }

    pub(super) fn render(
        &self,
        index: usize,
        mm: f64,
        dpi: f64,
        title: &str,
        dir: &Path,
        options: &usvg::Options,
    ) -> Result<Rendered> {
        let mut canvas = Canvas::new(mm, self.frames.height, title);
        let mut manifest = vec![];
        let mut specs = vec![];
        let mut checked = 0;
        let output = dir.join("panels");
        fs::create_dir(&output)?;
        let mut series: Vec<&str> = Vec::new();
        for panel in &self.items {
            if let Body::Data(table) = &panel.body {
                for name in &table.names {
                    if !series.iter().any(|s| s.eq_ignore_ascii_case(name)) {
                        series.push(name);
                    }
                }
            }
        }
        for (panel, frame) in self.items.iter().zip(&self.frames.positions) {
            let id = &panel.id;
            let w = frame.w;
            let h = frame.h;
            let colors = COLORS[index];
            let mut svg = Canvas(String::new());
            write!(
                svg.0,
                r#"<g id="panel-{id}" data-figmirror-panel-id="{id}">"#
            )
            .unwrap();
            svg.rect(0., 0., w, h, if index == 1 { "#f6f9fb" } else { "#ffffff" });
            if index == 2 {
                svg.rect(0., 0., w, 3., colors[0]);
            } else {
                svg.line((0., 0.8), (w, 0.8), "#b6c5ce", 1.4);
            }
            svg.text(
                10.,
                32.,
                23.,
                "start",
                &format!("({})", panel.letter),
                colors[0],
            );
            let tx = 36. + width(&panel.letter) as f64 * 13.;
            svg.text(tx, 32., 21., "start", &panel.title, INK);
            let mut kind = panel.kind.as_str();
            if kind == "auto" {
                kind = ["bar", "dot", "heatmap"][index];
            }
            let mut layer = Layer {
                svg,
                id,
                w,
                h,
                colors,
                series: &series,
                symbols: [0, 1, 2, 3],
                index,
            };
            let source = match &panel.body {
                Body::Data(t) => {
                    if kind != "heatmap" {
                        let mut used = HashSet::new();
                        for (j, name) in t.names.iter().enumerate() {
                            let mut k = series
                                .iter()
                                .position(|s| s.eq_ignore_ascii_case(name))
                                .context("unknown series")?
                                % 4;
                            while !used.insert(k) {
                                k = (k + 1) % 4;
                            }
                            layer.colors[j] = colors[k];
                            layer.symbols[j] = k;
                        }
                    }
                    layer.plot(t, kind)?;
                    t.spec()
                }
                Body::Graph(g) => g.draw(&mut layer)?,
            };
            let mut svg = layer.svg;
            svg.0.push_str("</g>");
            let local = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}mm" height="{}mm" viewBox="0 0 {w} {h}" font-family="{FONT}" data-figmirror-panel-id="{id}"><title>{}</title>{}</svg>"#,
                mm * w / 960.,
                mm * h / 960.,
                escape(&panel.title),
                svg.0
            );
            let summary = audit::svg(&local, true)?;
            let marks = match &panel.body {
                Body::Data(t) => t.verify(&local, &format!("{id}:"))?,
                Body::Graph(g) => g.verify(&local, id)?,
            };
            checked += marks;
            let tree = usvg::Tree::from_str(&local, options)?;
            let image = audit::render(&tree, (mm * w / 960. * dpi / 25.4).round() as u32)?;
            let layout = audit::inspect(&tree, &image, &summary, &[])?;
            let names = export(&output, id, &local, &tree, &image)?;
            let mut hashes = json!({});
            for name in &names {
                hashes[name] = json!(crate::sha(&output.join(name))?);
            }
            write!(
                canvas.0,
                r#"<g id="frame-{id}" transform="translate({} {})">{}</g>"#,
                frame.x, frame.y, svg.0
            )
            .unwrap();
            manifest.push(json!({"panel_id":id,"label":panel.letter,"title":panel.title,"chart":kind,
                "bbox":frame.bbox(),"marks_checked":marks,"binding":panel.binding,"status":layout["status"],
                "metrics":layout["metrics"],"failures":layout["failures"],"exports":{"svg":format!("panels/{id}.svg"),"png":format!("panels/{id}.png"),"pdf":format!("panels/{id}.pdf")},"sha256":hashes}));
            specs.push(json!({"panel_id":id,"request":panel.request,"source":source,"chart":kind,"bbox":frame.bbox()}));
        }
        Ok(Rendered {
            xml: canvas.finish(),
            checked,
            manifest: json!({"schema_version":"0.2","layout":self.frames.mode,
            "viewBox":[0,0,960,self.frames.height],"panel_count":manifest.len(),"panels":manifest}),
            source: json!({"panels":specs}),
        })
    }
}

struct Layer<'a> {
    svg: Canvas,
    id: &'a str,
    w: f64,
    h: f64,
    colors: [&'static str; 4],
    series: &'a [&'a str],
    symbols: [usize; 4],
    index: usize,
}

pub(super) fn annotate(report: &mut V, manifest: &V) -> Result<()> {
    let panels = manifest["panels"].as_array().context("panel QA missing")?;
    let mut bad = 0;
    for panel in panels {
        if panel["status"] != "PASS" {
            bad += 1;
            report["failures"]
                .as_array_mut()
                .context("invalid layout")?
                .push(json!(format!(
                    "panel {}: {}",
                    panel["panel_id"], panel["failures"]
                )));
        }
    }
    report["metrics"]["panel_count"] = json!(panels.len());
    report["metrics"]["failed_panels"] = json!(bad);
    if bad != 0 {
        report["status"] = json!("FAIL");
        report["scores"]["consistency"] = json!(0);
    }
    Ok(())
}
