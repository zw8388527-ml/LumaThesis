use super::*;

fn short(n: f64) -> String {
    let exact = n.to_string();
    if exact.len() <= 7 {
        return exact;
    }
    if n != 0. && (!(0.001..1e4).contains(&n.abs())) {
        return format!("{n:.2e}");
    }
    format!("{n:.3}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .into()
}

fn range(values: impl Iterator<Item = f64>, zero: bool) -> (f64, f64) {
    let (lo, hi) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
        (lo.min(v), hi.max(v))
    });
    if lo == hi && lo == 0. {
        return (-1., 1.);
    }
    if zero || lo == hi {
        return (lo.min(0.), hi.max(0.));
    }
    let gap = (hi - lo) * 0.07;
    (lo - gap, hi + gap)
}

// Expand, never crop, measured ranges to evenly spaced axis ticks.
fn axis((lo, hi): (f64, f64), target: usize) -> Result<(f64, f64, usize)> {
    let step = (hi - lo) / target as f64;
    ensure!(step > 0. && step.is_finite(), "axis requires finite range");
    let unit = 10f64.powf(step.log10().floor());
    for multiple in [
        1., 1.25, 1.5, 2., 2.5, 3., 4., 5., 6., 8., 10., 12.5, 15., 20.,
    ] {
        let size = unit * multiple;
        if size < step * 0.82 {
            continue;
        }
        let bottom = (lo / size).floor();
        let top = (hi / size).ceil();
        let ticks = (top - bottom) as usize;
        if (1..=target + 1).contains(&ticks) {
            return Ok((bottom * size, top * size, ticks));
        }
    }
    bail!("axis tick resolution exceeds available precision")
}

fn numbers(table: &Table) -> Option<Vec<f64>> {
    table
        .groups
        .iter()
        .map(|s| {
            s.parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && v.abs() <= 1e12)
        })
        .collect()
}

impl Layer<'_> {
    fn mark(&mut self, i: usize, j: usize, value: f64, group: &str) {
        let id = self.id;
        write!(self.svg.0,r#"<g id="p-{id}-obs-{i}-{j}" data-observation="{id}:{i}:{j}" data-x="{}" data-value="{value}">"#,escape(group)).unwrap();
    }
    fn marker(&mut self, x: f64, y: f64, j: usize) {
        let color = self.colors[j];
        let radius = 4.7;
        match (self.symbols[j] + self.index) % 3 {
            0 => write!(
                self.svg.0,
                r#"<circle cx="{x:.3}" cy="{y:.3}" r="{radius}" fill="{color}"/>"#
            )
            .unwrap(),
            1 => self
                .svg
                .rect(x - radius, y - radius, radius * 2., radius * 2., color),
            _ => write!(
                self.svg.0,
                r#"<path d="M {x:.3} {:.3} l 5.8 10 h -11.6 Z" fill="{color}"/>"#,
                y - 5.8
            )
            .unwrap(),
        }
    }
    fn heatmap(&mut self, table: &Table) -> Result<()> {
        let (lo, hi) = range(table.values.iter().flatten().copied(), false);
        let groups = table.groups.len();
        let rows = (self.h - 86.) / groups as f64;
        let offset = table
            .groups
            .iter()
            .map(|s| width(s))
            .max()
            .unwrap_or(1)
            .max(width(&table.x)) as f64
            * 9.
            + 22.;
        let cell = (self.w - offset - 12.) / table.names.len() as f64;
        ensure!(
            cell >= 56. && rows >= 21.,
            "panel {} too small for annotated heatmap",
            self.id
        );
        self.svg.text(10., 69., 16., "start", &table.x, MID);
        for (j, name) in table.names.iter().enumerate() {
            self.svg.text(
                offset + (j as f64 + 0.5) * cell,
                69.,
                16.,
                "middle",
                name,
                MID,
            );
        }
        for (i, row) in table.values.iter().enumerate() {
            let y = 78. + rows * i as f64;
            self.svg
                .text(10., y + rows / 2. + 5., 16., "start", &table.groups[i], INK);
            for (j, &v) in row.iter().enumerate() {
                let x = offset + cell * j as f64;
                self.mark(i, j, v, &table.groups[i]);
                let color = if v < 0. {
                    self.colors[1]
                } else {
                    self.colors[0]
                };
                let alpha = if lo < 0. && hi > 0. {
                    v.abs() / lo.abs().max(hi)
                } else {
                    (v - lo) / (hi - lo)
                };
                write!(self.svg.0,r#"<rect x="{x}" y="{y}" width="{}" height="{}" rx="2" fill="{color}" fill-opacity="{:.3}"/>"#,cell-2.,rows-2.,0.07+alpha*0.33).unwrap();
                self.svg.text(
                    x + cell / 2.,
                    y + rows / 2. + 5.,
                    16.,
                    "middle",
                    &short(v),
                    INK,
                );
                self.svg.0.push_str("</g>");
            }
        }
        Ok(())
    }

    pub(super) fn plot(&mut self, table: &Table, kind: &str) -> Result<()> {
        if kind == "heatmap" {
            return self.heatmap(table);
        }
        let n = table.names.len();
        let count = table.groups.len();
        let mut start = 15.;
        for (j, name) in table.names.iter().enumerate() {
            if kind == "bar" {
                self.svg.rect(start - 5., 56., 11., 11., self.colors[j]);
            } else {
                self.marker(start, 61., j);
            }
            self.svg.text(start + 13., 67., 16., "start", name, INK);
            start += width(name) as f64 * 9.1 + 34.;
        }
        let (lo, hi) = range(table.values.iter().flatten().copied(), kind == "bar");
        let numeric = match kind {
            "scatter" => Some(numbers(table).context("scatter requires finite numeric x values")?),
            "line" => numbers(table),
            _ => None,
        };
        if kind == "line"
            && let Some(xs) = &numeric
        {
            ensure!(
                xs.windows(2).all(|x| x[1] > x[0]),
                "numeric line x must be strictly increasing in file order"
            );
        }
        let (lo, hi, ticks) = axis((lo, hi), if self.h > 290. { 4 } else { 2 })?;
        let yrange = hi - lo;
        let labels = (0..=ticks)
            .map(|i| short(lo + yrange * i as f64 / ticks as f64))
            .collect::<Vec<_>>();
        ensure!(
            labels.iter().collect::<HashSet<_>>().len() == labels.len(),
            "y tick labels coincide; rescale your values"
        );
        let left = (labels.iter().map(String::len).max().unwrap_or(0) as f64 * 9. + 22.).max(47.);
        let right = self.w - if numeric.is_some() { 39. } else { 16. };
        let top = 87.;
        let bottom = self.h - 59.;
        ensure!(
            right - left >= 80. && bottom - top >= 28.,
            "chart area too small"
        );
        let step = (right - left) / count as f64;
        let (xmin, xmax, xticks) = match numeric.as_ref() {
            Some(a) => axis(
                range(a.iter().copied(), false),
                if right - left >= 350. { 4 } else { 2 },
            )?,
            None => (0., 1., 1),
        };
        let x = |i: usize| match &numeric {
            Some(xs) => left + (xs[i] - xmin) / (xmax - xmin) * (right - left),
            None => left + (i as f64 + 0.5) * step,
        };
        let y = |v: f64| bottom - (v - lo) / yrange * (bottom - top);
        for (i, s) in labels.iter().enumerate() {
            let y0 = bottom - i as f64 / ticks as f64 * (bottom - top);
            self.svg.line((left, y0), (right, y0), "#d7e1e7", 1.1);
            self.svg.text(left - 9., y0 + 5., 15., "end", s, MID);
        }
        self.svg
            .line((left, bottom), (right, bottom), "#6e8392", 1.2);
        if lo < 0. && hi > 0. {
            self.svg.line((left, y(0.)), (right, y(0.)), "#738698", 1.4);
        }
        self.svg.text(
            (right + left) / 2.,
            self.h - 8.,
            16.,
            "middle",
            &table.x,
            INK,
        );
        if numeric.is_some() {
            let ticks = xticks;
            let mut seen = HashSet::new();
            for i in 0..=ticks {
                let r = i as f64 / ticks as f64;
                let tick = short(xmin + (xmax - xmin) * r);
                ensure!(
                    seen.insert(tick.clone()),
                    "x tick labels coincide; rescale your values"
                );
                self.svg.text(
                    left + r * (right - left),
                    bottom + 23.,
                    15.,
                    "middle",
                    &tick,
                    MID,
                );
            }
        } else {
            for (i, s) in table.groups.iter().enumerate() {
                self.svg.text(x(i), bottom + 23., 15., "middle", s, MID);
            }
        }
        let bar = step * 0.74 / n as f64;
        if kind == "line" {
            for j in 0..n {
                for i in 1..count {
                    self.svg.line(
                        (x(i - 1), y(table.values[i - 1][j])),
                        (x(i), y(table.values[i][j])),
                        self.colors[j],
                        2.4,
                    );
                }
            }
        }
        for (i, row) in table.values.iter().enumerate() {
            for (j, &v) in row.iter().enumerate() {
                let mut cx = x(i);
                if matches!(kind, "bar" | "dot") {
                    cx += (j as f64 - (n - 1) as f64 / 2.) * bar;
                }
                let cy = y(v);
                self.mark(i, j, v, &table.groups[i]);
                if kind == "bar" {
                    self.svg.rect(
                        cx - bar * 0.45,
                        cy.min(y(0.)),
                        bar * 0.9,
                        (cy - y(0.)).abs(),
                        self.colors[j],
                    );
                } else {
                    if kind == "dot" {
                        self.svg.line((cx, bottom), (cx, cy), "#bbccd4", 1.5);
                    }
                    self.marker(cx, cy, j);
                }
                self.svg.0.push_str("</g>");
            }
        }
        Ok(())
    }
}
