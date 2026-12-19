//! MCP stdio transport. No prompts, diagnostics or browser URLs are printed on stdout.
use super::*;
use std::io::BufRead;
use std::sync::LazyLock;
static DEFS: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("payloads.json")).expect("bundled contracts")
});
const COMMANDS: &[(&str, &str, &str)] = &[
    (
        "open_task",
        "openTask",
        "Create or resume a local paper task.",
    ),
    (
        "authorize_materials",
        "authorizeMaterials",
        "Grant read-only access to explicit local directories.",
    ),
    (
        "save_configuration",
        "",
        "Merge a configuration patch. Agent settings do not constitute user approval.",
    ),
    (
        "commit_milestone",
        "commitMilestone",
        "Record an already completed research or writing stage.",
    ),
    (
        "bind_evidence",
        "bindEvidence",
        "Link a claim to evidence and its locator.",
    ),
    (
        "request_decision",
        "requestDecision",
        "Ask the user to choose in Web. Do not infer consent from a version change.",
    ),
    (
        "publish_artifact",
        "publishArtifact",
        "Import and hash actual bytes from paper/ or a read-only grant.",
    ),
    (
        "submit_review",
        "submitReview",
        "Submit an independent review of current artifact hashes.",
    ),
    (
        "resolve_finding",
        "resolveFinding",
        "Resolve one finding against the current revision.",
    ),
    (
        "prepare_delivery",
        "prepareDelivery",
        "Verify an existing published ZIP and independent review. Local delivery only.",
    ),
];
const RUNNER: &[(&str, &str)] = &[
    ("bootstrap", "bootstrap"),
    ("materials", "add_materials"),
    ("resume", "resume"),
    ("figure_candidates", "register_figure_candidate"),
    ("final_mappings", "register_final_mapping"),
    ("answer_issue", "answer_issue"),
    ("academic_answer", "answer_academic_stage"),
    ("confirm_contribution", "confirm_contribution"),
];
const RESOURCES: &[&str] = &[
    "summary",
    "materials",
    "evidence",
    "manuscript",
    "review",
    "delivery",
];

fn payload_schema(key: &str) -> Value {
    if key.is_empty() {
        return serde_json::from_str(include_str!("configuration.schema.json"))
            .expect("configuration schema");
    }
    let mut s = DEFS[key].clone();
    // Use only the local leaf definitions referenced by the domain payloads.
    s["$defs"] = json!({"safeId":DEFS["safeId"],"stage":DEFS["stage"],"sha256":DEFS["sha256"]});
    s
}
pub(super) fn validate(op: &str, p: &Value) -> Result<()> {
    if let Some((_, key, _)) = COMMANDS
        .iter()
        .chain([
            &("resolve_decision", "resolveDecision", ""),
            &("request_revision", "requestRevision", ""),
        ])
        .find(|c| c.0 == op)
    {
        let schema = payload_schema(key);
        let validator = jsonschema::validator_for(&schema)
            .map_err(|e| anyhow::anyhow!("invalid bundled schema: {e}"))?;
        if let Err(err) = validator.validate(p) {
            bail!("validation_failed at {}: {err}", err.instance_path);
        }
    }
    Ok(())
}
fn object(props: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":props,"required":required,"additionalProperties":false})
}
fn add(list: &mut Vec<Value>, name: &str, desc: &str, input: Value, readonly: bool) {
    list.push(json!({"name":name,"description":desc,"inputSchema":input,
        "annotations":{"readOnlyHint":readonly,"destructiveHint":false,"openWorldHint":false}}));
}
fn catalog(reviewer: bool) -> Vec<Value> {
    let mut tools = Vec::new();
    let id = &DEFS["safeId"];
    let number = json!({"type":"integer","minimum":0});
    let string = json!({"type":"string","minLength":1});
    let root = json!({"type":"array","items":string});
    let task = object(json!({"task_id":id}), &["task_id"]);
    let blank = object(json!({}), &[]);
    for &(op, key, desc) in COMMANDS {
        if op == "submit_review" && !reviewer {
            continue;
        }
        let mut payload = payload_schema(key);
        let defs = payload.as_object_mut().unwrap().remove("$defs");
        let input = object(
            json!({"task_id":id,"command_id":id,"expected_version":number,"schema_version":{"enum":["1.0","1.1"]},"payload":payload,"external_action_authorized":{"const":false}}),
            &["task_id", "command_id", "expected_version", "payload"],
        );
        let mut schema = object(json!({"request":input}), &["request"]);
        if let Some(defs) = defs {
            schema["$defs"] = defs;
        }
        add(&mut tools, &format!("quilltrace_{op}"), desc, schema, false);
    }
    for (name, desc, input) in [
        (
            "quilltrace_get_task",
            "Read the current task including workspace_root.",
            task.clone(),
        ),
        (
            "quilltrace_list_tasks",
            "List tasks in the configured profile.",
            blank.clone(),
        ),
        (
            "quilltrace_list_task_events",
            "List ordered events after a sequence number.",
            object(json!({"task_id":id,"after_sequence":number}), &["task_id"]),
        ),
        (
            "quilltrace_wait_for_task_change",
            "Wait for a newer version. Check the actual decision before continuing.",
            object(
                json!({"task_id":id,"after_version":number,"timeout_seconds":{"type":"number","minimum":1,"maximum":50,"default":30}}),
                &["task_id", "after_version"],
            ),
        ),
        (
            "quilltrace_recover_operation",
            "Look up an atomic operation by its command ID. Replay missing commands unchanged.",
            object(
                json!({"task_id":id,"operation_id":id,"expected_version":number}),
                &["task_id", "operation_id", "expected_version"],
            ),
        ),
        (
            "quilltrace_check_delivery",
            "Check candidate ZIP contents without publishing.",
            object(
                json!({"request":object(json!({"task_id":id,"package_path":string,"required_formats":DEFS["prepareDelivery"]["properties"]["required_formats"]}),&["task_id","package_path","required_formats"])}),
                &["request"],
            ),
        ),
        (
            "quilltrace_get_runner_snapshot",
            "Read the active issue and revision.",
            task.clone(),
        ),
        (
            "quilltrace5_health",
            "Report the local service version.",
            blank.clone(),
        ),
        (
            "quilltrace5_get_task",
            "Read the task projection.",
            task.clone(),
        ),
        (
            "quilltrace5_list_tasks",
            "List tasks by status.",
            object(json!({"status":string}), &[]),
        ),
        (
            "quilltrace5_runner_snapshot",
            "Inspect the local workflow.",
            task.clone(),
        ),
        (
            "quilltrace5_readiness",
            "Read local delivery readiness.",
            object(json!({"task_id":id,"revision":number}), &["task_id"]),
        ),
        (
            "quilltrace5_list_artifacts",
            "List verified objects.",
            object(
                json!({"task_id":id,"revision":number,"artifact_type":string}),
                &["task_id"],
            ),
        ),
        (
            "quilltrace5_workspace_status",
            "Check local Web status.",
            blank.clone(),
        ),
    ] {
        add(&mut tools, name, desc, input, true);
    }
    let import = object(
        json!({"job_path":string,"command_id":id,"title":string,"task_id":id,"description":string,"host":string}),
        &["command_id", "job_path"],
    );
    add(
        &mut tools,
        "quilltrace_import_legacy_task",
        "Import an explicit legacy job snapshot.",
        object(json!({"request":import}), &["request"]),
        false,
    );
    add(
        &mut tools,
        "quilltrace5_import_legacy_task",
        "Import a read-only job snapshot.",
        import,
        false,
    );
    add(
        &mut tools,
        "quilltrace5_create_task",
        "Open a task with local material roots.",
        object(
            json!({"materials_roots":root,"command_id":id,"title":string,"task_id":id,"host":string}),
            &["command_id", "materials_roots"],
        ),
        false,
    );
    add(
        &mut tools,
        "quilltrace5_open_product_workspace",
        "Start or open the local Web workbench.",
        object(json!({"task_id":id}), &[]),
        false,
    );
    add(
        &mut tools,
        "quilltrace5_stop_workspace",
        "Stop this profile's local Web workbench.",
        object(json!({"close_kernel":{"type":"boolean"}}), &[]),
        false,
    );
    for &(new, old) in RUNNER {
        let mut props = json!({"task_id":id,"command_id":id,"expected_revision":number});
        let mut required = vec!["task_id", "command_id", "expected_revision"];
        match new {
            "materials" => {
                props["materials_roots"] = root.clone();
                required.push("materials_roots");
            }
            "answer_issue" | "academic_answer" => {
                props["issue_id"] = id.clone();
                props["resume_token"] = string.clone();
                props["answer"] = json!({"type":"object"});
                required.extend(["issue_id", "resume_token", "answer"]);
            }
            "figure_candidates" | "final_mappings" => {
                props["registration"] = json!({"type":"object"});
                required.push("registration");
            }
            "confirm_contribution" => {
                props["decision_id"] = id.clone();
                required.push("decision_id");
            }
            _ => {}
        }
        let input = object(props, &required);
        add(
            &mut tools,
            &format!("quilltrace_runner_{new}"),
            &format!("Local workflow {new}. Use the latest revision and issue."),
            object(json!({"request":input}), &["request"]),
            false,
        );
        if new != "confirm_contribution" {
            add(
                &mut tools,
                &format!("quilltrace5_runner_{old}"),
                &format!("Local workflow {old}."),
                input,
                false,
            );
        }
    }
    let resolution = object(
        json!({"decision_id":id,"option_id":id,"reason":string,"grant_id":id}),
        &["decision_id", "option_id", "reason", "grant_id"],
    );
    let apply = object(
        json!({"task_id":id,"command_id":id,"expected_version":number,"payload":resolution}),
        &["task_id", "command_id", "expected_version", "payload"],
    );
    add(
        &mut tools,
        "quilltrace_apply_delegation",
        "Resolve an allowed local decision with a current, explicit Web grant. Author confirmations excluded.",
        object(json!({"request":apply}), &["request"]),
        false,
    );
    let job_id = json!({"type":"string","pattern":"^[a-zA-Z0-9][a-zA-Z0-9_-]{0,47}$"});
    let job = object(
        json!({"job_id": job_id,"config":{"type":"object","required":["figures"],"description":"FigMirror config with project-relative sources and figure definitions. See FIGURES.md."}}),
        &["job_id", "config"],
    );
    let generate = object(
        json!({"task_id":id,"command_id":id,"expected_version":number,"payload":job}),
        &["task_id", "command_id", "expected_version", "payload"],
    );
    add(
        &mut tools,
        "quilltrace_generate_figures",
        "Draw and rank local figure candidates in a new paper subdirectory. Does not approve or alter the manuscript.",
        object(json!({"request":generate}), &["request"]),
        false,
    );
    add(
        &mut tools,
        "quilltrace_rank_figures",
        "Recompute the ranking and check source bindings for a task figure job.",
        object(
            json!({"task_id":id,"job_id":job_id}),
            &["task_id", "job_id"],
        ),
        true,
    );
    add(
        &mut tools,
        "quilltrace_audit_journal",
        "Check journal rules against task files. Use workspace-relative paths under paper/.",
        object(
            json!({"task_id":id,"profile":string,"manuscript":string,"phase":{"enum":["writing","final"],"default":"writing"},"plan":string,"rendered_pdf":string}),
            &["task_id", "profile", "manuscript"],
        ),
        true,
    );
    let layout = object(
        json!({"job_id":job_id,"layout":string,"manuscript":string}),
        &["job_id", "layout", "manuscript"],
    );
    let layout_request = object(
        json!({"task_id":id,"command_id":id,"expected_version":number,"payload":layout}),
        &["task_id", "command_id", "expected_version", "payload"],
    );
    add(
        &mut tools,
        "quilltrace_layout_journal",
        "Apply a local journal template to a TeX source under paper/. Creates a separate draft and receipt without running TeX.",
        object(json!({"request":layout_request}), &["request"]),
        false,
    );
    add(
        &mut tools,
        "quilltrace_check_journal_layout",
        "Check journal layout rules and optionally match a layout receipt. All paths are relative to the task workspace under paper/.",
        object(
            json!({"task_id":id,"layout":string,"manuscript":string,"receipt":string}),
            &["task_id", "layout", "manuscript"],
        ),
        true,
    );
    tools.extend(kernel::tools());
    tools.extend(legacy_api::tools());
    for tool in &mut tools {
        if let Some(name) = tool["name"].as_str().map(str::to_owned)
            && name.starts_with("quilltrace5_")
        {
            let props = &mut tool["inputSchema"]["properties"];
            props["user_data_root"] = json!({"type":"string","description":"Must match the current profile. Omit in normal use."});
            if name.starts_with("quilltrace5_runner_") {
                props["actor"] = json!({"type":"object","required":["actor_id","surface"],"properties":{"actor_id":id,"surface":string},"description":"Compatibility metadata only, ignored for authorization."});
            }
        }
    }
    tools
}
static TOOLS: LazyLock<Vec<Value>> = LazyLock::new(|| catalog(false));
static REVIEW: LazyLock<Vec<Value>> = LazyLock::new(|| catalog(true));
pub(super) fn tools(reviewer: bool) -> &'static [Value] {
    if reviewer { &REVIEW } else { &TOOLS }
}
pub(super) fn enabled(name: &str, reviewer: bool) -> bool {
    tools(reviewer).iter().any(|t| t["name"] == name)
}
pub(super) fn runner_alias(op: &str) -> Option<&'static str> {
    RUNNER.iter().find(|c| c.1 == op).map(|c| c.0)
}

fn resource(s: &Service, uri: &str) -> Result<Value> {
    let (id, k) = uri
        .strip_prefix("quilltrace://tasks/")
        .and_then(|v| v.split_once('/'))
        .context("invalid URI")?;
    let t = task(&s.db()?, identifier(id)?)?;
    let keys: &[&str] = match k {
        "summary" => &[
            "title",
            "workspace_root",
            "stage",
            "status",
            "milestones",
            "decisions",
            "configuration",
            "issues",
        ],
        "materials" => &["material_grants", "inventory"],
        "evidence" => &["evidence_links"],
        "manuscript" => &[
            "artifacts",
            "feedback",
            "last_figure_job",
            "last_journal_layout",
        ],
        "review" => &["reviews", "findings"],
        "delivery" => &["delivery", "readiness"],
        _ => bail!("unknown resource"),
    };
    let mut v = json!({"task_id":id,"task_version":t["task_version"]});
    for key in keys {
        v[key] = t[key].clone();
    }
    Ok(json!({"contents":[{"uri":uri,"mimeType":"application/json","text":v.to_string()}]}))
}
fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}
fn respond(s: &Service, msg: Value, initialized: &mut bool) -> Option<Value> {
    let id = &msg["id"];
    if msg["jsonrpc"] != "2.0"
        || !msg["method"].is_string()
        || !(id.is_null() || id.is_number() || id.is_string())
    {
        return Some(error(&Value::Null, -32600, "Invalid Request"));
    }
    msg.get("id")?;
    let method = msg["method"].as_str()?;
    let p = &msg["params"];
    if !p.is_null() && !p.is_object() {
        return Some(error(id, -32602, "Invalid params"));
    }
    let value = match method {
        "initialize" => {
            let protocol = p["protocolVersion"]
                .as_str()
                .filter(|v| {
                    matches!(
                        *v,
                        "2024-11-05" | "2025-03-26" | "2025-06-18" | "2025-11-25"
                    )
                })
                .unwrap_or("2025-11-25");
            *initialized = true;
            json!({"protocolVersion":protocol,"capabilities":{"tools":{"listChanged":false},"resources":{"subscribe":false,"listChanged":false}},"serverInfo":{"name":"QuillTrace","version":env!("CARGO_PKG_VERSION")}})
        }
        "ping" => json!({}),
        _ if !*initialized => return Some(error(id, -32002, "Initialize first")),
        "tools/list" => json!({"tools":tools(s.reviewer.is_some())}),
        "resources/list" => json!({"resources":[]}),
        "resources/templates/list" => {
            json!({"resourceTemplates":RESOURCES.iter().map(|k|json!({"name":k,"uriTemplate":format!("quilltrace://tasks/{{task_id}}/{k}"),"mimeType":"application/json"})).collect::<Vec<_>>()})
        }
        "resources/read" => match resource(s, p["uri"].as_str().unwrap_or_default()) {
            Ok(v) => v,
            Err(e) => return Some(error(id, -32002, &e.to_string())),
        },
        "tools/call" => {
            let name = p["name"].as_str().unwrap_or_default();
            let args = p.get("arguments").cloned().unwrap_or(json!({}));
            if !enabled(name, s.reviewer.is_some()) || !args.is_object() {
                return Some(error(id, -32602, "Unknown tool or invalid arguments"));
            }
            let (data, failed) = match s.invoke(name, args) {
                Ok(v) => (v, false),
                Err(e) => {
                    let msg = format!("{e:#}");
                    let code = match msg.split(':').next().unwrap_or_default() {
                        k @ ("version_conflict"
                        | "not_found"
                        | "forbidden"
                        | "idempotency_conflict") => k,
                        _ => "validation_failed",
                    };
                    (
                        json!({"error":{"code":code,"message":msg,"retryable":code=="version_conflict"}}),
                        true,
                    )
                }
            };
            json!({"content":[{"type":"text","text":data.to_string()}],"structuredContent":data,"isError":failed})
        }
        _ => return Some(error(id, -32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":value}))
}
fn emit(reply: &Value) -> Result<()> {
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, reply)?;
    writeln!(out)?;
    out.flush()?;
    Ok(())
}
pub(super) fn stdio(s: &Service) -> Result<()> {
    // Keep long polls off the command loop. A client may send its next write on
    // this same pipe, and responses are matched by JSON-RPC ID.
    std::thread::scope(|scope| {
        const LIMIT: u64 = 8 * 1024 * 1024;
        let mut input = io::stdin().lock();
        let mut ready = false;
        let mut waits = Vec::<std::thread::ScopedJoinHandle<'_, Result<()>>>::new();
        loop {
            let mut line = Vec::new();
            if input
                .by_ref()
                .take(LIMIT + 1)
                .read_until(b'\n', &mut line)?
                == 0
            {
                break;
            }
            if line.len() as u64 > LIMIT {
                if !line.ends_with(b"\n") {
                    input.skip_until(b'\n')?;
                }
                emit(&error(&Value::Null, -32600, "Request too large"))?;
                continue;
            }
            let Ok(msg) = serde_json::from_slice::<Value>(&line) else {
                emit(&error(&Value::Null, -32700, "Parse error"))?;
                continue;
            };
            if ready
                && msg["method"] == "tools/call"
                && msg["params"]["name"] == "quilltrace_wait_for_task_change"
                && msg.get("id").is_some()
            {
                while let Some(i) = waits.iter().position(|job| job.is_finished()) {
                    waits
                        .swap_remove(i)
                        .join()
                        .map_err(|_| anyhow::anyhow!("wait failed"))??;
                }
                if waits.len() >= 16 {
                    emit(&error(&msg["id"], -32000, "Too many outstanding waits"))?;
                    continue;
                }
                waits.push(scope.spawn(move || {
                    let mut initialized = true;
                    if let Some(reply) = respond(s, msg, &mut initialized) {
                        emit(&reply)?;
                    }
                    Ok(())
                }));
            } else if let Some(reply) = respond(s, msg, &mut ready) {
                emit(&reply)?;
            }
        }
        for handle in waits {
            handle
                .join()
                .map_err(|_| anyhow::anyhow!("wait failed"))??;
        }
        Ok(())
    })
}
