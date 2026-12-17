use super::{OUTPUT, md, pretty, write};
use anyhow::Result;
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};

#[derive(clap::Args)]
pub struct Ledger {
    #[arg(default_value=OUTPUT)]
    output_dir: PathBuf,
    #[arg(long)]
    markdown: bool,
    #[arg(long)]
    json: bool,
    /// Save a Markdown summary next to the ledger.
    #[arg(long)]
    write: bool,
}

const TOKENS: [&str; 4] = [
    "input_tokens",
    "cached_input_tokens",
    "reasoning_tokens",
    "output_tokens",
];
const REQUIRED: [&str; 8] = [
    "timestamp",
    "stage",
    "role",
    "model",
    "reasoning_effort",
    "usage_source",
    "gate_result",
    "retry",
];
type Counts = BTreeMap<&'static str, u64>;

fn blank_counts() -> Counts {
    TOKENS.map(|name| (name, 0)).into()
}

#[derive(Serialize)]
struct Budget<'a> {
    path: &'a Path,
    ok: bool,
    status: &'static str,
    event_count: usize,
    unavailable_count: usize,
    totals: Counts,
    by_stage: BTreeMap<String, Counts>,
    findings: Vec<String>,
}

impl<'a> Budget<'a> {
    fn parse(path: &'a Path) -> Result<Self> {
        let mut budget = Self {
            path,
            ok: false,
            status: "FAIL",
            event_count: 0,
            unavailable_count: 0,
            totals: blank_counts(),
            by_stage: BTreeMap::new(),
            findings: vec![],
        };
        if !path.is_file() {
            budget
                .findings
                .push("usage_ledger.jsonl does not exist".into());
            return Ok(budget);
        }
        let reader = BufReader::new(fs::File::open(path)?);
        for (i, line) in reader.lines().enumerate() {
            let line = line?;
            let line = line.trim_start_matches('\u{feff}').trim();
            if line.is_empty() {
                continue;
            }
            let n = i + 1;
            match serde_json::from_str::<Value>(line) {
                Ok(v) if v.is_object() => budget.event(n, &v),
                Ok(_) => budget
                    .findings
                    .push(format!("line {n}: event must be an object")),
                Err(e) => budget
                    .findings
                    .push(format!("line {n}: invalid JSON ({e})")),
            }
        }
        if budget.event_count == 0 {
            budget
                .findings
                .push("usage ledger contains no events".into())
        }
        budget.ok = budget.findings.is_empty();
        if budget.ok {
            budget.status = if budget.event_count == budget.unavailable_count {
                "UNAVAILABLE"
            } else {
                "PASS"
            };
        }
        Ok(budget)
    }

    fn event(&mut self, n: usize, event: &Value) {
        self.event_count += 1;
        let mut warn = |msg: &str| self.findings.push(format!("line {n}: {msg}"));
        let text = |k: &str| event[k].as_str().unwrap_or_default().trim();
        for field in REQUIRED {
            if event[field].is_null() || (event[field].is_string() && text(field).is_empty()) {
                warn(&format!("missing {field}"));
            }
        }
        match text("usage_source").to_lowercase().as_str() {
            "telemetry_unavailable" => {
                self.unavailable_count += 1;
                if text("telemetry_note").is_empty() {
                    warn("telemetry_unavailable requires telemetry_note")
                }
                return;
            }
            "api" | "host" => {}
            other => warn(&format!("invalid usage_source '{other}'")),
        }
        let stage = match text("stage") {
            "" => "unknown",
            s => s,
        };
        for field in TOKENS {
            let Some(v) = event[field].as_u64() else {
                warn(&format!(
                    "{field} must be a non-negative integer for measured usage"
                ));
                continue;
            };
            let Some(total) = self.totals[field].checked_add(v) else {
                warn(&format!("{field} total overflows a 64-bit counter"));
                continue;
            };
            self.totals.insert(field, total);
            *self
                .by_stage
                .entry(stage.to_owned())
                .or_insert_with(blank_counts)
                .entry(field)
                .or_default() += v;
        }
        if event
            .get("input_hashes")
            .is_some_and(|v| !v.is_array() && !v.is_object())
        {
            warn("input_hashes must be a list or object")
        }
        if event.get("output_artifacts").is_some_and(|v| !v.is_array()) {
            warn("output_artifacts must be a list")
        }
        if event.get("elapsed_ms").is_some_and(|v| !v.is_u64()) {
            warn("elapsed_ms must be a non-negative integer")
        }
        if event.get("execution_reuse").is_some() {
            match text("execution_reuse").to_lowercase().as_str() {
                reuse @ ("hit" | "miss") => {
                    if text("execution_receipt").is_empty() {
                        warn(&format!(
                            "execution_reuse {reuse} requires execution_receipt"
                        ))
                    }
                }
                "not_applicable" => {}
                other => warn(&format!("invalid execution_reuse '{other}'")),
            }
        }
        if event.get("failure_category").is_some() && text("failure_category").is_empty() {
            warn("failure_category must be non-empty when present")
        }
    }

    fn markdown(&self) -> String {
        let mut report = format!(
            "# Token Budget by Stage\n\n- Ledger: {}\n- Status: {}\n- Events: {}\n- Telemetry unavailable events: {}\n\n## Measured Totals\n\n| Stage | Input | Cached input | Reasoning | Output |\n|---|---:|---:|---:|---:|\n",
            self.path.display(),
            self.status,
            self.event_count,
            self.unavailable_count
        );
        for (stage, counts) in &self.by_stage {
            report.push_str(&format!(
                "| {} | {} | {} | {} | {} |\n",
                md(stage),
                counts[TOKENS[0]],
                counts[TOKENS[1]],
                counts[TOKENS[2]],
                counts[TOKENS[3]]
            ));
        }
        if self.by_stage.is_empty() {
            report.push_str("| telemetry_unavailable | - | - | - | - |\n")
        }
        report.push_str("\n## Findings\n\n");
        for finding in &self.findings {
            report.push_str(&format!("- {finding}\n"))
        }
        if self.findings.is_empty() {
            report.push_str("- None\n")
        }
        report
    }
}

impl Ledger {
    pub fn run(self) -> Result<bool> {
        let path = self.output_dir.join("usage_ledger.jsonl");
        let result = Budget::parse(&path)?;
        let text = result.markdown();
        if self.write {
            write(&self.output_dir.join("token_budget_by_stage.md"), &text)?
        }
        if self.json {
            print!("{}", pretty(&result)?)
        }
        if self.markdown || !self.json {
            print!("{text}")
        }
        Ok(result.ok)
    }
}
