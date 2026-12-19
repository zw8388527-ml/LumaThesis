//! Compatibility with the original product kernel. The local process owns each write.
use super::*;
use std::io::Cursor;

pub(super) fn tools() -> Vec<Value> {
    let id = json!({"type":"string","pattern":"^[A-Za-z0-9][A-Za-z0-9._:-]{0,127}$"});
    let mut tools = Vec::new();
    for (name, desc) in [
        (
            "command",
            "Rename, set status or configure a task using an expected_revision envelope.",
        ),
        (
            "runner_renew_delegated_grant",
            "Reopen configuration for an expired local grant. This cannot issue a replacement.",
        ),
        (
            "runner_request_revision",
            "Resume the same task using matching user feedback already saved in Web.",
        ),
        (
            "runner_answer_host_materialized_stage",
            "Bind local canonical manuscript files, reviewed pages or an existing accepted manuscript for local packaging.",
        ),
    ] {
        let mut props = json!({"task_id":id});
        let mut required = vec!["task_id"];
        if name == "command" {
            props["envelope"] = json!({"type":"object","required":["task_id","command_id","command_type","expected_revision","payload"],"properties":{
                "command_type":{"enum":["task.rename","task.configure","task.set_status"]},"command_id":id,"task_id":id,
                "expected_revision":{"type":"integer","minimum":0},"payload":{"type":"object"}}});
            required.push("envelope");
        } else {
            props["command_id"] = id.clone();
            props["expected_revision"] = json!({"type":"integer","minimum":0});
            required.extend(["command_id", "expected_revision"]);
            if name == "runner_request_revision" {
                props["scope"] = json!({"enum":["manuscript","figures","figure_mapping","all"]});
                props["feedback"] = json!({"type":"string","minLength":1,"maxLength":8000});
                required.extend(["scope", "feedback"]);
            }
            if name == "runner_answer_host_materialized_stage" {
                props["issue_id"] = id.clone();
                props["resume_token"] = json!({"type":"string","minLength":1});
                props["answer"] = json!({"type":"object","required":["contract","task_id","expected_revision","issue_id","stage","payload","external_action_authorized"]});
                props["subject"] = json!({"type":"object"});
                props["review"] = json!({"type":["object","null"]});
                required.extend(["issue_id", "resume_token", "answer", "review"]);
            }
        }
        tools.push(json!({"name":format!("quilltrace5_{name}"),"description":desc,"inputSchema":{"type":"object","additionalProperties":false,"required":required,"properties":props}}));
    }
    tools
}

pub(super) fn command(s: &Service, args: &Value) -> Result<Value> {
    let envelope = &args["envelope"];
    let id = identifier(field(args, "task_id")?)?;
    ensure!(envelope["task_id"] == id, "task_id mismatch");
    ensure!(
        envelope.get("writer_id").is_none(),
        "COMMAND_WRITER_SPOOFED: writer_id belongs to the runtime"
    );
    ensure!(
        envelope
            .get("contract")
            .is_none_or(|c| crate::compat::marker(c, "quilltrace5.command-envelope"))
            && envelope.get("schema_version").is_none_or(|v| v == "1.0"),
        "unsupported envelope"
    );
    ensure!(
        envelope
            .get("external_action_authorized")
            .is_none_or(|v| v == false),
        "external actions forbidden"
    );
    if let Some(a) = envelope.get("actor") {
        ensure!(
            a.is_object() && a.get("authority_kind").is_none() && a.get("authority").is_none(),
            "untrusted authority"
        );
    }
    let mut p = envelope["payload"].clone();
    ensure!(p.is_object(), "missing command payload");
    let op = match field(envelope, "command_type")? {
        "task.rename" => "rename",
        "task.set_status" => "set_status",
        "task.configure" => {
            p = p["configuration"].clone();
            "save_configuration"
        }
        _ => bail!("unsupported kernel command; use typed runner tools"),
    };
    let req = json!({"task_id":id,"command_id":field(envelope,"command_id")?,"expected_version":envelope["expected_revision"],"payload":p,"envelope_hash":hash(serde_json::to_vec(envelope)?)});
    let result = s.call(&format!("quilltrace_{op}"), json!({"request":req}), false)?;
    Ok(
        json!({"status":"PASS","task_id":id,"revision":result["revision"],"command_id":req["command_id"],"replayed":result["replayed"]==true,"task":result}),
    )
}

pub(super) fn bind_grant(t: &mut Value, p: &Value) -> Result<()> {
    let stage = field(t, "runner_stage")?;
    ensure!(
        stage == "awaiting_configuration" || stage == "awaiting_research",
        "grant requires a fresh configuration"
    );
    ensure!(
        p["explicit_user_grant"] == true,
        "explicit local confirmation required"
    );
    let minutes = p["minutes"]
        .as_i64()
        .filter(|m| (1..=1440).contains(m))
        .context("duration must be 1..1440 minutes")?;
    let classes = rows(p, "decision_classes");
    ensure!(
        !classes.is_empty()
            && classes
                .iter()
                .enumerate()
                .all(|(i, c)| !classes[..i].contains(c))
            && classes.iter().all(|c| matches!(
                c.as_str(),
                Some(
                    "contribution_selection"
                        | "motivation_selection"
                        | "non_author_local_target_adaptation"
                        | "figure_keep_or_transform"
                        | "figure_omit"
                        | "figure_supplement"
                )
            )),
        "invalid local decision class"
    );
    ensure!(
        t["configuration"]["requested_scope"] != "submission_package",
        "submission excluded"
    );
    let now = Utc::now();
    let user = json!({"actor_id":"local-web-user","surface":"web","authority_kind":"authenticated_local_user_session"});
    let confirmation = hash(serde_json::to_vec(&(
        p,
        &t["task_id"],
        &t["revision"],
        &t["material_snapshot_sha256"],
    ))?);
    let grant = json!({"contract":"quilltrace5.local-delegation-grant","schema_version":"1.0","grant_id":uuid(),
      "task_id":t["task_id"],"material_snapshot_sha256":t["material_snapshot_sha256"],"decision_classes":classes,
      "requested_scope":t["configuration"]["requested_scope"].as_str().unwrap_or("local_delivery"),
      "granted_at":now.to_rfc3339(),"expires_at":(now+chrono::Duration::minutes(minutes)).to_rfc3339(),
      "reversible":true,"explicit_user_grant":true,"confirmation_scope":"delegated_local_test.initial",
      "user_confirmation_sha256":confirmation,"granting_actor":user,"authority_attestation_sha256":hash(serde_json::to_vec(&(&user,&confirmation))?),
      "external_action_authorized":false});
    t["local_grant"] = grant;
    Ok(())
}
pub(super) fn revoke(t: &mut Value) -> Result<()> {
    if t["configuration"]["interaction"]["mode"] == "delegated_local_test" {
        t["configuration"]["interaction"] = json!({"mode":"guided","grant":null});
    }
    if t["local_grant"].is_object() {
        let mut grant = t["local_grant"].take();
        grant["retired_at"] = json!(stamp());
        if !t["grant_history"].is_array() {
            t["grant_history"] = json!([]);
        }
        records(t, "grant_history")?.push(grant);
    }
    Ok(())
}
pub(super) fn renew(t: &mut Value) -> Result<()> {
    let grant = &t["local_grant"];
    ensure!(
        chrono::DateTime::parse_from_rfc3339(field(grant, "expires_at")?)? <= Utc::now(),
        "grant is still active"
    );
    ensure!(
        grant["task_id"] == t["task_id"]
            && grant["material_snapshot_sha256"] == t["material_snapshot_sha256"]
            && runner::inventory(t)? == t["inventory"],
        "material snapshot changed"
    );
    revoke(t)?;
    t["configuration_origin"] = Value::Null;
    t["contribution_decision"] = Value::Null;
    runner::issue(t, "awaiting_configuration");
    Ok(())
}
pub(super) fn check_grant(t: &Value, class: &str) -> Result<()> {
    let grant = &t["local_grant"];
    ensure!(
        grant["task_id"] == t["task_id"]
            && grant["material_snapshot_sha256"] == t["material_snapshot_sha256"]
            && grant["explicit_user_grant"] == true
            && rows(grant, "decision_classes").iter().any(|c| c == class),
        "no applicable local grant"
    );
    ensure!(
        chrono::DateTime::parse_from_rfc3339(field(grant, "expires_at")?)? > Utc::now(),
        "grant expired"
    );
    ensure!(runner::inventory(t)? == t["inventory"], "materials changed");
    Ok(())
}

fn current(t: &Value) -> Vec<Value> {
    rows(t, "artifacts")
        .iter()
        .filter(|a| {
            a["stale"] != true
                && matches!(
                    a["artifact_type"].as_str(),
                    Some("pdf" | "docx" | "tex" | "figure" | "bibliography")
                )
        })
        .map(|a| a["artifact_id"].clone())
        .collect()
}

fn verify_manuscript(db: &Connection, t: &Value) -> Result<()> {
    for kind in ["tex", "pdf", "docx"] {
        let a = files::artifact(t, &t["canonical_files"][kind]["artifact_id"])?;
        let source = files::read(t, &a["source"])?;
        ensure!(
            a["sha256"] == t["canonical_files"][kind]["sha256"]
                && files::verified(db, t, a)? == source,
            "stale {kind} bytes"
        );
    }
    Ok(())
}

fn collect_pages(t: &Value, p: &Value) -> Result<Value> {
    let mut bindings = json!({});
    for lane in ["pdf", "word"] {
        let list = rows(&p["host_review_pages"], lane);
        ensure!(
            !list.is_empty() && list.len() <= 1024,
            "expected 1..1024 review pages per surface"
        );
        let mut hashes = json!({});
        for path in list {
            let rel = path.as_str().context("invalid page path")?;
            let content = files::read(t, &json!({"relative_path":rel}))?;
            ensure!(
                files::media(&content, "figure")? == "image/png"
                    && content.len() > 24
                    && content[12..16] == *b"IHDR",
                "review requires rendered PNGs"
            );
            ensure!(hashes.get(rel).is_none(), "duplicate page");
            hashes[rel] = json!(hash(content));
        }
        bindings[lane] = hashes;
    }
    Ok(bindings)
}

fn canonical_paths(p: &Value) -> Result<[(&'static str, &str); 3]> {
    let paths = &p["host_canonical_files"]["files"];
    Ok([
        ("tex", field(paths, "source")?),
        ("pdf", field(paths, "pdf")?),
        ("docx", field(paths, "word")?),
    ])
}
pub(super) fn review_subject(t: &Value, p: &Value) -> Result<Value> {
    let mut bindings = json!({});
    if t["runner_stage"] == "awaiting_canonical" {
        for (kind, path) in canonical_paths(p)? {
            ensure!(
                path.to_ascii_lowercase().ends_with(&format!(".{kind}")),
                "extension mismatch"
            );
            let bytes = files::read(t, &json!({"relative_path":path}))?;
            files::media(&bytes, kind)?;
            if kind == "tex" {
                let source = std::str::from_utf8(&bytes)?;
                ensure!(
                    source.contains("\\begin{document}") && source.contains("\\end{document}"),
                    "invalid TeX document"
                );
            } else if kind == "pdf" {
                ensure!(bytes.windows(5).any(|w| w == b"%%EOF"), "truncated PDF");
            }
            bindings[kind] = json!(hash(bytes));
        }
    } else {
        bindings["pages"] = collect_pages(t, p)?;
        bindings["canonical_files"] = t["canonical_files"].clone();
    }
    bindings["published"] = json!(current(t));
    Ok(bindings)
}

fn package(db: &Connection, t: &mut Value, command: &str) -> Result<()> {
    verify_manuscript(db, t)?;
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut manifest = json!({"task_id":t["task_id"],"revision":t["revision"],"files":{},"external_action_authorized":false});
    let mut total = 0;
    let mut formats = Vec::new();
    for id in current(t) {
        let a = files::artifact(t, &id)?;
        let name = field(a, "file_name")?;
        ensure!(
            manifest["files"].get(name).is_none(),
            "duplicate delivery filename {name}"
        );
        let kind = field(a, "artifact_type")?;
        let fmt = if kind == "figure" { "figures" } else { kind };
        if !formats.iter().any(|s| s == fmt) {
            formats.push(fmt.to_owned());
        }
        let bytes = files::verified(db, t, a)?;
        total += bytes.len();
        ensure!(total <= 128 << 20, "package exceeds limit");
        manifest["files"][name] = a["sha256"].clone();
        zip.start_file(name, opts)?;
        zip.write_all(&bytes)?;
    }
    zip.start_file("quilltrace-manifest.json", opts)?;
    serde_json::to_writer_pretty(&mut zip, &manifest)?;
    let archive = zip.finish()?.into_inner();
    let id = format!("delivery-{}", &hash(command)[..20]);
    files::store_data(
        db,
        t,
        &json!({"artifact_id":id,"artifact_type":"delivery_package","stage":"delivery","package_scope":"local_workspace"}),
        archive,
        "delivery.zip",
    )?;
    files::prepare(
        db,
        t,
        &json!({"scope":"local_delivery","required_formats":formats}),
    )?;
    runner::issue(t, "target_package_ready");
    Ok(())
}

pub(super) fn materialize(
    s: &Service,
    db: &Connection,
    t: &mut Value,
    req: &Value,
) -> Result<&'static str> {
    runner::validate_issue(t, req)?;
    let answer = &req["answer"];
    let stage = field(answer, "stage")?;
    let p = &answer["payload"];
    let command = field(req, "command_id")?;
    ensure!(
        answer["contract"] == "quilltrace5.academic-stage-answer"
            && answer["schema_version"] == "1.0"
            && answer["external_action_authorized"] == false
            && answer["task_id"] == t["task_id"]
            && answer["issue_id"] == req["issue_id"]
            && answer["stage"] == t["runner_stage"]
            && answer["expected_revision"] == t["revision"]
            && p.is_object(),
        "stale or invalid host answer"
    );
    identifier(field(answer, "answer_id")?)?;
    reject_identity(p)?;
    ensure!(
        !rows(t, "decisions")
            .iter()
            .any(|d| d["status"] == "pending"),
        "pending decisions"
    );
    let review = &req["review"];
    if stage == "awaiting_package" {
        ensure!(
            review.is_null() && *p == json!({"requested_scope":"local_delivery"}),
            "only local delivery supported"
        );
        ensure!(
            t["last_surface_review"]["decision"] == "pass",
            "independent review missing"
        );
        let pages = &t["stage_answers"]["awaiting_review"]["payload"];
        ensure!(
            collect_pages(t, pages)? == t["last_surface_review"]["subject"]["pages"],
            "review pages changed"
        );
        package(db, t, command)?;
        t["stage_answers"][stage] = answer.clone();
        return Ok("delivery.ready");
    }
    let reviewer = s
        .reviewer
        .as_deref()
        .context("forbidden: independent reviewer required")?;
    runner::validate(include_str!("host-independent-review.schema.json"), review)?;
    ensure!(
        review["task_id"] == t["task_id"]
            && review["revision"] == t["revision"]
            && review["issue_id"] == req["issue_id"]
            && review["stage"] == stage,
        "unbound review"
    );
    ensure!(
        !field(review, "summary")?.trim().is_empty()
            && !rows(p, "producer_ids").iter().any(|v| v == reviewer),
        "invalid reviewer"
    );
    let pass = review["decision"] == "pass";
    ensure!(
        pass == rows(review, "objections").is_empty(),
        "objections conflict with review decision"
    );
    if pass {
        ensure!(
            !rows(review, "target_rule_findings")
                .iter()
                .any(|f| f["status"] == "unsatisfied"),
            "unresolved target findings"
        );
    }
    let subject = review_subject(t, p)?;
    ensure!(
        req.get("subject").is_none_or(|v| v == &subject),
        "reviewed files changed"
    );
    let mut bound = review.clone();
    bound["subject"] = subject.clone();
    bound["reviewer_id"] = json!(reviewer);
    let prefix = &hash(command)[..20];
    if stage == "awaiting_canonical" {
        if pass {
            let mut files = json!({});
            for (kind, path) in canonical_paths(p)? {
                let id = format!("canonical-{prefix}-{kind}");
                files::publish(
                    db,
                    t,
                    &json!({"artifact_id":id,"artifact_type":kind,"source":{"relative_path":path},"sha256":subject[kind],"stage":"draft"}),
                )?;
                files[kind] = json!({"artifact_id":id,"sha256":subject[kind]});
            }
            t["canonical_files"] = files;
            t["last_surface_review"] = Value::Null;
        }
        runner::issue(
            t,
            if pass {
                "awaiting_review"
            } else {
                "awaiting_canonical"
            },
        );
    } else {
        ensure!(stage == "awaiting_review", "unsupported host stage");
        verify_manuscript(db, t)?;
        let review_payload = json!({"review_id":format!("review-{prefix}"),"reviewer_id":reviewer,
            "reviewed_artifact_ids":current(t),"decision":review["decision"],"findings":[],"surface_review":bound});
        s.apply(db, t, "submit_review", req, &review_payload, false)?;
        t["last_surface_review"] = bound.clone();
        runner::issue(
            t,
            if pass {
                "awaiting_package"
            } else {
                "awaiting_canonical"
            },
        );
    }
    if !t["host_reviews"].is_array() {
        t["host_reviews"] = json!([]);
    }
    records(t, "host_reviews")?.push(bound);
    t["stage_answers"][stage] = answer.clone();
    Ok(if pass {
        "runner.host_stage_accepted"
    } else {
        "runner.revision_required"
    })
}

#[cfg(test)]
mod tests;
