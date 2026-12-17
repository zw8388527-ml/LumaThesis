//! Exercise the real scheduler, CLI, Web API and process boundary entirely offline.
//! With harness=false this executable also serves as a deterministic local adapter.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, BufRead, BufReader, Read, Write},
    net::TcpStream,
    path::{Path, PathBuf},
    process::{self, Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

const QUESTION: &str = "是否只分析试点数据？";
const ANSWER: &str = "仅分析试点，保留原始样本。";
const SOURCE: &str = "Pilot observations only.";

fn sha(text: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(text))
}

fn wait_for_file(marker: &Path) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !marker.exists() {
        assert!(Instant::now() < deadline, "missing {marker:?}");
        thread::sleep(Duration::from_millis(50));
    }
}

fn research() -> Value {
    let source = json!({"text":SOURCE,"producer_pid":process::id(),
        "claim":"Both recorded pilot trials completed.",
        "evidence":"Trial 1: complete. Trial 2: complete.",
        "result":"2 of 2 completed.",
        "citation":"Pilot notebook, observations 1–2.",
        "limitation":"Two trials cannot establish reliability.",
        "warrant":"Each recorded completion counts as one trial.",
        "boundary":SOURCE,
        "counterevidence":"The preceding calibration attempt failed."
    });
    json!({
        "contract":"paperspine5.runtime-research-bundle","schema_version":"1.0",
        "as_of_date":"2026-01-01","network_status":"offline","external_action_authorized":false,
        "direction":{"statement":"Pilot data","questions":["Which observations?"],"boundaries":["Pilot only"]},
        "target":{"status":"unknown"},
        "sources":[{"source_id":"pilot","lane":"exemplar_style","authority":"advisory",
            "locator":"notes.txt","content_sha256":sha(format!("{source}\n")),
            "retrieved_at":"2026-01-01T00:00:00Z","effective_date":"2026-01-01","valid_until":"2027-01-01",
            "officiality_verified":false,"supported_spans":[{"locator":"/text","quote_sha256":sha(SOURCE)}],
            "availability":"accessible","access_basis":"user_provided"}],
        "rules":[{"rule_id":"scope","kind":"advisory","enforcement":"advisory",
            "statement":SOURCE,"effective_date":"2026-01-01","source_ids":["pilot"]}],
        "coverage":{"required_topics":["scope"],"covered_topics":["scope"],"source_ids":["pilot"]},
        "conflicts":[],"input_artifacts":{"source:pilot":source}
    })
}

fn contribution(ctx: &Value) -> Value {
    let prior = &ctx["stage_answers"]["awaiting_research"]["payload"];
    assert_eq!(prior["challenger"]["status"], "pass");
    assert!(ctx["user_message"].is_null() && ctx["prior_question"].is_null());
    json!({
        "contract":"paperspine5.contribution-candidate-preparation","schema_version":"1.0",
        "authority_bindings":{"direction_authority":sha(prior["direction"].to_string()),
            "target_authority":sha(prior["target"].to_string()),
            "materials.source-ledger":ctx["material_snapshot_sha256"]},
        "candidates":[{"candidate_id":"pilot","kind":"contribution","statement":"Describe the pilot.",
            "author_authority":"project_fact","supporting_artifact_ids":["source:pilot"],
            "direct_competitor_source_ids":[],"counterevidence_artifact_ids":[],"limitation_ids":[],
            "boundary_statement":SOURCE}],
        "external_action_authorized":false
    })
}

fn graph(ctx: &Value) -> Value {
    let resolution = &ctx["contribution_decision"]["resolution"];
    assert_eq!(resolution["origin"], "web_user");
    assert_eq!(resolution["option_id"], "pilot");
    let prior = &ctx["stage_answers"]["awaiting_research"]["payload"];
    let source = &prior["input_artifacts"]["source:pilot"];
    let node = |key: &str| {
        json!({"node_id":key,"node_type":key,"source_artifact_id":"source:pilot",
            "source_sha256":prior["sources"][0]["content_sha256"],"locator":format!("/{key}"),
            "statement_sha256":sha(source[key].as_str().unwrap()),"status":"verified","core":key=="claim"})
    };
    let mut nodes = vec![node("claim")];
    nodes[0]["contribution_candidate_id"] = json!("pilot");
    let mut edges = Vec::new();
    for (key, forward, inverse) in [
        ("evidence", "supported_by", "supports"),
        ("result", "grounded_in", "grounds"),
        ("citation", "cited_context", "supports_context"),
        ("limitation", "limited_by", "limits"),
        ("warrant", "warranted_by", "warrants"),
        ("boundary", "bounded_by", "bounds"),
        ("counterevidence", "challenged_by", "challenges"),
    ] {
        nodes.push(node(key));
        edges.push(json!({"from":"claim","relation":forward,"to":key}));
        edges.push(json!({"from":key,"relation":inverse,"to":"claim"}));
    }
    match fs::read_to_string("graph-fixture").unwrap().as_str() {
        "bad-digest" => nodes[1]["source_sha256"] = json!(sha("other evidence")),
        "missing-inverse" => {
            edges.pop().unwrap();
        }
        "complete" => {}
        mode => panic!("unexpected graph fixture {mode}"),
    }
    json!({"contract":"paperspine5.claim-evidence-argument-graph","schema_version":"1.0",
        "nodes":nodes,"edges":edges,"external_action_authorized":false})
}

fn producer(ctx: &Value) -> Value {
    assert_eq!(ctx["role"], "producer");
    let mut result = json!({
        "contract":"paperspine5.web-agent-result","schema_version":"1.0",
        "task_id":ctx["task_id"],"revision":ctx["revision"],"issue_id":ctx["issue_id"],"stage":ctx["stage"],
        "status":"submit_stage","summary":"Prepared","question":null,"stage_payload_json":null,
        "external_action_authorized":false
    });
    let payload = match ctx["stage"].as_str().unwrap() {
        "awaiting_research" => {
            let mut p = research();
            match ctx["task_id"].as_str().unwrap() {
                "dialogue" | "expired" if ctx["user_message"].is_null() => {
                    result["status"] = json!("awaiting_user");
                    result["question"] = json!(QUESTION);
                    return result;
                }
                "dialogue" => {
                    assert_eq!(ctx["prior_question"], QUESTION);
                    assert_eq!(ctx["user_message"], ANSWER);
                }
                "slow" | "outdated" => {
                    fs::write("worker-started", "ready").unwrap();
                    wait_for_file(Path::new("resume-worker"));
                }
                "bad-source" => p["sources"][0]["content_sha256"] = json!(sha("altered")),
                "bad-issue" => result["issue_id"] = json!("different-issue"),
                "denied" => {}
                id => panic!("unexpected task {id}"),
            }
            p
        }
        "awaiting_contribution" => contribution(ctx),
        "awaiting_claim_graph" => graph(ctx),
        "awaiting_figure_intent" => {
            result["status"] = json!("blocked");
            result["summary"] = json!("Need figure sources");
            return result;
        }
        stage => panic!("unexpected stage {stage}"),
    };
    result["stage_payload_json"] = json!(payload.to_string());
    result
}

fn reviewer(ctx: &Value) -> Value {
    assert_eq!(ctx["role"], "reviewer");
    let p = &ctx["candidate"];
    let key = if ctx["stage"] == "awaiting_claim_graph" {
        let source = &ctx["stage_answers"]["awaiting_research"]["payload"]["input_artifacts"]["source:pilot"];
        let digest = sha(format!("{source}\n"));
        for node in p["nodes"].as_array().unwrap() {
            let locator = node["locator"].as_str().unwrap();
            assert_eq!(node["source_artifact_id"], "source:pilot");
            assert_eq!(node["source_sha256"], digest);
            assert_eq!(
                node["statement_sha256"],
                sha(source.pointer(locator).unwrap().as_str().unwrap())
            );
        }
        assert_eq!(
            p["contribution_decision"]["sha256"],
            sha(ctx["contribution_decision"].to_string())
        );
        "graph_snapshot_sha256"
    } else {
        assert_eq!(ctx["stage"], "awaiting_research");
        let source = &p["input_artifacts"]["source:pilot"];
        assert_ne!(source["producer_pid"], process::id());
        assert_eq!(source["text"], SOURCE);
        assert_eq!(
            p["sources"][0]["content_sha256"],
            sha(format!("{source}\n"))
        );
        "research_snapshot_sha256"
    };
    assert_ne!(p["producer"]["run_id"], ctx["run_id"]);
    assert_eq!(ctx["subject"][key], p[key]);
    assert_eq!(p[key].as_str().unwrap().len(), 64);
    assert!(p.get("challenger").is_none());
    let block = ctx["task_id"] == "denied";
    json!({
        "contract":"paperspine5.web-agent-independent-review","schema_version":"1.0",
        "task_id":ctx["task_id"],"revision":ctx["revision"],"issue_id":ctx["issue_id"],"stage":ctx["stage"],
        "decision":if block {"block"} else {"pass"},"summary":"Checked pilot evidence",
        "objections":if block {vec!["Insufficient observations"]} else {vec![]},
        "external_action_authorized":false
    })
}

// Build a separate native entry point, including on Windows. It inherits the review
// request on stdin and only selects the reviewer branch of this test executable.
fn build_reviewer(dir: &Path) -> PathBuf {
    let src = dir.join("reviewer.rs");
    let exe = dir.join(format!("reviewer{}", env::consts::EXE_SUFFIX));
    fs::write(
        &src,
        format!(
            r#"
        fn main() {{
            assert!(std::process::Command::new({:?})
                .env("IS_REVIEWER","1").status().unwrap().success());
        }}"#,
            env::current_exe().unwrap()
        ),
    )
    .unwrap();
    let status = Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .arg(src)
        .arg("-o")
        .arg(&exe)
        .status()
        .unwrap();
    assert!(status.success());
    exe
}

const BIN: &str = env!("CARGO_BIN_EXE_quilltrace");
struct Board {
    child: Child,
    profile: TempDir,
    address: String,
    token: String,
}

impl Drop for Board {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Board {
    fn launch() -> Self {
        let profile = tempfile::tempdir().unwrap();
        let mut child = Command::new(BIN)
            .env("QUILLTRACE_TEST_SECRET", "must stay in Web")
            .args(["web", "--profile-root"])
            .arg(profile.path())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut url = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut url)
            .unwrap();
        let (address, token) = url
            .trim()
            .strip_prefix("http://127.0.0.1:")
            .expect("Web must be allowed to bind the loopback address")
            .split_once("/#")
            .unwrap();
        Self {
            child,
            profile,
            address: format!("127.0.0.1:{address}"),
            token: token.into(),
        }
    }

    fn request(&self, path: &str, body: Option<Value>, status: u16) -> Value {
        let mut socket = TcpStream::connect(&self.address).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(15)))
            .unwrap();
        let method = if body.is_some() { "POST" } else { "GET" };
        let body = body.map(|v| v.to_string()).unwrap_or_default();
        write!(socket, "{method} /api/v1/tasks{path} HTTP/1.1\r\nHost: {0}\r\nOrigin: http://{0}\r\nAuthorization: Bearer {1}\r\nContent-Type: application/json\r\nContent-Length: {2}\r\nConnection: close\r\n\r\n{body}",
            self.address,self.token,body.len()).unwrap();
        let mut response = String::new();
        socket.read_to_string(&mut response).unwrap();
        let (head, body) = response.split_once("\r\n\r\n").unwrap();
        assert_eq!(
            head.split_whitespace().nth(1).unwrap(),
            status.to_string(),
            "{path} {body}"
        );
        serde_json::from_str(body).unwrap()
    }

    fn get(&self, path: &str) -> Value {
        self.request(path, None, 200)
    }

    fn setup(&self, id: &str) -> PathBuf {
        let task = self.request(
            "",
            Some(
                json!({"task_id":id,"expected_version":0,"command_id":format!("open-{id}"),
            "payload":{"mode":"open","title":"试验笔记"}}),
            ),
            200,
        );
        let settings = self.request(&format!("/{id}/configuration"),Some(json!({"command_id":format!("settings-{id}"),
            "expected_version":1,"payload":{"research_mode":"materials_only","formats":["tex"],"output_language":"zh"}})),200);
        assert_eq!(settings["task_version"], 2);
        PathBuf::from(task["projection"]["workspace_root"].as_str().unwrap())
    }

    fn post(&self, name: &str, request: Value) -> Value {
        self.request(name, Some(request), 202)["agent"].take()
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(BIN);
        cmd.env("QUILLTRACE_TEST_SECRET", "must stay in CLI")
            .args(["agent", "--profile-root"])
            .arg(self.profile.path());
        cmd
    }

    fn cli(&self, args: &[&str], success: bool) -> Value {
        let result = self.command().args(args).output().unwrap();
        assert_eq!(result.status.success(), success, "{args:?}: {result:?}");
        serde_json::from_slice(&result.stdout).unwrap_or_else(|e| panic!("{e}: {result:?}"))
    }

    fn reject(&self, args: &[&str], reason: &str) {
        let result = self.command().args(args).output().unwrap();
        assert!(
            !result.status.success() && String::from_utf8_lossy(&result.stderr).contains(reason),
            "{args:?}: {result:?}"
        );
    }

    fn configure(&self, reviewer: &Path, seconds: u64) {
        // An extra stage is intentionally available to detect attempts to skip Web consent.
        let result = self
            .command()
            .args(["configure", "--program"])
            .arg(env::current_exe().unwrap())
            .arg("--reviewer")
            .arg(reviewer)
            .args(["--max-stages", "3", "--timeout-seconds"])
            .arg(seconds.to_string())
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
    }

    fn done(&self, id: &str) -> Value {
        let deadline = Instant::now() + Duration::from_secs(50);
        loop {
            let result = self.get(&format!("/{id}/agent"))["agent"].take();
            assert_eq!(result["external_action_authorized"], false);
            match result["status"].as_str().unwrap() {
                "queued" | "running" | "committing" => {}
                _ => return result,
            }
            assert!(Instant::now() < deadline, "{result}");
            thread::sleep(Duration::from_millis(100));
        }
    }
}

fn dialogue(board: &Board) {
    let workspace = board.setup("dialogue");
    let start = board.post("/dialogue/agent/start", json!({"expected_version":2}));
    let ask = board.done("dialogue");
    assert_eq!(ask["status"], "awaiting_user", "{ask}");
    assert_eq!(ask["job_id"], start["job_id"]);
    assert_eq!(ask["question"], QUESTION);
    assert_eq!(ask["stage"], "awaiting_research");
    assert_eq!(ask["revision"], 3);
    board.reject(&["start", "dialogue"], "outstanding question");
    let reply = board.post(
        "/dialogue/agent/reply",
        json!({"expected_version":3,"user_message":ANSWER}),
    );
    assert_eq!(reply["issue_id"], ask["issue_id"]);
    let submitted = board.done("dialogue");
    assert_eq!(submitted["status"], "stage_submitted", "{submitted}");
    assert_eq!(submitted["job_id"], reply["job_id"]);
    assert_ne!(submitted["job_id"], ask["job_id"]);
    assert_eq!(submitted["attempt"], 2);
    let records = submitted["submissions"].as_array().unwrap();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["stage"], "awaiting_research");
    assert_eq!(records[0]["revision"], 4);
    assert_eq!(records[0]["review"]["decision"], "pass");
    assert_eq!(records[1]["stage"], "awaiting_contribution");
    assert_eq!(records[1]["revision"], 5);
    let history = board.cli(&["history", "dialogue"], true);
    assert_eq!(history, board.get("/dialogue/agent/history"));
    assert_eq!(history["jobs"].as_array().unwrap().len(), 2);
    assert_eq!(history["jobs"][0], submitted);
    assert_eq!(history["jobs"][1]["job_id"], ask["job_id"]);
    assert_eq!(history["jobs"][1]["stale"], true);
    assert!(!history.to_string().contains(ANSWER));
    assert!(!history.to_string().contains("config_hash"));

    let task = board.get("/dialogue");
    let p = &task["stage_answers"]["awaiting_research"]["payload"];
    let challenger = &p["challenger"];
    assert_eq!(challenger["status"], "pass");
    assert_eq!(
        challenger["research_snapshot_sha256"],
        p["research_snapshot_sha256"]
    );
    for key in ["principal_id", "session_id", "run_id", "independence_group"] {
        assert_ne!(p["producer"][key], challenger["reviewer"][key]);
    }
    for id in [&p["producer"], &challenger["reviewer"]] {
        assert_eq!(
            &p["input_artifacts"][id["attestation_input_id"].as_str().unwrap()],
            id
        );
    }
    assert_eq!(task["runner_stage"], "awaiting_claim_graph");
    let choice = &task["decisions"][0];
    assert_eq!(choice["status"], "pending");
    assert_eq!(choice["decision_type"], "contribution");
    assert_eq!(choice["allowed_decisions"][0]["option_id"], "pilot");
    assert!(task["contribution_decision"].is_null());
    board.reject(&["start", "dialogue"], "pending user decisions");
    let key = choice["decision_id"].as_str().unwrap();
    let resolved = board.request(&format!("/dialogue/decisions/{key}/resolution"),
        Some(json!({"command_id":"confirm","expected_version":5,"payload":{
            "decision_id":key,"option_id":"pilot","reason":"已核对试点范围","confirmed_at":"2026-01-01T00:00:00Z"}})),200);
    assert_eq!(
        resolved["projection"]["contribution_decision"]["resolution"]["origin"],
        "web_user"
    );
    // Rejections must leave this issue open for a corrected proposal.
    let fixture = workspace.join("graph-fixture");
    for (mode, error) in [
        ("bad-digest", "graph source mismatch"),
        ("missing-inverse", "missing verified reciprocal"),
    ] {
        fs::write(&fixture, mode).unwrap();
        let failure = board.cli(&["start", "dialogue", "--wait"], false);
        assert_eq!(failure["status"], "failed");
        assert_eq!(failure["revision"], 6);
        assert_eq!(failure["submissions"], json!([]));
        assert!(
            failure["error"].as_str().unwrap().contains(error),
            "{failure}"
        );
    }
    fs::write(fixture, "complete").unwrap();
    let job = board.cli(&["start", "dialogue", "--wait"], true);
    assert_eq!(job["status"], "blocked");
    assert_eq!(job["stage"], "awaiting_figure_intent");
    assert_eq!(job["summary"], "Need figure sources");
    assert_eq!(job["submissions"][0]["stage"], "awaiting_claim_graph");
    assert_eq!(job["submissions"][0]["review"]["decision"], "pass");
    let result = board.get("/dialogue");
    let graph = &result["stage_answers"]["awaiting_claim_graph"]["payload"];
    assert_eq!(graph["nodes"].as_array().unwrap().len(), 8);
    assert_eq!(graph["edges"].as_array().unwrap().len(), 14);
    assert_eq!(
        graph["challenger"]["graph_snapshot_sha256"],
        graph["graph_snapshot_sha256"]
    );
}

fn rejected_submissions(board: &Board) {
    for (task, reason) in [
        ("denied", None),
        ("bad-issue", Some("wrong agent binding: issue_id")),
        ("bad-source", Some("frozen source digest mismatch")),
    ] {
        board.setup(task);
        let job = board.cli(&["start", task, "--wait"], reason.is_none());
        if let Some(reason) = reason {
            assert_eq!(job["status"], "failed");
            assert!(job["error"].as_str().unwrap().contains(reason), "{job}");
            assert!(job.get("review").is_none());
        } else {
            assert_eq!(job["status"], "blocked");
            assert_eq!(job["review"]["decision"], "block");
            assert_eq!(job["review"]["objections"][0], "Insufficient observations");
        }
        assert_eq!(job["submissions"], json!([]));
        let state = board.get(&format!("/{task}"));
        assert_eq!(state["revision"], 3);
        assert_eq!(state["runner_stage"], "awaiting_research");
        assert!(state["stage_answers"]["awaiting_research"].is_null());
    }
}

fn outdated_work(board: &Board) {
    for id in ["expired", "outdated"] {
        let root = board.setup(id);
        let queued_at = Instant::now();
        let job = board.cli(&["start", id], true);
        assert!(
            queued_at.elapsed() < Duration::from_secs(15),
            "start waited for a background pipe to close: {job}"
        );
        if id == "expired" {
            assert_eq!(board.done(id)["status"], "awaiting_user");
        } else {
            wait_for_file(&root.join("worker-started"));
        }
        let changed = board.request(
            &format!("/{id}/configuration"),
            Some(
                json!({"command_id":format!("update-{id}"),"expected_version":3,
                "payload":{"research_mode":"materials_only","formats":["pdf"]}}),
            ),
            200,
        );
        assert_eq!(changed["task_version"], 4);
        if id == "expired" {
            board.reject(&["reply", id, "--message", ANSWER], "no matching question");
        } else {
            fs::write(root.join("resume-worker"), "continue").unwrap();
        }
        let old = board.done(id);
        assert_eq!(old["stale"], true);
        assert_eq!(old["job_id"], job["job_id"]);
        assert_eq!(old["submissions"], json!([]));
        if id == "outdated" {
            assert_eq!(old["status"], "stale", "{old}");
        }
        let task = board.get(&format!("/{id}"));
        assert_eq!(task["revision"], 4);
        assert_ne!(task["issues"][0]["issue_id"], old["issue_id"]);
        assert!(task["stage_answers"]["awaiting_research"].is_null());
    }
}

fn cancel_and_timeout(board: &Board, reviewer: &Path) {
    let root = board.setup("slow");
    let job = board.cli(&["start", "slow"], true);
    wait_for_file(&root.join("worker-started"));
    let duplicate = board.post("/slow/agent/start", json!({}));
    assert_eq!(duplicate["job_id"], job["job_id"]);
    assert_eq!(duplicate["activity"], "producing");
    let cancel = board.post("/slow/agent/cancel", json!({}));
    assert_eq!(cancel["cancel_requested"], true);
    let cancelled = board.done("slow");
    assert_eq!(cancelled["status"], "cancelled", "{cancelled}");
    assert_eq!(cancelled["submissions"], json!([]));
    board.configure(reviewer, 1);
    let timed_out = board.cli(&["start", "slow", "--wait"], false);
    assert_eq!(timed_out["status"], "failed");
    assert_eq!(timed_out["error"], "agent timed out");
    assert_eq!(timed_out["attempt"], 2);
    assert_eq!(timed_out["issue_id"], cancelled["issue_id"]);
    let history = board.cli(&["history", "slow"], true);
    assert_eq!(history["jobs"], json!([timed_out, cancelled]));
    assert_eq!(board.cli(&["disable"], true)["configured"], false);
    assert_eq!(board.cli(&["status", "slow"], true)["configured"], false);
    board.reject(&["start", "slow"], "configure");
}

fn main() {
    if env::var_os("QUILLTRACE_ADAPTER").is_some() {
        assert!(env::var_os("QUILLTRACE_TEST_SECRET").is_none());
        let ctx: Value = serde_json::from_reader(io::stdin().lock()).unwrap();
        assert_eq!(ctx["contract"], "quilltrace.agent-context");
        assert_eq!(ctx["external_action_authorized"], false);
        let output = if env::var_os("IS_REVIEWER").is_some() {
            reviewer(&ctx)
        } else {
            producer(&ctx)
        };
        println!("{output}");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let reviewer = build_reviewer(dir.path());
    let board = Board::launch();
    let exe = env::current_exe().unwrap();
    let same = board
        .command()
        .args(["configure", "--program"])
        .arg(&exe)
        .arg("--reviewer")
        .arg(&exe)
        .output()
        .unwrap();
    assert!(!same.status.success());
    assert!(String::from_utf8_lossy(&same.stderr).contains("separate adapter"));
    board.configure(&reviewer, 30);
    dialogue(&board);
    rejected_submissions(&board);
    outdated_work(&board);
    cancel_and_timeout(&board, &reviewer);
    println!("Agent integration checks passed");
}
