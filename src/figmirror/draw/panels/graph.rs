//! Small directed graphs. Position nodes by DAG depth or explicit local boxes.
use super::*;
type Pt = (f64, f64);
struct Node {
    id: String,
    text: String,
    shape: String,
    bbox: Option<V>,
}
struct Edge {
    from: usize,
    to: usize,
    via: Vec<[f64; 2]>,
}
pub(super) struct Diagram {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    raw: V,
}

fn center(b: Box2d) -> Pt {
    (b.x + b.w / 2., b.y + b.h / 2.)
}

// Intersect the center ray with each actual shape, not a shared bounding rectangle.
fn port(b: Box2d, shape: &str, towards: Pt) -> Result<Pt> {
    let (cx, cy) = center(b);
    let (dx, dy) = (towards.0 - cx, towards.1 - cy);
    let (rx, ry) = (dx.abs() * 2. / b.w, dy.abs() * 2. / b.h);
    let t = match shape {
        "ellipse" => rx.hypot(ry),
        "diamond" => rx + ry,
        _ => rx.max(ry),
    };
    ensure!(t > 1., "edge bend must be outside its endpoint");
    Ok((cx + dx / t, cy + dy / t))
}

// Clip a segment against a rectangle for route-obstacle intersection tests.
fn hits(a: Pt, b: Pt, r: Box2d) -> bool {
    let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
    for (x, dx, start, end) in [
        (a.0, b.0 - a.0, r.x, r.x + r.w),
        (a.1, b.1 - a.1, r.y, r.y + r.h),
    ] {
        if dx.abs() < 1e-9 {
            if x < start || x > end {
                return false;
            }
        } else {
            let (u, v) = ((start - x) / dx, (end - x) / dx);
            lo = lo.max(u.min(v));
            hi = hi.min(u.max(v));
        }
    }
    lo <= hi
}

impl Diagram {
    pub(super) fn load(raw: &V) -> Result<Self> {
        if raw.get("steps").is_some() {
            ensure!(
                raw.get("nodes").is_none() && raw.get("edges").is_none(),
                "steps cannot override a graph"
            );
            let labels = strings(raw, "steps")?;
            ensure!(
                (2..=12).contains(&labels.len()),
                "expected 2–12 graph steps"
            );
            let nodes = labels
                .iter()
                .enumerate()
                .map(|(i, s)| json!({"id":format!("s{i}"),"label":s}))
                .collect::<Vec<_>>();
            let edges = (1..labels.len())
                .map(|i| json!({"source":format!("s{}",i-1),"target":format!("s{i}")}))
                .collect::<Vec<_>>();
            return Self::load(&json!({"nodes":nodes,"edges":edges}));
        }
        let rows = raw["nodes"].as_array().context("missing schematic nodes")?;
        ensure!((2..=24).contains(&rows.len()), "expected 2–24 nodes");
        let mut nodes = vec![];
        let mut ids = HashSet::new();
        for node in rows {
            let id = string(node, "id")?;
            identifier(id)?;
            ensure!(ids.insert(id), "duplicate node");
            let text = label(string(node, "label")?, 42)?;
            let shape = node["shape"].as_str().unwrap_or("rect");
            ensure!(
                matches!(shape, "rect" | "ellipse" | "diamond"),
                "unsupported node shape"
            );
            nodes.push(Node {
                id: id.into(),
                text,
                shape: shape.into(),
                bbox: node.get("bbox").cloned(),
            });
        }
        ensure!(
            nodes
                .iter()
                .all(|n| n.bbox.is_some() == nodes[0].bbox.is_some()),
            "supply all node bounding boxes or none"
        );
        let raw_edges = raw["edges"].as_array().context("missing graph edges")?;
        ensure!(
            (1..=48).contains(&raw_edges.len()),
            "expected 1–48 directed edges"
        );
        let mut pairs = HashSet::new();
        let mut edges = vec![];
        for edge in raw_edges {
            let lookup = |key: &str| -> Result<usize> {
                let id = string(edge, key)?;
                nodes
                    .iter()
                    .position(|node| node.id == id)
                    .with_context(|| format!("unknown edge endpoint {id}"))
            };
            let (from, to) = (lookup("source")?, lookup("target")?);
            ensure!(
                from != to && pairs.insert((from, to)),
                "duplicate or self-referencing edge"
            );
            let via: Vec<[f64; 2]> = match edge.get("via") {
                Some(v) => serde_json::from_value(v.clone())?,
                None => vec![],
            };
            ensure!(
                via.len() <= 8 && via.iter().flatten().all(|v| (0.0..=1.0).contains(v)),
                "invalid edge bend"
            );
            edges.push(Edge { from, to, via });
        }
        ensure!(
            !raw.get("direction").is_some_and(|v| v != "LR" && v != "TB"),
            "direction must be LR or TB"
        );
        Ok(Self {
            nodes,
            edges,
            raw: raw.clone(),
        })
    }

    fn boxes(&self, area: Box2d) -> Result<Vec<Box2d>> {
        let mut boxes = Vec::new();
        if self.nodes[0].bbox.is_some() {
            for node in &self.nodes {
                boxes.push(Box2d::normalize(node.bbox.as_ref().context("bbox")?, area)?);
            }
        } else {
            let mut depth = vec![0; self.nodes.len()];
            for round in 0..self.nodes.len() {
                let mut changed = false;
                for e in &self.edges {
                    if depth[e.to] <= depth[e.from] {
                        depth[e.to] = depth[e.from] + 1;
                        changed = true;
                    }
                }
                if !changed {
                    break;
                }
                ensure!(
                    round + 1 < self.nodes.len(),
                    "cycles require explicit node positions"
                );
            }
            let vertical = self.raw["direction"] == "TB"
                || (self.raw.get("direction").is_none() && area.h > area.w);
            let levels = depth.iter().copied().max().unwrap_or(0) + 1;
            for (i, &rank) in depth.iter().enumerate() {
                let within = depth[..i].iter().filter(|d| **d == rank).count();
                let peers = depth.iter().filter(|d| **d == rank).count();
                let (cols, rows, col, row) = if vertical {
                    (peers, levels, within, rank)
                } else {
                    (levels, peers, rank, within)
                };
                let (cw, ch) = (area.w / cols as f64, area.h / rows as f64);
                let w = cw * if vertical { 0.88 } else { 0.76 };
                let h = (ch * if vertical { 0.68 } else { 0.77 }).min(68.);
                boxes.push(Box2d {
                    x: area.x + (col as f64 + 0.5) * cw - w / 2.,
                    y: area.y + (row as f64 + 0.5) * ch - h / 2.,
                    w,
                    h,
                });
            }
        }
        for (i, b) in boxes.iter().enumerate() {
            ensure!(
                b.w >= 35. && b.h >= 25.,
                "node {} too small",
                self.nodes[i].id
            );
            ensure!(
                !boxes[..i].iter().any(|other| b.overlaps(*other)),
                "overlapping schematic nodes"
            );
        }
        Ok(boxes)
    }

    fn route(&self, e: &Edge, boxes: &[Box2d], area: Box2d) -> Result<Vec<Pt>> {
        let (a, b) = (boxes[e.from], boxes[e.to]);
        let (src, dst) = (center(a), center(b));
        let mut attempts = vec![
            e.via
                .iter()
                .map(|v| (area.x + area.w * v[0], area.y + area.h * v[1]))
                .collect::<Vec<Pt>>(),
        ];
        if e.via.is_empty() {
            for y in [area.y, area.y + area.h] {
                attempts.push(vec![(src.0, y), (dst.0, y)]);
            }
            for x in [area.x, area.x + area.w] {
                attempts.push(vec![(x, src.1), (x, dst.1)]);
            }
        }
        for via in attempts {
            let start = port(
                a,
                &self.nodes[e.from].shape,
                via.first().copied().unwrap_or(dst),
            )?;
            let end = port(
                b,
                &self.nodes[e.to].shape,
                via.last().copied().unwrap_or(src),
            )?;
            let mut points = vec![start];
            points.extend(via);
            points.push(end);
            if points.windows(2).enumerate().any(|(k, seg)| {
                let (p, q) = (seg[0], seg[1]);
                (p.0 - q.0).hypot(p.1 - q.1) < if k + 2 == points.len() { 10. } else { 1. }
                    || boxes.iter().enumerate().any(|(i, r)| {
                        !(i == e.from && k == 0 || i == e.to && k + 2 == points.len())
                            && hits(p, q, *r)
                    })
            }) {
                continue;
            }
            return Ok(points);
        }
        bail!(
            "edge {} → {} crosses a node or lacks arrowhead space; adjust bbox or via",
            self.nodes[e.from].id,
            self.nodes[e.to].id
        )
    }

    pub(super) fn draw(&self, layer: &mut Layer<'_>) -> Result<V> {
        let area = Box2d {
            x: 11.,
            y: 52.,
            w: layer.w - 22.,
            h: layer.h - 64.,
        };
        let boxes = self.boxes(area)?;
        let id = layer.id;
        let mut flat = vec![];
        for (i, e) in self.edges.iter().enumerate() {
            let points = self.route(e, &boxes, area)?;
            let (prev, end) = (points[points.len() - 2], points[points.len() - 1]);
            let angle = (end.1 - prev.1).atan2(end.0 - prev.0);
            let (u, v) = (angle.cos(), angle.sin());
            let mut d = format!("M {:.3} {:.3}", points[0].0, points[0].1);
            for p in &points[1..] {
                write!(d, " L {:.3} {:.3}", p.0, p.1).unwrap();
            }
            let (from, to) = (&self.nodes[e.from].id, &self.nodes[e.to].id);
            write!(layer.svg.0,r#"<path id="p-{id}-edge-{i}" data-connector="true" data-source="p-{id}-node-{from}" data-target="p-{id}-node-{to}" d="{d}" fill="none" stroke="{MID}" stroke-width="1.9"/><path d="M {} {} l {} {} l {} {} Z" fill="{MID}"/>"#,end.0,end.1,-9.*u-4.5*v,-9.*v+4.5*u,9.*v,-9.*u).unwrap();
            flat.push(json!({"source":from,"target":to,"points":points}));
        }
        for (i, node) in self.nodes.iter().enumerate() {
            let Box2d { x, y, w, h } = boxes[i];
            let (cx, cy) = center(boxes[i]);
            let color = layer
                .series
                .iter()
                .position(|s| s.eq_ignore_ascii_case(&node.text))
                .map_or(MID, |k| layer.colors[k % 4]);
            write!(layer.svg.0,r#"<g id="p-{id}-node-{}" data-observation="{id}:{}" data-value="{}" fill="{color}" fill-opacity="0.10" stroke="{color}" stroke-width="1.7">"#,node.id,node.id,escape(&node.text)).unwrap();
            match node.shape.as_str() {
                "ellipse" => write!(
                    layer.svg.0,
                    r#"<ellipse cx="{cx}" cy="{cy}" rx="{}" ry="{}"/>"#,
                    w / 2.,
                    h / 2.
                )
                .unwrap(),
                "diamond" => write!(
                    layer.svg.0,
                    r#"<path d="M {cx} {y} L {} {cy} L {cx} {} L {x} {cy} Z"/>"#,
                    x + w,
                    y + h
                )
                .unwrap(),
                _ => write!(
                    layer.svg.0,
                    r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{}"/>"#,
                    if layer.index == 1 { 11 } else { 4 }
                )
                .unwrap(),
            }
            layer.svg.0.push_str("</g>");
            let ratio = if node.shape == "diamond" { 0.60 } else { 0.86 };
            let font = (w * ratio / (width(&node.text) as f64 * 0.58)).min(17.);
            ensure!(font >= 11., "node {} text exceeds available space", node.id);
            layer
                .svg
                .text(cx, cy + font * 0.32, font, "middle", &node.text, INK);
        }
        Ok(
            json!({"graph":self.raw,"node_boxes":boxes.iter().map(|b|b.bbox()).collect::<Vec<_>>(),"routes":flat}),
        )
    }
    pub(super) fn verify(&self, xml: &str, id: &str) -> Result<usize> {
        let doc = roxmltree::Document::parse(xml)?;
        for node in &self.nodes {
            let key = format!("{id}:{}", node.id);
            ensure!(
                doc.descendants()
                    .any(|v| v.attribute("data-observation") == Some(key.as_str())
                        && v.attribute("data-value") == Some(&node.text)),
                "node binding mismatch"
            );
        }
        for edge in &self.edges {
            let from = format!("p-{id}-node-{}", self.nodes[edge.from].id);
            let to = format!("p-{id}-node-{}", self.nodes[edge.to].id);
            ensure!(
                doc.descendants()
                    .any(|v| v.attribute("data-source") == Some(&from)
                        && v.attribute("data-target") == Some(&to)),
                "edge binding mismatch"
            );
        }
        Ok(self.nodes.len() + self.edges.len())
    }
}
