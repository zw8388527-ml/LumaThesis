//! Reproducible paired-data example for the Study and Figures stages.
use super::{OUTPUT, md, pretty, write};
use anyhow::{Context, Result, ensure};
use csv::{ReaderBuilder, Trim, Writer};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use statrs::distribution::{ContinuousCDF, StudentsT};
use std::{collections::HashSet, fs, path::PathBuf};

#[derive(clap::Args)]
pub struct Pairs {
    /// CSV with a header and one complete pair per row. No rows are imputed or dropped.
    csv: PathBuf,
    /// Baseline column name.
    #[arg(long)]
    before: String,
    /// Comparison column name. The reported difference is after minus before.
    #[arg(long)]
    after: String,
    /// Optional unique pair identifier, otherwise use row numbers.
    #[arg(long)]
    id: Option<String>,
    #[arg(long,default_value=OUTPUT)]
    output_dir: PathBuf,
    #[arg(long)]
    json: bool,
}
#[derive(clap::Args)]
pub struct Figure {
    #[command(flatten)]
    data: Pairs,
    #[arg(long, default_value = "Paired observations")]
    title: String,
}

struct Row {
    id: String,
    before: f64,
    after: f64,
}
struct Data {
    rows: Vec<Row>,
    source: Value,
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

impl Pairs {
    fn read(&self, outputs: &[&str]) -> Result<Data> {
        ensure!(
            self.before != self.after,
            "--before and --after must be different columns"
        );
        ensure!(
            self.id
                .as_ref()
                .is_none_or(|id| id != &self.before && id != &self.after),
            "--id cannot be a measurement column"
        );
        let path = self
            .csv
            .canonicalize()
            .with_context(|| self.csv.display().to_string())?;
        for name in outputs {
            ensure!(
                self.output_dir
                    .join(name)
                    .canonicalize()
                    .ok()
                    .is_none_or(|p| p != path),
                "output would overwrite the input CSV: {name}"
            );
        }
        let bytes = fs::read(path)?;
        let source = json!({
            "file":self.csv.file_name().context("expected a CSV filename")?.to_string_lossy(),
            "sha256":digest(&bytes),"before":self.before,"after":self.after,"id":self.id,
        });
        let mut reader = ReaderBuilder::new().trim(Trim::All).from_reader(&bytes[..]);
        let header = reader.headers()?;
        let column = |name: &str| -> Result<usize> {
            ensure!(!name.trim().is_empty(), "empty column name");
            let mut positions = header.iter().enumerate().filter(|(_, key)| *key == name);
            let (i, _) = positions
                .next()
                .with_context(|| format!("missing column {name}"))?;
            ensure!(positions.next().is_none(), "duplicate column {name}");
            Ok(i)
        };
        let (a, b) = (column(&self.before)?, column(&self.after)?);
        let key = self.id.as_deref().map(column).transpose()?;
        let mut seen = HashSet::new();
        let mut rows = vec![];
        for (i, row) in reader.records().enumerate() {
            let row = row?;
            let n = i + 1;
            let id = key.map_or_else(|| n.to_string(), |k| row[k].to_owned());
            ensure!(
                !id.is_empty() && seen.insert(id.clone()),
                "empty or duplicate ID at data row {n}"
            );
            let value = |col: usize, name: &str| -> Result<f64> {
                let number: f64 = row[col]
                    .parse()
                    .with_context(|| format!("invalid {name} at data row {n}"))?;
                ensure!(number.is_finite(), "non-finite {name} at data row {n}");
                Ok(number)
            };
            rows.push(Row {
                id,
                before: value(a, &self.before)?,
                after: value(b, &self.after)?,
            });
        }
        ensure!(!rows.is_empty(), "CSV contains no paired observations");
        Ok(Data { rows, source })
    }

    pub fn run(self) -> Result<bool> {
        let data = self.read(&["paired_results.csv", "study.json", "study.md"])?;
        let n = data.rows.len();
        ensure!(
            n >= 2,
            "a paired t-test requires at least two complete pairs"
        );
        let mut out = Writer::from_writer(Vec::new());
        out.write_record(["id", "before", "after", "difference"])?;
        // Welford's update avoids subtracting two large sums of squares.
        let (mut mean, mut m2) = (0.0, 0.0);
        for (i, row) in data.rows.iter().enumerate() {
            let diff = row.after - row.before;
            let delta = diff - mean;
            mean += delta / (i + 1) as f64;
            m2 += delta * (diff - mean);
            out.serialize((&row.id, row.before, row.after, diff))?;
        }
        let df = n - 1;
        let sd = (m2 / df as f64).sqrt();
        ensure!(
            sd.is_finite() && sd > 0.0,
            "paired differences must have finite, nonzero sample variance; t-test undefined"
        );
        let se = sd / (n as f64).sqrt();
        let t = mean / se;
        let null = StudentsT::new(0.0, 1.0, df as f64)?;
        let p = (2.0 * null.sf(t.abs())).clamp(0.0, 1.0);
        let radius = null.inverse_cdf(0.975) * se;
        let (lo, hi) = (mean - radius, mean + radius);
        ensure!(
            [t, p, lo, hi].iter().all(|x| x.is_finite()),
            "numeric range exceeded; rescale your measurements"
        );
        let csv = out.into_inner()?;
        let report = json!({
            "test":"paired t-test","alternative":"two-sided","null_mean_difference":0.0,
            "difference":"after - before","source":data.source,"n":n,"mean_difference":mean,
            "sd_difference":sd,"standard_error":se,"t":t,"df":df,"p_value":(p>0.).then_some(p),"p_value_underflow":p==0.0,"ci_95":[lo,hi],
            "results":{"file":"paired_results.csv","sha256":digest(&csv)},
            "tool":concat!("lumathesis ",env!("CARGO_PKG_VERSION")),
        });
        let p_text = if p == 0.0 {
            "below floating-point precision".to_owned()
        } else {
            format!("{p:.6e}")
        };
        let text = format!(
            "# Paired t-test\n\nComparison of {} minus {} across {n} complete pairs. All rows were retained.\n\n| Measure | Value |\n|---|---:|\n| Mean difference | {mean:.6} |\n| SD of differences | {sd:.6} |\n| 95% CI for the mean | [{lo:.6}, {hi:.6}] |\n| t ({df} df) | {t:.6} |\n| Two-sided p | {p_text} |\n\nThe null hypothesis is a mean difference of zero. Check that pairs are independent and that differences are approximately normal, particularly for small samples. Repeated splits sharing observations may violate independence.\n\nSource SHA-256: {}\n",
            md(&self.after),
            md(&self.before),
            data.source["sha256"].as_str().unwrap_or_default()
        );
        let json = pretty(&report)?;
        write(&self.output_dir.join("paired_results.csv"), csv)?;
        write(&self.output_dir.join("study.md"), &text)?;
        write(&self.output_dir.join("study.json"), &json)?;
        if self.json {
            print!("{json}")
        } else {
            print!("{text}")
        }
        Ok(true)
    }
}

fn escape(s: &str) -> String {
    let clean:String=s.chars().filter(|&c|matches!(c,'\t'|'\r'|'\n'|'\u{20}'..='\u{d7ff}'|'\u{e000}'..='\u{fffd}'|'\u{10000}'..='\u{10ffff}')).collect();
    quick_xml::escape::escape(&clean).into_owned()
}

fn fit(s: &str, width: usize, size: usize) -> String {
    let chars: usize = s.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum();
    if chars * size * 3 / 5 > width {
        format!(" textLength=\"{width}\" lengthAdjust=\"spacingAndGlyphs\"")
    } else {
        String::new()
    }
}

// Pick decimal grid lines close to six intervals. Each label represents the
// value used for its y coordinate, even with very narrow ranges or a large offset.
fn ticks(min: f64, max: f64) -> Result<Vec<(f64, String)>> {
    let target = (max - min) / 6.;
    let unit = 10.0_f64.powf(target.log10().floor());
    let step = [1., 2., 2.5, 5., 10.]
        .into_iter()
        .map(|x| x * unit)
        .min_by(|a, b| (a - target).abs().total_cmp(&(b - target).abs()))
        .unwrap();
    ensure!(
        step > 0. && step.is_finite() && (min / step).abs() < 1e15,
        "axis has insufficient precision; rescale or center your measurements"
    );
    let first = (min / step).ceil();
    let last = (max / step).floor();
    let mut labels = vec![];
    for i in 0..=((last - first) as usize).min(12) {
        let v = (first + i as f64) * step;
        let decimals = (1. - step.log10().floor()).clamp(0., 16.) as usize;
        let label = if v == 0.0 {
            "0".to_owned()
        } else if v.abs() >= 1e6 || decimals > 7 {
            let precision =
                (v.abs().log10().ceil() - step.log10().floor() + 1.).clamp(1., 15.) as usize;
            format!("{v:.precision$e}")
        } else {
            let num = format!("{v:.decimals$}");
            if decimals == 0 {
                num
            } else {
                num.trim_end_matches('0').trim_end_matches('.').to_owned()
            }
        };
        labels.push((v, label));
    }
    Ok(labels)
}

impl Figure {
    pub fn run(self) -> Result<bool> {
        let data = self.data.read(&["paired.svg", "paired.figure.json"])?;
        let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
        for row in &data.rows {
            min = min.min(row.before).min(row.after);
            max = max.max(row.before).max(row.after);
        }
        let span = max - min;
        let pad = if span == 0.0 {
            max.abs().max(1.0) * 0.1
        } else {
            span * 0.08
        };
        min -= pad;
        max += pad;
        let range = max - min;
        ensure!(
            range.is_finite() && range > 0.0,
            "numeric range exceeded; rescale your measurements"
        );
        let y = |v: f64| 382.0 - 270.0 * ((v - min) / range);
        let n = data.rows.len();
        let title = escape(&self.title);
        let mut svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 760 480" width="760" height="480" role="img" aria-labelledby="title desc" font-family="system-ui, sans-serif" fill="#162e40">
<title id="title">{title}</title>
<desc id="desc">Paired observations, n = {n}. Each line joins the two values for one row. Overlapping lines may coincide.</desc>
<rect width="760" height="480" fill="white"/>
<text x="42" y="46" font-size="25" font-weight="bold"{}>{title}</text>
<text x="42" y="75" fill="#48667c" font-size="15">Each line joins a single pair   ·   n = {n}</text>
<g id="axis" font-size="14">
"##,
            fit(&self.title, 675, 25)
        );
        for (v, label) in ticks(min, max)? {
            let h = y(v);
            svg.push_str(&format!(
                r##"<path d="M 160 {h:.2} H 704" stroke="#dbe5ed"/>
<text x="146" y="{:.2}" text-anchor="end"{}>{label}</text>
"##,
                h + 5.,
                fit(&label, 130, 14)
            ));
        }
        svg.push_str("</g>\n<g id=\"pairs\">\n");
        for (i, row) in data.rows.iter().enumerate() {
            let id = escape(&row.id);
            let (a, b) = (y(row.before), y(row.after));
            svg.push_str(&format!(r##"<g id="pair-{}"><title>{id}: {} → {}</title>
<line x1="218" y1="{a:.3}" x2="645" y2="{b:.3}" stroke="#54768d" stroke-opacity="0.60" stroke-width="1.8"/>
<circle cx="218" cy="{a:.3}" r="4.5" fill="#006b72"/>
<circle cx="645" cy="{b:.3}" r="4.5" fill="#b44617"/></g>
"##,i+1,row.before,row.after));
        }
        svg.push_str("</g>\n");
        for (x, label, color, width) in [
            (218, &self.data.before, "#006b72", 300),
            (645, &self.data.after, "#b44617", 208),
        ] {
            svg.push_str(&format!(r#"<text x="{x}" y="430" text-anchor="middle" font-size="18" font-weight="bold" fill="{color}"{}>{}</text>
"#,fit(label,width,18),escape(label)));
        }
        svg.push_str("</svg>\n");
        let info = json!({"source":data.source,"figure":"paired.svg","sha256":digest(svg.as_bytes()),"title":self.title,"n":n,"type":"paired observations","tool":concat!("lumathesis ",env!("CARGO_PKG_VERSION"))});
        let dest = self.data.output_dir.join("paired.svg");
        let manifest = pretty(&info)?;
        write(&dest, svg)?;
        write(&self.data.output_dir.join("paired.figure.json"), &manifest)?;
        if self.data.json {
            print!("{manifest}")
        } else {
            println!("Wrote {} with {n} paired observations.", dest.display())
        }
        Ok(true)
    }
}
