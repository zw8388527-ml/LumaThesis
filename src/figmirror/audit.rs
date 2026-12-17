use super::*;
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg::{self, Tree},
};

pub(super) fn options() -> usvg::Options<'static> {
    let mut opts = usvg::Options::default();
    opts.image_href_resolver.resolve_string = Box::new(|_, _| None);
    opts.image_href_resolver.resolve_data = Box::new(|_, _, _| None);
    let db = opts.fontdb_mut();
    db.load_system_fonts();
    for family in [
        "Arial",
        "Liberation Sans",
        "DejaVu Sans",
        "Noto Sans",
        "Helvetica",
    ] {
        if db
            .faces()
            .any(|face| face.families.iter().any(|(name, _)| name == family))
        {
            db.set_sans_serif_family(family);
            opts.font_family = family.to_owned();
            break;
        }
    }
    opts
}

pub(super) fn svg(xml: &str, require_text: bool) -> Result<V> {
    ensure!(xml.len() <= 2 << 20, "SVG too large");
    let doc = roxmltree::Document::parse(xml)?;
    let root = doc.root_element();
    ensure!(
        root.tag_name().name() == "svg" && root.attribute("viewBox").is_some(),
        "expected an SVG with a viewBox"
    );
    let mut ids = HashSet::new();
    let (mut labels, mut groups, mut named, mut count, mut connectors) = (0, 0, 0, 0, 0);
    for node in doc.descendants().filter(|n| n.is_element()) {
        count += 1;
        ensure!(
            count <= 8000 && node.ancestors().take(65).count() < 65,
            "SVG is too complex"
        );
        let name = node.tag_name().name();
        match name {
            "svg" | "title" | "desc" | "defs" | "line" | "path" | "circle" | "ellipse"
            | "polygon" | "polyline" | "rect" | "tspan" | "marker" | "clipPath"
            | "linearGradient" | "radialGradient" | "stop" => (),
            "g" => {
                groups += 1;
                if node.has_attribute("id") {
                    named += 1;
                }
            }
            "text" => labels += 1,
            _ => bail!("unsupported or unsafe SVG element <{name}>"),
        }
        if let Some(id) = node.attribute("id") {
            ensure!(ids.insert(id), "duplicate SVG id");
        }
        if node.attribute("data-connector") == Some("true") {
            connectors += 1;
        }
        for attr in node.attributes() {
            let key = attr.name().to_ascii_lowercase();
            let value = attr.value().to_ascii_lowercase();
            ensure!(
                !key.starts_with("on")
                    && !matches!(key.as_str(), "href" | "src" | "base")
                    && (!value.contains("url(")
                        || (value.starts_with("url(#")
                            && value.ends_with(')')
                            && value.matches("url(").count() == 1))
                    && !value.contains("@import"),
                "SVG contains an event or external resource"
            );
        }
    }
    ensure!(!require_text || labels != 0, "no editable SVG text");
    Ok(
        json!({"status":"PASS","element_count":count,"text_count":labels,"group_count":groups,"named_group_count":named,"connector_count":connectors,"raster_image_count":0}),
    )
}

pub(super) fn render(tree: &Tree, width: u32) -> Result<Pixmap> {
    let scale = width as f32 / tree.size().width();
    let height = (tree.size().height() * scale).round() as u32;
    ensure!(
        (32..=6000).contains(&width)
            && (16..=6500).contains(&height)
            && width * height <= 14_000_000,
        "render dimensions exceed limits"
    );
    let mut image = Pixmap::new(width, height).context("raster dimensions")?;
    image.fill(resvg::tiny_skia::Color::WHITE);
    resvg::render(
        tree,
        Transform::from_scale(scale, scale),
        &mut image.as_mut(),
    );
    Ok(image)
}

const GRID: usize = 24;
pub(super) struct Visual {
    map: Vec<f64>,
    ink: f64,
    coverage: f64,
    contrast: f64,
    balance: f64,
}

impl Visual {
    // Average optical ink density on a normalized grid, ignoring shared white space.
    fn measure(image: &Pixmap) -> Result<Self> {
        let (w, h) = (image.width() as usize, image.height() as usize);
        let mut map = vec![0.; GRID * GRID];
        let mut visible = 0;
        let mut contrast = 0;
        let (mut sum, mut mx, mut my) = (0., 0., 0.);
        for (i, px) in image.pixels().iter().enumerate() {
            let ink = (f64::from(px.alpha())
                - 0.2126 * f64::from(px.red())
                - 0.7152 * f64::from(px.green())
                - 0.0722 * f64::from(px.blue()))
                / 255.;
            if ink < 0.07 {
                continue;
            }
            visible += 1;
            if ink >= 0.45 {
                contrast += 1;
            }
            let (x, y) = (i % w, i / w);
            map[(y * GRID / h) * GRID + x * GRID / w] += ink;
            sum += ink;
            mx += ink * x as f64;
            my += ink * y as f64;
        }
        ensure!(visible > 10, "blank render");
        let n = (w * h) as f64;
        for v in &mut map {
            *v *= (GRID * GRID) as f64 / n;
        }
        let coverage = map.iter().filter(|v| **v > 0.01).count() as f64 / map.len() as f64;
        let offset = (mx / sum / w as f64 - 0.5).hypot(my / sum / h as f64 - 0.5);
        Ok(Self {
            map,
            ink: visible as f64 / n,
            coverage,
            contrast: contrast as f64 / visible as f64,
            balance: (1. - offset * 2.).max(0.),
        })
    }
    pub(super) fn reference(bytes: &[u8], opts: &usvg::Options) -> Result<Self> {
        let image = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            ensure!(
                bytes.len() > 24 && &bytes[12..16] == b"IHDR",
                "invalid reference PNG"
            );
            let w = u32::from_be_bytes(bytes[16..20].try_into()?);
            let h = u32::from_be_bytes(bytes[20..24].try_into()?);
            ensure!(
                w <= 8192 && h <= 8192 && u64::from(w) * u64::from(h) <= 14_000_000,
                "reference PNG too large"
            );
            Pixmap::decode_png(bytes).map_err(|_| anyhow::anyhow!("invalid reference PNG"))?
        } else {
            let xml = std::str::from_utf8(bytes).context("expected static SVG or PNG reference")?;
            svg(xml, false)?;
            render(&Tree::from_str(xml, opts)?, 720)?
        };
        Self::measure(&image)
    }
    fn similarity(&self, other: &Self) -> f64 {
        let (mut intersection, mut union) = (0., 0.);
        for (a, b) in self.map.iter().zip(&other.map) {
            intersection += a.min(*b);
            union += a.max(*b);
        }
        100. * intersection / union
    }
}

fn labels(group: &usvg::Group, rects: &mut Vec<usvg::Rect>, font: &mut f32) {
    for node in group.children() {
        match node {
            usvg::Node::Group(g) => labels(g, rects, font),
            usvg::Node::Text(t) => {
                rects.push(t.abs_bounding_box());
                for span in t.chunks().iter().flat_map(|chunk| chunk.spans()) {
                    *font =
                        font.min(span.font_size().get() * t.abs_transform().get_scale().1 * 0.75);
                }
            }
            _ => (),
        }
    }
}

pub(super) fn round(x: f64) -> f64 {
    (100. * x).round() / 100.
}

pub(super) fn inspect(
    tree: &Tree,
    image: &Pixmap,
    summary: &V,
    references: &[Visual],
) -> Result<V> {
    let mut bounds = vec![];
    let mut font = f32::MAX;
    labels(tree.root(), &mut bounds, &mut font);
    ensure!(
        !bounds.is_empty() && bounds.len() as u64 == summary["text_count"].as_u64().unwrap_or(0),
        "missing rendered text; check installed fonts"
    );
    let mut overlaps = 0;
    let mut clipped = 0;
    for (i, a) in bounds.iter().enumerate() {
        if a.left() < -0.5
            || a.top() < -0.5
            || a.right() > tree.size().width() + 0.5
            || a.bottom() > tree.size().height() + 0.5
        {
            clipped += 1;
        }
        for b in &bounds[i + 1..] {
            let dx = a.right().min(b.right()) - a.left().max(b.left());
            let dy = a.bottom().min(b.bottom()) - a.top().max(b.top());
            if dx.min(dy) > 1.
                && dx * dy > 0.12 * (a.width() * a.height()).min(b.width() * b.height())
            {
                overlaps += 1;
            }
        }
    }
    let visual = Visual::measure(image)?;
    let similarity = references
        .iter()
        .map(|r| visual.similarity(r))
        .fold(0., f64::max);
    let reference_coverage = references.iter().map(|r| r.coverage).fold(0., f64::max);
    let ratio = (reference_coverage > 0.).then(|| visual.coverage / reference_coverage);
    let mut failures = Vec::new();
    let mut warnings = Vec::new();
    if clipped > 0 {
        failures.push("text outside canvas");
    }
    if overlaps > 0 {
        failures.push("overlapping text labels");
    }
    if font < 5.0 {
        failures.push("text below 5 pt");
    } else if font < 7. {
        warnings.push("small labels (< 7 pt) at final size");
    }
    if references.is_empty() {
        warnings.push("no reference supplied; both reference dimensions use 50/100");
    }
    if !(0.002..0.8).contains(&visual.ink) {
        failures.push("insufficient or excessive ink");
    }
    let layout =
        (100. - 25. * clipped as f64 - 15. * overlaps as f64 - (8. - f64::from(font)).max(0.) * 5.)
            .max(0.);
    let coverage = (visual.coverage / 0.45).min(1.);
    let scores = json!({
        "scientific_integrity":100,
        "legibility":round(layout.min(100.*(f64::from(font)/9.).min(1.))),
        "editability":if summary["group_count"]==summary["named_group_count"]{100}else{75},
        "composition":round(layout.min(65.*visual.balance+35.*coverage)),
        "aesthetics":round(60.*visual.contrast+40.*visual.balance),
        "reference_learning":if references.is_empty(){50.}else{round((100.-(similarity-45.).abs()).max(0.))},
        "reference_complexity":round(ratio.map_or(50.,|r|100.*r.min(1.))),
        "consistency":if overlaps+clipped==0 {100}else{50}
    });
    Ok(
        json!({"status":if failures.is_empty(){"PASS"}else{"FAIL"},"warnings":warnings,"failures":failures,"scores":scores,
        "metrics":{"computed_layout_score":round(layout),"min_text_pt":round(f64::from(font)),"overlaps":overlaps,"outside_canvas":clipped,
        "ink_percent":round(visual.ink*100.),"dark_ink_percent":round(visual.contrast*100.),"optical_balance":round(visual.balance*100.),
        "occupied_grid_percent":round(visual.coverage*100.),"reference_similarity":round(similarity),"reference_complexity_ratio":ratio,
        "width_px":image.width(),"height_px":image.height(),"reference_count":references.len()}}),
    )
}
