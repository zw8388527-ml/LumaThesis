//! Static SVG inspection. Ignore all external resources and never run producers.
use super::{pretty, write};
use anyhow::{Result, ensure};
use serde::Serialize;
use serde_json::json;
use std::{fs, path::PathBuf};
use svg2pdf::usvg::{Group, Node, Options, Rect, Tree};

/// CSS pixels to typographic points.
const PT: f32 = 72. / 96.;

pub(super) fn options() -> Options<'static> {
    let mut options = Options::default();
    options.image_href_resolver.resolve_string = Box::new(|_, _| None);
    let db = options.fontdb_mut();
    db.load_system_fonts();
    for name in [
        "Arial",
        "Liberation Sans",
        "DejaVu Sans",
        "Noto Sans",
        "Helvetica",
    ] {
        if db
            .faces()
            .any(|face| face.families.iter().any(|(family, _)| family == name))
        {
            db.set_sans_serif_family(name);
            options.font_family = name.to_owned();
            break;
        }
    }
    options
}

#[derive(clap::Args)]
pub struct Probe {
    /// Static SVG containing live text rather than outlines.
    #[arg(long)]
    svg: PathBuf,
    /// Full JSON report, including overlap candidates.
    #[arg(long)]
    report: PathBuf,
}

#[derive(Serialize)]
struct Label {
    text: String,
    bounds_pt: [f32; 4],
    font_pt: f32,
    #[serde(skip)]
    owner: String,
    #[serde(skip)]
    clipped: bool,
}

fn bounds(r: Rect) -> [f32; 4] {
    [r.left(), r.top(), r.right(), r.bottom()].map(|v| (v * PT * 100.).round() / 100.)
}

fn outside(rect: [f32; 4], frame: [f32; 4]) -> bool {
    rect[0] < frame[0] - PT
        || rect[1] < frame[1] - PT
        || rect[2] > frame[2] + PT
        || rect[3] > frame[3] + PT
}

fn collect(group: &Group, labels: &mut Vec<Label>, clips: &mut Vec<[f32; 4]>) {
    if group.opacity().get() == 0. {
        return;
    }
    let old_len = clips.len();
    if let Some(clip) = group.clip_path() {
        let t = group.abs_transform().pre_concat(clip.transform());
        if let Some(frame) = clip.root().bounding_box().transform(t) {
            clips.push(bounds(frame));
        }
    }
    for child in group.children() {
        match child {
            Node::Group(g) => collect(g, labels, clips),
            Node::Text(t) => {
                let minimum = t
                    .chunks()
                    .iter()
                    .flat_map(|c| c.spans())
                    .filter(|s| s.is_visible())
                    .map(|s| s.font_size().get())
                    .reduce(f32::min);
                let Some(font) = minimum else { continue };
                let text = t.chunks().iter().map(|c| c.text()).collect::<String>();
                let text = text.trim();
                let b = t.abs_bounding_box();
                if text.is_empty() || b.width() <= 0. || b.height() <= 0. {
                    continue;
                }
                let rect = bounds(b);
                let font_pt = font * t.abs_transform().get_scale().1 * PT;
                labels.push(Label {
                    text: text.chars().take(100).collect(),
                    bounds_pt: rect,
                    font_pt: (font_pt * 100.).round() / 100.,
                    owner: group.id().to_owned(),
                    clipped: clips.iter().any(|clip| outside(rect, *clip)),
                });
            }
            _ => {}
        }
    }
    clips.truncate(old_len);
}

fn overlap(a: &Label, b: &Label) -> Option<f32> {
    let p = a.bounds_pt;
    let q = b.bounds_pt;
    if a.text == b.text && p == q {
        return None;
    }
    let dx = p[2].min(q[2]) - p[0].max(q[0]);
    let dy = p[3].min(q[3]) - p[1].max(q[1]);
    if dx.min(dy) <= 1.0 {
        return None;
    }
    let area = |r: [f32; 4]| (r[2] - r[0]) * (r[3] - r[1]);
    let fraction = dx * dy / area(p).min(area(q));
    (fraction > 0.15).then_some((fraction * 1000.).round() / 1000.)
}

impl Probe {
    pub fn run(self) -> Result<bool> {
        let path = self.svg.canonicalize()?;
        ensure!(
            self.report.canonicalize().ok().as_ref() != Some(&path),
            "report would overwrite the input SVG"
        );
        let tree = Tree::from_data(&fs::read(&path)?, &options())?;
        let mut labels = vec![];
        collect(tree.root(), &mut labels, &mut vec![]);
        let (w, h) = (tree.size().width(), tree.size().height());
        let frame = [0., 0., w * PT, h * PT];
        let outside = labels
            .iter()
            .filter(|o| outside(o.bounds_pt, frame))
            .collect::<Vec<_>>();
        let clipped = labels.iter().filter(|o| o.clipped).collect::<Vec<_>>();
        let mut overlaps = vec![];
        // Sweep in x so columns with disjoint bounds never need pairwise checks.
        let mut ordered = labels.iter().collect::<Vec<_>>();
        ordered.sort_by(|a, b| a.bounds_pt[0].total_cmp(&b.bounds_pt[0]));
        for (i, a) in ordered.iter().enumerate() {
            for b in &ordered[i + 1..] {
                if b.bounds_pt[0] >= a.bounds_pt[2] {
                    break;
                }
                if let Some(fraction) = overlap(a, b) {
                    overlaps.push(json!({"first":a.text,"second":b.text,"smaller_box_fraction":fraction,"different_groups":a.owner!=b.owner}));
                }
            }
        }
        let mm = |px: f32| (px * 25.4 / 96. * 1000.).round() / 1000.;
        let figure = json!({"width_mm":mm(w),"height_mm":mm(h),"text_count":labels.len(),
            "min_text_pt":labels.iter().map(|o|o.font_pt).reduce(f32::min),
            "outside_canvas":outside,"clip_candidates":clipped,"overlap_candidates":overlaps,"labels":labels,
            "coordinate_system":"top left origin, points, 96 CSS pixels per inch",
            "limitations":"Static SVG text with available system fonts only. Outlined labels, nested images, scatter offsets, occlusion and scientific correctness are not checked. Rotations and nonrectangular clips can affect bounding-box estimates. Inspect the rendered figure separately."});
        let report = json!({"schema":"figure-layout-probe/1","mode":"static-svg","svg":path,"producer_error":null,"quality_approval":false,"figures":[figure]});
        write(&self.report, pretty(&report)?)?;
        println!(
            "{}",
            json!({"figures":[{"outside_count":outside.len(),"outside_examples":&outside[..outside.len().min(4)],"overlap_count":overlaps.len(),"overlap_examples":&overlaps[..overlaps.len().min(4)],"clip_count":clipped.len(),"text_count":labels.len()}],"full_report":self.report,"quality_approval":false})
        );
        Ok(true)
    }
}
