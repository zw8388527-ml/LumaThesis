use super::*;

pub(super) struct Layout {
    pub mode: String,
    pub height: f64,
    pub positions: Vec<Box2d>,
}

fn weights(value: &V, default: usize) -> Result<Vec<f64>> {
    if value.is_null() {
        return Ok(vec![1.; default]);
    }
    if let Some(n) = value.as_u64() {
        ensure!((1..=12).contains(&n), "expected 1–12 grid tracks");
        return Ok(vec![1.; n as usize]);
    }
    let parts: Vec<f64> = serde_json::from_value(value.clone())
        .context("grid tracks must be integer count or weights")?;
    ensure!(
        (1..=12).contains(&parts.len()) && parts.iter().all(|w| (0.01..=100.).contains(w)),
        "invalid grid weights"
    );
    Ok(parts)
}

fn track(weights: &[f64], size: f64, gap: f64, index: usize, span: usize) -> Result<(f64, f64)> {
    ensure!(
        span > 0 && index < weights.len() && span <= weights.len() - index,
        "grid position outside layout"
    );
    let unit = (size - (weights.len() - 1) as f64 * gap) / weights.iter().sum::<f64>();
    let origin = weights[..index].iter().sum::<f64>() * unit + index as f64 * gap;
    let length = weights[index..index + span].iter().sum::<f64>() * unit + (span - 1) as f64 * gap;
    Ok((origin, length))
}

fn cell(item: &V, default: [usize; 4]) -> Result<[usize; 4]> {
    let Some(raw) = item.get("grid") else {
        return Ok(default);
    };
    if raw.is_array() {
        return serde_json::from_value(raw.clone())
            .context("grid must be [row,column,row_span,column_span]");
    }
    let number = |key: &str, span: bool| -> Result<usize> {
        if span && raw.get(key).is_none() {
            return Ok(1);
        }
        raw[key]
            .as_u64()
            .and_then(|v| usize::try_from(v).ok())
            .with_context(|| format!("invalid grid {key}"))
    };
    Ok([
        number("row", false)?,
        number("column", false)?,
        number("row_span", true)?,
        number("column_span", true)?,
    ])
}

impl Layout {
    pub(super) fn load(fig: &V, panels: &[V]) -> Result<Self> {
        let layout = &fig["layout"];
        ensure!(
            layout.is_null() || layout.is_object(),
            "layout must be an object"
        );
        let free = panels.iter().any(|p| p.get("bbox").is_some());
        let fixed = panels.iter().any(|p| p.get("grid").is_some());
        let mode = layout["mode"]
            .as_str()
            .unwrap_or(if free { "free" } else { "grid" });
        ensure!(
            matches!(mode, "grid" | "auto" | "free")
                && free == (mode == "free")
                && !(free && fixed),
            "choose either grid or free positions"
        );
        let n = panels.len();
        let columns = weights(&layout["columns"], if n == 1 { 1 } else { 2 })?;
        let rows = weights(&layout["rows"], n.div_ceil(columns.len()))?;
        let gap = fraction(layout, "gap", 20., 96.)?;
        let height = fraction(layout, "height", 90. + 365. * rows.len() as f64, 2400.)?;
        ensure!(height >= 285., "layout height must be 285–2400");
        let page = Box2d {
            x: 20.,
            y: 66.,
            w: 920.,
            h: height - 86.,
        };
        let mut positions: Vec<Box2d> = vec![];
        for (i, item) in panels.iter().enumerate() {
            let pos = if free {
                Box2d::normalize(&item["bbox"], page)?
            } else {
                ensure!(
                    !fixed || item.get("grid").is_some(),
                    "specify all grid positions or none"
                );
                let span = if !fixed && i + 1 == n {
                    columns.len() - i % columns.len()
                } else {
                    1
                };
                let [row, col, rs, cs] =
                    cell(item, [i / columns.len(), i % columns.len(), 1, span])?;
                let (x, w) = track(&columns, page.w, gap, col, cs)?;
                let (y, h) = track(&rows, page.h, gap, row, rs)?;
                Box2d {
                    x: page.x + x,
                    y: page.y + y,
                    w,
                    h,
                }
            };
            ensure!(
                pos.w >= 230. && pos.h >= 175.,
                "panel {} too small: minimum 230 × 175 SVG units",
                item["panel_id"]
            );
            ensure!(
                !positions.iter().any(|p| p.overlaps(pos)),
                "overlapping panels at {}",
                item["panel_id"]
            );
            positions.push(pos);
        }
        if let Some(hero) = fig.get("hero_panel") {
            ensure!(
                panels.iter().any(|panel| panel["panel_id"] == *hero),
                "unknown hero_panel"
            );
        }
        Ok(Self {
            mode: mode.into(),
            height,
            positions,
        })
    }
}
