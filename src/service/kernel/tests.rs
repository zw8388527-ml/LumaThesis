//! Exercise the real tool dispatcher, two independent service handles, disk and SQLite.
use super::*;
use base64::Engine;
use clap::Parser;
use tempfile::TempDir;

const TASK: &str = "trial";
const HOST: &str = "lumathesis5_runner_answer_host_materialized_stage";
const RENEW: &str = "lumathesis5_runner_renew_delegated_grant";
const REVISION: &str = "lumathesis5_runner_request_revision";

fn service(dir: &Path, reviewer: bool) -> Result<Service> {
    let mut args = vec![
        "lumathesis",
        "mcp",
        "--profile-root",
        dir.to_str().context("UTF-8 path")?,
    ];
    if reviewer {
        args.extend(["--reviewer-id", "reviewer"]);
    }
    let crate::Action::Service(Commands::Mcp(profile)) = crate::Cli::try_parse_from(args)?.command
    else {
        unreachable!()
    };
    Service::new(profile)
}

fn bootstrap() -> Result<(TempDir, Service, Value)> {
    let dir = tempfile::tempdir()?;
    let materials = dir.path().join("original");
    fs::create_dir(&materials)?;
    fs::write(
        materials.join("pairs.csv"),
        include_bytes!("../../../examples/pairs.csv"),
    )?;
    let s = service(&dir.path().join("workspace"), false)?;
    let task = s.invoke(
        "lumathesis5_create_task",
        json!({"command_id":"open","task_id":TASK,
        "title":"Paired observations","materials_roots":[materials]}),
    )?;
    let task = s.invoke(
        "lumathesis5_runner_bootstrap",
        json!({"command_id":"bootstrap",
        "task_id":TASK,"expected_revision":task["revision"]}),
    )?;
    assert_eq!(task["runner_stage"], "awaiting_configuration");
    assert_eq!(rows(&task, "inventory").len(), 1);
    Ok((dir, s, task))
}

fn request(t: &Value, command: &str, p: Value) -> Value {
    json!({"request":{"command_id":command,"task_id":TASK,"expected_version":t["revision"],"payload":p}})
}

fn revision(s: &Service, t: &Value, id: &str, scope: &str) -> Result<Value> {
    let args = request(
        t,
        id,
        json!({"scope":scope,"feedback":"Recheck the paired data."}),
    );
    assert!(
        s.call("lumathesis_request_revision", args.clone(), false)
            .is_err()
    );
    s.call("lumathesis_request_revision", args, true)
}

fn refused(result: Result<Value>, part: &str) {
    let err = result.expect_err("operation should fail");
    assert!(
        format!("{err:#}").contains(part),
        "expected {part:?}, got {err:#}"
    );
}

#[test]
fn prior_envelope_retries_keep_the_original_digest() -> Result<()> {
    let (_dir, s, t) = bootstrap()?;
    let previous = &*crate::compat::PRIOR_NAMESPACE;
    let mut args = json!({"task_id":TASK,"envelope":{
        "task_id":TASK,"contract":format!("{previous}5.command-envelope"),"schema_version":"1.0",
        "command_id":"prior-title","command_type":"task.rename",
        "expected_revision":t["revision"],"payload":{"title":"Field notes"}}});
    let req = json!({"task_id":TASK,"command_id":"prior-title","expected_version":t["revision"],
        "payload":args["envelope"]["payload"],"envelope_hash":hash(serde_json::to_vec(&args["envelope"])?)});
    let prior = hash(serde_json::to_vec(&(
        format!("{previous}_rename"),
        false,
        req,
    ))?);
    let first = s.invoke("lumathesis5_command", args.clone())?;
    assert_eq!(
        s.db()?.execute(
            "UPDATE commands SET digest=?1 WHERE task=?2 AND id='prior-title'",
            params![prior, TASK],
        )?,
        1
    );
    let retry = s.invoke("lumathesis5_command", args.clone())?;
    assert_eq!(retry["replayed"], true);
    assert_eq!(retry["revision"], first["revision"]);
    args["envelope"]["payload"]["title"] = json!("Other");
    refused(
        s.invoke("lumathesis5_command", args.clone()),
        "idempotency_conflict",
    );
    args["envelope"]["contract"] = json!("unknown.command-envelope");
    refused(
        s.invoke("lumathesis5_command", args),
        "unsupported envelope",
    );
    Ok(())
}

#[test]
fn envelopes_bind_task_actor_version_and_command_id() -> Result<()> {
    let (_dir, s, t) = bootstrap()?;
    let command = |id: &str, kind: &str, t: &Value, p: Value| {
        json!({"task_id":TASK,"envelope":{
        "task_id":TASK,"contract":"lumathesis5.command-envelope","schema_version":"1.0",
        "command_id":id,"command_type":kind,"expected_revision":t["revision"],"payload":p}})
    };
    let rename = command("name", "task.rename", &t, json!({"title":"New title"}));
    for (k, v) in [
        ("task_id", json!("another")),
        ("writer_id", json!("client")),
        ("actor", json!({"authority_kind":"trusted"})),
        ("external_action_authorized", json!(true)),
        ("command_type", json!("runner.resume")),
        ("schema_version", json!("0.0")),
    ] {
        let mut invalid = rename.clone();
        invalid["envelope"][k] = v;
        assert!(
            s.invoke("lumathesis5_command", invalid).is_err(),
            "accepted {k}"
        );
    }
    let result = s.invoke("lumathesis5_command", rename.clone())?;
    assert_eq!(result["status"], "PASS");
    assert_eq!(result["task"]["title"], "New title");
    assert_eq!(
        s.invoke("lumathesis5_command", rename.clone())?["replayed"],
        true
    );
    let mut altered = rename;
    altered["envelope"]["payload"]["title"] = json!("Changed");
    refused(
        s.invoke("lumathesis5_command", altered),
        "idempotency_conflict",
    );
    let p = json!({"status":"blocked"});
    assert!(
        s.invoke(
            "lumathesis5_command",
            command(
                "status",
                "task.set_status",
                &result,
                json!({"status":"submission_ready"})
            ),
        )
        .is_err()
    );
    refused(
        s.invoke(
            "lumathesis5_command",
            command("status", "task.set_status", &t, p.clone()),
        ),
        "version_conflict",
    );
    let result = s.invoke(
        "lumathesis5_command",
        command("status", "task.set_status", &result, p),
    )?;
    assert_eq!(result["task"]["status"], "blocked");
    let configure = |upload| {
        command(
            "config",
            "task.configure",
            &result,
            json!({"configuration":{
        "network_policy":{"allow_network":false,"allow_external_upload":upload},"output_language":"zh"}}),
        )
    };
    assert!(s.invoke("lumathesis5_command", configure(true)).is_err());
    let configured = s.invoke("lumathesis5_command", configure(false))?;
    assert_eq!(configured["task"]["configuration_origin"], "agent");
    assert_eq!(configured["task"]["configuration"]["output_language"], "zh");
    assert_eq!(configured["task"]["external_action_authorized"], false);
    Ok(())
}

#[test]
fn grants_are_separate_from_mcp_and_bound_to_the_authorized_inputs() -> Result<()> {
    let (dir, s, t) = bootstrap()?;
    let grant = json!({"minutes":45,"explicit_user_grant":true,"decision_classes":["figure_omit"]});
    let args = request(&t, "grant", grant.clone());
    assert!(s.invoke("lumathesis_local_grant", args.clone()).is_err());
    refused(
        s.call("lumathesis_local_grant", args.clone(), false),
        "Web user",
    );
    for (key, bad) in [
        ("minutes", json!(0)),
        ("minutes", json!(1441)),
        ("explicit_user_grant", json!(false)),
        ("decision_classes", json!(["submission"])),
        ("decision_classes", json!(["figure_omit", "figure_omit"])),
    ] {
        let mut invalid = grant.clone();
        invalid[key] = bad;
        assert!(
            s.call(
                "lumathesis_local_grant",
                request(&t, "grant", invalid),
                true
            )
            .is_err()
        );
    }
    let t = s.call("lumathesis_local_grant", args, true)?;
    let original = &t["local_grant"];
    assert_eq!(original["external_action_authorized"], false);
    check_grant(&t, "figure_omit")?;
    assert!(check_grant(&t, "contribution_selection").is_err());
    let renewal = json!({"task_id":TASK,"command_id":"renew","expected_revision":t["revision"]});
    refused(s.invoke(RENEW, renewal), "still active");
    let issue = &t["issues"][0];
    let answer = json!({"task_id":TASK,"command_id":"answer","expected_revision":t["revision"],
        "issue_id":issue["issue_id"],"resume_token":issue["resume_token"],"answer":{
            "workflow":"build_from_materials","scene":"journal","target":{"status":"unknown"},
            "output_language":"en","requested_scope":"local_delivery","deliverables":["latex","word","pdf"],
            "interaction":{"mode":"delegated_local_test","grant":original},
            "network_policy":{"allow_network":false,"allow_external_upload":false},
            "privacy":{"allow_external_processing":false},"budget":{}}});
    let mut forged = answer.clone();
    forged["answer"]["interaction"]["grant"]["grant_id"] = json!("forged");
    assert!(s.invoke("lumathesis5_runner_answer_issue", forged).is_err());
    let accepted = s.invoke("lumathesis5_runner_answer_issue", answer)?;
    assert_eq!(accepted["runner_stage"], "awaiting_research");
    let source = dir.path().join("original/pairs.csv");
    fs::write(&source, "changed")?;
    assert!(check_grant(&accepted, "figure_omit").is_err());
    fs::write(&source, include_bytes!("../../../examples/pairs.csv"))?;
    let args = request(&accepted, "revoke", json!({}));
    assert!(
        s.call("lumathesis_revoke_grant", args.clone(), false)
            .is_err()
    );
    let revoked = s.call("lumathesis_revoke_grant", args, true)?;
    assert!(revoked["local_grant"].is_null());
    assert_eq!(
        revoked["grant_history"][0]["grant_id"],
        original["grant_id"]
    );
    assert!(check_grant(&revoked, "figure_omit").is_err());

    // Advance the fixture's expiration, keeping the actual renewal command and
    // transaction under test independent of wall-clock sleeps.
    let mut expired = s.call(
        "lumathesis_local_grant",
        request(&revoked, "replacement", grant),
        true,
    )?;
    expired["local_grant"]["expires_at"] = json!("2000-01-01T00:00:00Z");
    assert!(check_grant(&expired, "figure_omit").is_err());
    s.db()?.execute(
        "UPDATE tasks SET data=?1 WHERE id=?2",
        params![expired.to_string(), TASK],
    )?;
    let args = json!({"task_id":TASK,"command_id":"renew","expected_revision":expired["revision"]});
    fs::write(&source, "changed")?;
    assert!(s.invoke(RENEW, args.clone()).is_err());
    fs::write(&source, include_bytes!("../../../examples/pairs.csv"))?;
    let reopened = s.invoke(RENEW, args.clone())?;
    assert!(reopened["local_grant"].is_null());
    assert_eq!(reopened["runner_stage"], "awaiting_configuration");
    assert_ne!(reopened["issues"][0]["issue_id"], issue["issue_id"]);
    assert_eq!(s.invoke(RENEW, args)?["replayed"], true);
    Ok(())
}

#[test]
fn first_web_feedback_can_resume_without_an_explicit_bootstrap() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let s = service(dir.path(), false)?;
    let opened = s.invoke(
        "lumathesis_open_task",
        json!({"request":{
        "command_id":"open","task_id":TASK,"expected_version":0,"payload":{"mode":"open"}}}),
    )?;
    let task = revision(&s, &opened, "first", "manuscript")?;
    assert_eq!(task["inventory"], json!([]));
    assert_eq!(task["material_snapshot_sha256"], hash(b"[]"));
    let resumed = s.invoke(
        "lumathesis5_runner_resume",
        json!({
        "command_id":"resume","task_id":TASK,"expected_revision":task["revision"]}),
    )?;
    assert_eq!(resumed["issues"][0]["stage"], "awaiting_canonical");
    Ok(())
}

#[test]
fn only_the_latest_web_feedback_can_be_acknowledged_once() -> Result<()> {
    let (_dir, s, t) = bootstrap()?;
    let ack = |task: &Value, id: &str, scope: &str| {
        json!({"task_id":TASK,"command_id":id,"expected_revision":task["revision"],
        "scope":scope,"feedback":"Recheck the paired data."})
    };
    assert!(s.invoke(REVISION, ack(&t, "ack", "all")).is_err());
    let mut task = t;
    for (scope, next) in [
        ("all", "awaiting_research"),
        ("figures", "awaiting_figure_intent"),
        ("figure_mapping", "awaiting_claim_graph"),
        ("manuscript", "awaiting_canonical"),
    ] {
        task = revision(&s, &task, scope, scope)?;
        assert_eq!(task["runner_stage"], next);
        assert_eq!(task["task_id"], TASK);
    }
    refused(
        s.invoke(REVISION, ack(&task, "ack", "figures")),
        "latest Web",
    );
    let req = ack(&task, "ack", "manuscript");
    let result = s.invoke(REVISION, req.clone())?;
    assert_eq!(s.invoke(REVISION, req)?["replayed"], true);
    refused(
        s.invoke(REVISION, ack(&result, "other", "manuscript")),
        "already acknowledged",
    );
    Ok(())
}

fn local_files(dir: &Path, t: &Value) -> Result<PathBuf> {
    let paper = Path::new(field(t, "workspace_root")?).join("paper");
    let md = dir.join("draft.md");
    fs::write(&md, include_bytes!("../../../examples/draft.md"))?;
    let args = [
        "lumathesis",
        "manuscript-export",
        md.to_str().unwrap(),
        "--output-dir",
        paper.to_str().unwrap(),
        "--engine",
        "native",
    ];
    let crate::Action::Documents(export) = crate::Cli::try_parse_from(args)?.command else {
        unreachable!()
    };
    export.run()?;
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="36" height="36"><rect x="2" y="2" width="30" height="30"/></svg>"#;
    let tree = svg2pdf::usvg::Tree::from_str(svg, &Default::default())?;
    let pdf = svg2pdf::to_pdf(&tree, Default::default(), Default::default())
        .map_err(|e| anyhow::anyhow!("PDF fixture: {e}"))?;
    fs::write(paper.join("draft.pdf"), pdf)?;
    // PNG fixtures exercise integrity of both page lists without requiring a renderer.
    let png=base64::engine::general_purpose::STANDARD
        .decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=")?;
    for lane in ["pdf", "word"] {
        fs::write(paper.join(format!("{lane}.png")), &png)?;
    }
    Ok(paper)
}

fn host_answer(t: &Value, id: &str) -> Result<Value> {
    let issue = &t["issues"][0];
    let stage = &t["runner_stage"];
    let payload = match stage.as_str().unwrap() {
        "awaiting_canonical" => json!({"producer_ids":["author"],"host_canonical_files":{"files":{
            "source":"paper/draft.tex","pdf":"paper/draft.pdf","word":"paper/draft.docx"}}}),
        "awaiting_review" => {
            json!({"producer_ids":["author"],"host_review_pages":{"pdf":["paper/pdf.png"],"word":["paper/word.png"]}})
        }
        "awaiting_package" => json!({"requested_scope":"local_delivery"}),
        _ => unreachable!(),
    };
    let mut req = json!({"task_id":TASK,"expected_revision":t["revision"],"command_id":id,
        "issue_id":issue["issue_id"],"resume_token":issue["resume_token"],"review":null,
        "answer":{"contract":"lumathesis5.academic-stage-answer","schema_version":"1.0","answer_id":id,
            "issue_id":issue["issue_id"],"task_id":TASK,"stage":stage,"expected_revision":t["revision"],
            "external_action_authorized":false,"payload":payload}});
    if stage != "awaiting_package" {
        req["subject"] = review_subject(t, &payload)?;
        req["review"] = json!({"contract":"lumathesis5.web-agent-independent-review","schema_version":"1.0",
            "task_id":TASK,"revision":t["revision"],"issue_id":issue["issue_id"],"stage":stage,"decision":"pass",
            "summary":"Compared fixture content and the frozen hashes.","objections":[],"external_action_authorized":false});
    }
    Ok(req)
}

#[test]
fn materialized_manuscript_and_pages_produce_a_bound_local_zip() -> Result<()> {
    let (dir, s, t) = bootstrap()?;
    let reviewer = service(&s.profile, true)?;
    let t = revision(&s, &t, "revise", "manuscript")?;
    let paper = local_files(dir.path(), &t)?;
    let j8 = host_answer(&t, "j8")?;
    refused(s.invoke(HOST, j8.clone()), "independent reviewer");
    for (pointer, bad) in [
        ("/review/revision", json!(0)),
        ("/review/summary", json!(" ")),
        ("/review/objections", json!(["fix"])),
        ("/answer/payload/producer_ids", json!(["reviewer"])),
        ("/answer/external_action_authorized", json!(true)),
        ("/resume_token", json!("stale")),
        ("/subject/docx", json!("wrong")),
    ] {
        let mut invalid = j8.clone();
        *invalid.pointer_mut(pointer).unwrap() = bad;
        assert!(
            reviewer.invoke(HOST, invalid).is_err(),
            "accepted {pointer}"
        );
    }
    let t = reviewer.invoke(HOST, j8.clone())?;
    assert_eq!(t["runner_stage"], "awaiting_review");
    assert_eq!(rows(&t, "artifacts").len(), 3);
    assert_eq!(reviewer.invoke(HOST, j8)?["replayed"], true);
    let j9 = host_answer(&t, "j9")?;
    let mut unresolved = j9.clone();
    unresolved["review"]["target_rule_findings"] = json!([
        {"authority_rule_id":"font-size","status":"unsatisfied","evidence_locator":"page 1"}]);
    refused(
        reviewer.invoke(HOST, unresolved),
        "unresolved target findings",
    );
    let mut duplicate = j9.clone();
    duplicate["answer"]["payload"]["host_review_pages"]["pdf"] =
        json!(["paper/pdf.png", "paper/pdf.png"]);
    refused(reviewer.invoke(HOST, duplicate), "duplicate page");
    let doc = paper.join("draft.docx");
    let approved = fs::read(&doc)?;
    fs::write(&doc, b"changed after J8")?;
    assert!(reviewer.invoke(HOST, j9.clone()).is_err());
    fs::write(&doc, &approved)?;
    let t = reviewer.invoke(HOST, j9)?;
    assert_eq!(t["runner_stage"], "awaiting_package");
    assert_eq!(t["last_surface_review"]["reviewer_id"], "reviewer");
    let j10 = host_answer(&t, "j10")?;
    let mut external = j10.clone();
    external["answer"]["payload"]["requested_scope"] = json!("submission_package");
    assert!(s.invoke(HOST, external).is_err());
    let page = paper.join("word.png");
    let mut modified = fs::read(&page)?;
    let original = modified.clone();
    modified.push(1);
    fs::write(&page, &modified)?;
    assert!(s.invoke(HOST, j10.clone()).is_err());
    fs::write(&page, &original)?;
    fs::write(&doc, b"changed after J9")?;
    assert!(s.invoke(HOST, j10.clone()).is_err());
    fs::write(&doc, &approved)?;
    let ready = s.invoke(HOST, j10.clone())?;
    assert_eq!(ready["runner_stage"], "target_package_ready");
    assert_eq!(ready["readiness"]["local_download_ready"], true);
    assert_eq!(ready["readiness"]["submission_ready"], false);
    assert_eq!(ready["external_action_authorized"], false);
    assert_eq!(s.invoke(HOST, j10)?["replayed"], true);
    let id = field(&ready["delivery"], "package_artifact_id")?;
    let (name, file) = s.download(TASK, id)?;
    assert_eq!(name, "delivery.zip");
    let mut zip = zip::ZipArchive::new(file)?;
    assert_eq!(zip.len(), 4);
    let manifest: Value = serde_json::from_reader(zip.by_name("lumathesis-manifest.json")?)?;
    assert_eq!(manifest["external_action_authorized"], false);
    for ext in ["tex", "docx", "pdf"] {
        let file = format!("draft.{ext}");
        let mut data = Vec::new();
        zip.by_name(&file)?.read_to_end(&mut data)?;
        assert_eq!(data, fs::read(paper.join(&file))?);
        assert_eq!(manifest["files"][&file], hash(data));
    }
    let again = revision(&s, &ready, "changes", "manuscript")?;
    assert_eq!(again["runner_stage"], "awaiting_canonical");
    assert_eq!(again["readiness"]["local_download_ready"], false);
    assert_eq!(again["delivery_history"][0]["package_artifact_id"], id);
    assert!(rows(&again, "reviews").iter().all(|r| r["stale"] == true));
    Ok(())
}

#[test]
fn reviewer_objections_require_another_canonical_round() -> Result<()> {
    let (dir, s, t) = bootstrap()?;
    let reviewer = service(&s.profile, true)?;
    let mut t = revision(&s, &t, "revise", "manuscript")?;
    local_files(dir.path(), &t)?;
    for stage in ["awaiting_canonical", "awaiting_review"] {
        if stage == "awaiting_review" {
            t = reviewer.invoke(HOST, host_answer(&t, "j8-revised")?)?;
        }
        assert_eq!(t["runner_stage"], stage);
        let mut req = host_answer(&t, &format!("{stage}-block"))?;
        req["review"]["decision"] = json!("block");
        req["review"]["objections"] = json!(["Check the caption"]);
        let next = reviewer.invoke(HOST, req)?;
        assert_eq!(next["runner_stage"], "awaiting_canonical");
        assert_ne!(next["issues"][0]["issue_id"], t["issues"][0]["issue_id"]);
        assert!(next["delivery"].is_null());
        assert_eq!(
            rows(&next, "host_reviews").last().unwrap()["decision"],
            "block"
        );
        t = next;
    }
    Ok(())
}

#[test]
fn delegated_selection_never_records_user_consent() -> Result<()> {
    let (_dir, s, t) = bootstrap()?;
    let t=s.call("lumathesis_local_grant",request(&t,"grant",json!({"explicit_user_grant":true,"minutes":15,"decision_classes":["motivation_selection","contribution_selection"]})),true)?;
    let g = &t["local_grant"]["grant_id"];
    let ask = |v: &Value, kind: &str| {
        s.invoke(
            "lumathesis_request_decision",
            request(
                v,
                kind,
                json!({
        "decision_id":kind,"task_version":v["revision"],"decision_type":kind,"prompt":"Which one?",
        "scope_refs":["trial"],"requested_by_command_id":kind,"expires_at":null,
        "allowed_decisions":[{"option_id":"pilot","label":"Exploratory analysis"}]}),
            ),
        )
    };
    let t = ask(&t, "motivation")?;
    let action = |v: &Value, kind: &str| {
        request(
            v,
            "choice",
            json!({"grant_id":g,"decision_id":kind,"option_id":"pilot","reason":"Only a pilot"}),
        )
    };
    let choice = action(&t, "motivation");
    let t = s.invoke("lumathesis_apply_delegation", choice)?;
    assert_eq!(
        t["decisions"][0]["resolution"]["origin"],
        "delegated_local_test"
    );
    let t = ask(&t, "author_fact")?;
    let mut invalid = action(&t, "author_fact");
    invalid["request"]["command_id"] = json!("author");
    refused(
        s.invoke("lumathesis_apply_delegation", invalid),
        "user-only",
    );
    Ok(())
}
