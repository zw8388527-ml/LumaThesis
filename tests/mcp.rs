use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdout, Command, Stdio},
};
struct Client(Child, BufReader<ChildStdout>);
impl Drop for Client {
    fn drop(&mut self) {
        self.0.stdin.take();
        let _ = self.0.wait();
    }
}
impl Client {
    fn new(profile: &Path, reviewer: bool) -> Self {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_quilltrace"));
        cmd.args(["mcp", "--profile-root"]).arg(profile);
        if reviewer {
            cmd.args(["--reviewer-id", "second"]);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let out = child.stdout.take().unwrap();
        let mut c = Self(child, BufReader::new(out));
        let r=c.rpc("initialize",json!({"protocolVersion":"2025-06-18","clientInfo":{"name":"test","version":"1"},"capabilities":{}}));
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
        c.send(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}).to_string());
        c
    }
    fn send(&mut self, line: &str) {
        writeln!(self.0.stdin.as_mut().unwrap(), "{line}").unwrap();
    }
    fn receive(&mut self) -> Value {
        let mut line = String::new();
        assert!(self.1.read_line(&mut line).unwrap() > 0);
        serde_json::from_str(&line).unwrap()
    }
    fn rpc(&mut self, m: &str, p: Value) -> Value {
        self.send(&json!({"jsonrpc":"2.0","id":"r1","method":m,"params":p}).to_string());
        let r = self.receive();
        assert_eq!(r["id"], "r1");
        r
    }
    fn tool(&mut self, n: &str, a: Value) -> Value {
        let r = self.rpc("tools/call", json!({"name":n,"arguments":a}));
        assert!(r.get("error").is_none(), "{n}: {r}");
        let d = &r["result"]["structuredContent"];
        assert_eq!(r["result"]["isError"], d.get("error").is_some());
        assert_eq!(
            *d,
            serde_json::from_str::<Value>(r["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap()
        );
        d.clone()
    }
    fn write(&mut self, op: &str, version: u64, p: Value) -> Value {
        self.tool(&format!("paperspine_{op}"),json!({"request":{"schema_version":"1.1","task_id":"paper","command_id":format!("cmd-{version}"),"expected_version":version,"payload":p}}))
    }
    fn create(&mut self) -> Value {
        let t = self.write("open_task", 0, json!({"mode":"open","title":"测试"}));
        assert_eq!(t["task_version"], 1, "{t}");
        t
    }
}
#[test]
fn discovery_protocol_permissions_and_replay() {
    let d = tempfile::tempdir().unwrap();
    let mut c = Client::new(d.path(), false);
    c.send("{");
    assert_eq!(c.receive()["error"]["code"], -32700);
    assert_eq!(c.rpc("ping", json!({}))["result"], json!({}));
    let list = c.rpc("tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().unwrap();
    assert!(tools.len() >= 30);
    for tool in tools {
        jsonschema::validator_for(&tool["inputSchema"]).unwrap();
        assert_ne!(tool["name"], "paperspine_submit_review");
        assert_ne!(tool["name"], "paperspine_resolve_decision");
    }
    let t = c.create();
    assert!(c.create()["replayed"] == true);
    assert_eq!(
        c.write("open_task", 0, json!({"mode":"open","title":"different"}))["error"]["code"],
        "idempotency_conflict"
    );
    let req = json!({"decision_id":"choice","decision_type":"motivation","task_version":1,"prompt":"Which?","allowed_decisions":[{"label":"A","option_id":"a"}],"scope_refs":["demo"],"requested_by_command_id":"cmd-1","expires_at":null});
    assert_eq!(
        c.write("request_decision", 1, req)["decisions"][0]["status"],
        "pending"
    );
    let result = c.rpc(
        "tools/call",
        json!({"name":"paperspine_resolve_decision","arguments":{}}),
    );
    assert_eq!(result["error"]["code"], -32602);
    assert_eq!(
        c.tool(
            "paperspine_wait_for_task_change",
            json!({"task_id":"paper","after_version":1})
        )["changed"],
        true
    );
    assert_eq!(
        c.tool(
            "paperspine_wait_for_task_change",
            json!({"task_id":"paper","after_version":3})
        )["error"]["code"],
        "version_conflict"
    );
    assert_eq!(
        c.tool(
            "paperspine_recover_operation",
            json!({"task_id":"paper","operation_id":"cmd-1","expected_version":2})
        )["status"],
        "committed"
    );
    let r = c.rpc(
        "resources/read",
        json!({"uri":"paperspine://tasks/paper/summary"}),
    );
    assert!(
        r["result"]["contents"][0]["text"]
            .as_str()
            .unwrap()
            .contains("pending")
    );
    drop(c);
    let mut c = Client::new(d.path(), false);
    let r = c.tool("paperspine_get_task", json!({"task_id":"paper"}));
    assert_eq!(r["task_version"], 2);
    assert_eq!(r["workspace_root"], t["workspace_root"]);
    assert_eq!(
        c.tool(
            "paperspine_list_task_events",
            json!({"task_id":"paper","after_sequence":1})
        )["events"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}
fn zip(path: &Path, name: &str, data: &[u8]) {
    let mut writer = zip::ZipWriter::new(fs::File::create(path).unwrap());
    writer
        .start_file(name, zip::write::SimpleFileOptions::default())
        .unwrap();
    writer.write_all(data).unwrap();
    writer.finish().unwrap();
}
fn publish(id: &str, kind: &str, file: &str) -> Value {
    json!({"artifact_id":id,"artifact_type":kind,"stage":"draft","source":{"relative_path":format!("paper/{file}")}})
}
#[test]
fn reviewed_bytes_must_match_zip() {
    let d = tempfile::tempdir().unwrap();
    let mut c = Client::new(d.path(), false);
    let t = c.create();
    let w = Path::new(t["workspace_root"].as_str().unwrap()).join("paper");
    let text = b"\\section{Test}";
    fs::write(w.join("draft.tex"), text).unwrap();
    let task = c.write("publish_artifact", 1, publish("draft", "tex", "draft.tex"));
    assert_eq!(task["task_version"], 2, "{task}");
    fs::write(w.join("draft.tex"), "new bytes").unwrap();
    let pkg = w.join("package.zip");
    let req = json!({"request":{"task_id":"paper","package_path":"paper/package.zip","required_formats":["tex"]}});
    for (name, bytes, pass) in [
        ("../escape", text.as_slice(), false),
        ("other.tex", b"different".as_slice(), false),
        ("draft.tex", text.as_slice(), true),
    ] {
        zip(&pkg, name, bytes);
        let report = c.tool("paperspine_check_delivery", req.clone());
        assert_eq!(
            report["candidate"]["archive_checks_passed"], pass,
            "{report}"
        );
        assert_eq!(report["task_version"], 2);
    }
    let receipt = c.write(
        "publish_artifact",
        2,
        publish("zip", "delivery_package", "package.zip"),
    );
    assert_eq!(receipt["task_version"], 3, "{receipt}");
    let delivery = json!({"scope":"local_delivery","required_formats":["tex"]});
    assert!(c.write("prepare_delivery", 3, delivery.clone())["error"].is_object());
    let mut reviewer = Client::new(d.path(), true);
    let review = json!({"review_id":"r","reviewed_artifact_ids":["draft"],"reviewer_id":"second","findings":[{"finding_id":"f","severity":"minor","message":"Check wording"}]});
    let res = reviewer.write("submit_review", 3, review);
    assert_eq!(res["task_version"], 4, "{res}");
    assert!(c.write("prepare_delivery", 4, delivery.clone())["error"].is_object());
    assert_eq!(c.write("resolve_finding",4,json!({"finding_id":"f","revision_id":"4","resolution_artifact_ids":["draft"],"explanation":"Wording checked"}))["task_version"],5);
    let complete = c.write("prepare_delivery", 5, delivery);
    assert_eq!(
        complete["readiness"]["local_download_ready"], true,
        "{complete}"
    );
    assert_eq!(complete["readiness"]["submission_ready"], false);
    let new = c.write("publish_artifact", 6, publish("draft2", "tex", "draft.tex"));
    assert_eq!(new["readiness"]["local_download_ready"], false);
    assert_eq!(new["artifacts"][0]["stale"], true);
    assert_eq!(new["delivery_history"].as_array().unwrap().len(), 1);
}
#[test]
fn invalid_sources_and_identity_changes_have_no_effect() {
    let d = tempfile::tempdir().unwrap();
    let mut c = Client::new(d.path(), false);
    let t = c.create();
    let w = Path::new(t["workspace_root"].as_str().unwrap());
    for name in ["../draft.tex", "./s", "C:/private", "a\\b"] {
        assert!(c.write("publish_artifact", 1, publish("a", "tex", name))["error"].is_object());
    }
    let f = w.join("paper/test.tex");
    fs::write(&f, "Hello").unwrap();
    fs::hard_link(&f, w.join("paper/link.tex")).unwrap();
    assert!(c.write("publish_artifact", 1, publish("a", "tex", "link.tex"))["error"].is_object());
    let grant = json!({"grants":[{"grant_id":"unsafe","uri":d.path(),"scope":"read_only"}]});
    assert!(c.write("authorize_materials", 1, grant)["error"].is_object());
    assert!(
        c.write(
            "save_configuration",
            1,
            json!({"allow_external_upload":true})
        )["error"]
            .is_object()
    );
    assert!(c.write("save_configuration", 1, json!({"actor":"user"}))["error"].is_object());
    assert_eq!(
        c.tool("paperspine_get_task", json!({"task_id":"paper"}))["task_version"],
        1
    );
}
#[test]
fn workflow_reopens_and_detects_material_changes() {
    let d = tempfile::tempdir().unwrap();
    let m = tempfile::tempdir().unwrap();
    fs::write(m.path().join("note.txt"), "a").unwrap();
    let mut c = Client::new(d.path(), false);
    let t = c.tool(
        "paperspine5_create_task",
        json!({"command_id":"start","materials_roots":[m.path()],"task_id":"demo"}),
    );
    assert_eq!(t["revision"], 1, "{t}");
    let args = json!({"task_id":"demo","expected_revision":1,"command_id":"bootstrap"});
    let result = c.tool("paperspine5_runner_bootstrap", args);
    assert_eq!(
        result["inventory"][0]["relative_path"], "note.txt",
        "{result}"
    );
    assert_eq!(result["issues"][0]["stage"], "awaiting_configuration");
    let a = json!({"task_id":"demo","expected_revision":2,"command_id":"issue","issue_id":result["issues"][0]["issue_id"],"resume_token":"wrong","answer":{}});
    assert!(c.tool("paperspine5_runner_answer_issue", a)["error"].is_object());
    fs::write(m.path().join("note.txt"), "b").unwrap();
    let err = c.tool(
        "paperspine5_runner_resume",
        json!({"task_id":"demo","expected_revision":2,"command_id":"resume"}),
    );
    assert!(
        err["error"]["message"]
            .as_str()
            .unwrap()
            .contains("materials changed")
    );
}

#[test]
fn same_pipe_wait_does_not_block_the_next_write() {
    let d = tempfile::tempdir().unwrap();
    let mut c = Client::new(d.path(), false);
    c.create();
    c.send(&json!({"jsonrpc":"2.0","id":"watch","method":"tools/call","params":{"name":"paperspine_wait_for_task_change","arguments":{"task_id":"paper","after_version":1,"timeout_seconds":3}}}).to_string());
    c.send(&json!({"jsonrpc":"2.0","id":"change","method":"tools/call","params":{"name":"paperspine_commit_milestone","arguments":{"request":{"task_id":"paper","expected_version":1,"command_id":"commit","payload":{"stage":"research","summary":"measured","artifact_ids":[]}}}}}).to_string());
    let mut replies = [c.receive(), c.receive()];
    replies.sort_by_key(|v| v["id"].to_string());
    assert_eq!(replies[0]["result"]["structuredContent"]["task_version"], 2);
    assert_eq!(replies[1]["result"]["structuredContent"]["changed"], true);
}
#[test]
fn host_views_and_resource_paging() {
    let d = tempfile::tempdir().unwrap();
    let mut c = Client::new(d.path(), false);
    c.create();
    let run = |args: &[&str]| -> Value {
        let o = Command::new(env!("CARGO_BIN_EXE_quilltrace"))
            .arg("host")
            .args(args)
            .arg("--profile-root")
            .arg(d.path())
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        serde_json::from_slice(&o.stdout).unwrap()
    };
    assert_eq!(
        run(&["tools", "--tool", "paperspine_get_task"])["name"],
        "paperspine_get_task"
    );
    let page = run(&[
        "methods",
        "--task-id",
        "paper",
        "--stage",
        "draft",
        "--include-text",
        "--max-lines",
        "2",
    ]);
    assert_eq!(page["resources"][0]["next_start_line"], 3);
    assert_eq!(
        run(&["snapshot", "--task-id", "paper", "--summary"])["task_version"],
        1
    );
    assert_eq!(
        run(&[
            "call",
            "--task-id",
            "paper",
            "--tool",
            "paperspine_get_task",
            "--arguments",
            "{}"
        ])["title"],
        "测试"
    );
}
#[test]
fn stale_figures_require_a_new_decision_and_windows_paths_are_rejected() {
    let d = tempfile::tempdir().unwrap();
    let mut c = Client::new(d.path(), false);
    let t = c.create();
    let w = Path::new(t["workspace_root"].as_str().unwrap()).join("paper");
    fs::create_dir(w.join("figures")).unwrap();
    let svg = w.join("figures/a.svg");
    fs::write(&svg, "<svg/>").unwrap();
    let ask = |v: u64| json!({"decision_id":format!("choose{v}"),"task_version":v,"decision_type":"figure","figure":{"figure_id":"figure1","label":"Fig. 1","reference_note":"Self designed","reference_files":[],"current_files":[],"comparison_files":[],"panel_ids":[]},"prompt":"Use?","allowed_decisions":[{"option_id":"adopt","label":"Use A","files":["paper/figures/a.svg"]}],"scope_refs":["figure1"],"requested_by_command_id":format!("cmd-{v}"),"expires_at":null});
    let mut invalid = ask(1);
    invalid["allowed_decisions"][0]["action"] = json!("reject");
    assert!(c.write("request_decision", 1, invalid)["error"].is_object());
    assert_eq!(c.write("request_decision", 1, ask(1))["task_version"], 2);
    fs::write(&svg, "<svg><title>Revised</title></svg>").unwrap();
    let task = c.write("request_decision", 2, ask(2));
    assert_eq!(task["decisions"][0]["status"], "superseded", "{task}");
    assert_eq!(task["decisions"][1]["status"], "pending");
    zip(&w.join("reserved.zip"), "images/COM1.docx", b"bad");
    assert!(
        c.write(
            "publish_artifact",
            3,
            publish("zip", "delivery_package", "reserved.zip")
        )["error"]
            .is_object()
    );
}
