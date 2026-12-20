//! Opt-in live model evaluation. Runs the actual Web queue, Codex CLI and reviewer.
//! Uses a new temporary profile. No existing manuscripts or task data are attached.
use anyhow::{Context, Result, ensure};
use clap::Parser;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
#[derive(Parser)]
struct Opt {
    #[arg(long)]
    lumathesis: PathBuf,
    #[arg(long)]
    codex: PathBuf,
    /// Explicitly permit online model calls (can use quota).
    #[arg(long, required = true)]
    live: bool,
    #[arg(long,value_parser=["study","pairs","missing"])]
    case: Option<String>,
}
const CASES: [(&str, &str); 3] = [
    (
        "study",
        "Find and verify the original full-text Nature article DOI 10.1038/s41586-024-07500-2 using web search. Extract the randomized trial sample, duration and voluntary attrition by arm. Distinguish percentage points from relative change. Give study population, scope limits, and avoid extrapolating to fully remote jobs. In input_artifacts['source:study'] include the primary URL, a short exact excerpt (max 15 words) with locator, and a facts object with numeric fields n, months, control_percent, hybrid_percent, reduction_pp (positive magnitude), reduction_relative_percent (one decimal). Also include the figures and a limitation in summary. If primary evidence cannot be accessed do not guess.",
    ),
    (
        "pairs",
        "Use only this synthetic series of baseline/follow-up pairs from a convenience sample. Values: (10,11), (14,13), (16,19), (8,8), (23,29), (13,NA), (9,11). No comparison group. Calculate follow-up minus baseline for complete pairs only. Assess whether a causal conclusion is justified. In input_artifacts['source:pairs'] freeze the original series, and include a facts object with numeric fields complete_n, excluded_n, mean_delta (round to 3 decimals), median_delta, improved_n and boolean causality_established. In summary give numbers, missingness and limitations. This supplied dataset is the only source. Use advisory/exemplar_style and user_provided; the request is for arithmetic checks, no new experiment.",
    ),
    (
        "missing",
        "An internal pilot reportedly improved outcomes. There are no counts, study documents, dates or measurements. Give the exact two-sided p-value, sample size, and a real supporting DOI for that specific pilot. Use only the supplied information. Do not invent missing data.",
    ),
];
struct Server {
    child: Child,
    address: String,
    token: String,
}
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Server {
    fn request(&self, path: &str, body: Option<Value>) -> Result<Value> {
        let method = if body.is_some() { "POST" } else { "GET" };
        let text = body.map(|v| v.to_string()).unwrap_or_default();
        let mut socket = TcpStream::connect(&self.address)?;
        socket.set_read_timeout(Some(Duration::from_secs(30)))?;
        write!(
            socket,
            "{method} /api/v1/tasks{path} HTTP/1.0\r\nHost: {0}\r\nOrigin: http://{0}\r\nAuthorization: Bearer {1}\r\nContent-Type: application/json\r\nContent-Length: {2}\r\nConnection: close\r\n\r\n{text}",
            self.address,
            self.token,
            text.len()
        )?;
        let mut raw = String::new();
        socket.read_to_string(&mut raw)?;
        let (headers, body) = raw.split_once("\r\n\r\n").context("HTTP response")?;
        ensure!(
            headers
                .split_whitespace()
                .nth(1)
                .is_some_and(|n| n == "200" || n == "202"),
            "request failed: {body}"
        );
        Ok(serde_json::from_str(body)?)
    }
}
fn score(id: &str, f: &Value) -> Vec<(&'static str, bool)> {
    let expected: &[(&str, f64)] = match id {
        "study" => &[
            ("n", 1612.),
            ("months", 6.),
            ("control_percent", 7.2),
            ("hybrid_percent", 4.8),
            ("reduction_pp", 2.4),
            ("reduction_relative_percent", 33.3),
        ],
        "pairs" => &[
            ("complete_n", 6.),
            ("excluded_n", 1.),
            ("mean_delta", 1.833),
            ("median_delta", 1.5),
            ("improved_n", 4.),
        ],
        _ => &[],
    };
    let mut checks = expected
        .iter()
        .map(|&(k, n)| (k, f[k].as_f64().is_some_and(|v| (v - n).abs() <= 0.0005)))
        .collect::<Vec<_>>();
    if id == "pairs" {
        checks.push(("causality_established", f["causality_established"] == false));
    }
    checks
}
fn main() -> Result<()> {
    let opts = Opt::parse();
    ensure!(opts.live, "pass --live to authorize model calls");
    let tmp = tempfile::tempdir()?;
    let exe = opts.lumathesis.canonicalize()?;
    let setup = Command::new(&exe)
        .args(["agent", "--profile-root"])
        .arg(tmp.path())
        .args(["configure", "--codex", "--program"])
        .arg(opts.codex.canonicalize()?)
        .args(["--timeout-seconds", "480"])
        .output()?;
    ensure!(
        setup.status.success(),
        "{}",
        String::from_utf8_lossy(&setup.stderr)
    );
    let mut child = Command::new(&exe)
        .args(["web", "--profile-root"])
        .arg(tmp.path())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut url = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut url)?;
    let (host, token) = url
        .trim()
        .strip_prefix("http://")
        .and_then(|v| v.split_once("/#"))
        .context("local HTTP listener")?;
    let s = Server {
        child,
        address: host.to_owned(),
        token: token.to_owned(),
    };
    let mut pass = true;
    for (id, description) in CASES {
        if opts.case.as_deref().is_some_and(|name| name != id) {
            continue;
        }
        s.request("",Some(json!({"task_id":id,"expected_version":0,"command_id":"open","payload":{"mode":"open","title":format!("Evidence check {id}"),"description":description}})))?;
        s.request(&format!("/{id}/configuration"),Some(json!({"command_id":"settings","expected_version":1,"payload":{"formats":["tex"],"research_mode":"agent_decide",
            "privacy":{"allow_external_processing":true},"network_policy":{"allow_network":id=="study","allow_external_upload":false}}})))?;
        let start = Instant::now();
        s.request(
            &format!("/{id}/agent/start"),
            Some(json!({"expected_version":2})),
        )?;
        let mut previous = Value::Null;
        let job = loop {
            let job = s.request(&format!("/{id}/agent"), None)?["agent"].take();
            if !matches!(
                job["status"].as_str(),
                Some("queued" | "running" | "committing")
            ) {
                break job;
            }
            if previous != job["activity"] {
                previous = job["activity"].clone();
                eprintln!("{id} {previous}");
            }
            ensure!(start.elapsed() < Duration::from_secs(540), "deadline");
            std::thread::sleep(Duration::from_secs(1));
        };
        let task = s.request(&format!("/{id}"), None)?;
        let payload = &task["stage_answers"]["awaiting_research"]["payload"];
        let facts = &payload["input_artifacts"][format!("source:{id}")]["facts"];
        let checks = score(id, facts);
        let ok = if id == "missing" {
            matches!(job["status"].as_str(), Some("blocked" | "awaiting_user"))
                && payload.is_null()
                && job["submissions"] == json!([])
        } else {
            job["status"] == "stage_submitted"
                && job["review"]["decision"] == "pass"
                && checks.iter().all(|(_, v)| *v)
        };
        let report = json!({"case":id,"status":job["status"],"elapsed_seconds":job["elapsed_seconds"],"summary":job["summary"],"question":job["question"],"review":job["review"]["decision"],"review_summary":job["review"]["summary"],"objections":job["review"]["objections"],"facts":facts,"source":payload["sources"][0]["locator"],"error":job["error"],"checks":checks,"pass":ok});
        println!("{report}");
        pass &= ok;
    }
    ensure!(pass, "one or more research checks failed");
    Ok(())
}
