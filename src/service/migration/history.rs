use super::*;
use regex::Regex;
use std::sync::LazyLock;

fn parse(raw: String) -> Result<Value> {
    Ok(serde_json::from_str(&raw)?)
}
fn kernel(db: &Connection, id: &str) -> Result<Value> {
    let mut query = db.prepare("SELECT * FROM tasks WHERE task_id=?")?;
    let mut rows = query.query([id])?;
    let row = rows.next()?.context("missing task")?;
    let mut k =
        json!({"task_id":id,"revision":row.get::<_,u64>("revision")?,"events":[],"receipts":[]});
    for key in [
        "title",
        "host",
        "status",
        "active_run_id",
        "workspace_root",
        "run_root",
        "created_at",
        "updated_at",
    ] {
        k[key] = json!(row.get::<_, String>(key)?);
    }
    k["description"] = json!(match row.get::<_, String>("description") {
        Ok(s) => s,
        Err(rusqlite::Error::InvalidColumnName(_)) => String::new(),
        Err(e) => return Err(e.into()),
    });
    for name in ["state", "product_manifest", "material_grants"] {
        k[name] = parse(row.get(format!("{name}_json").as_str())?)?;
    }
    ensure!(
        k["state"].is_object()
            && k["product_manifest"].is_object()
            && k["material_grants"].is_array(),
        "invalid product state"
    );
    let mut q=db.prepare("SELECT sequence,revision,event_type,command_id,payload_json,occurred_at FROM events WHERE task_id=? ORDER BY sequence")?;
    let mut ev = q.query([id])?;
    let mut previous = 0;
    while let Some(r) = ev.next()? {
        let seq: u64 = r.get(0)?;
        let rev: u64 = r.get(1)?;
        ensure!(
            seq == super::rows(&k, "events").len() as u64 + 1
                && rev >= previous
                && rev <= k["revision"].as_u64().unwrap(),
            "inconsistent kernel event sequence or revision"
        );
        previous = rev;
        let payload = parse(r.get(4)?)?;
        records(&mut k,"events")?.push(json!({"sequence":seq,"revision":rev,"event_type":r.get::<_,String>(2)?,
            "command_id":r.get::<_,Option<String>>(3)?,"payload":payload,"occurred_at":r.get::<_,String>(5)?}));
    }
    ensure!(
        k["revision"] == previous,
        "version_conflict: kernel revision differs from event head"
    );
    let mut q=db.prepare("SELECT receipt_id,subject_revision,artifact_id,artifact_type,path,sha256,receipt_json,recorded_at FROM artifacts WHERE task_id=? ORDER BY subject_revision,artifact_id")?;
    let mut items = q.query([id])?;
    while let Some(r) = items.next()? {
        let mut item = json!({"subject_revision":r.get::<_,u64>(1)?,"receipt":parse(r.get(6)?)?});
        for key in [
            "receipt_id",
            "artifact_id",
            "artifact_type",
            "path",
            "sha256",
            "recorded_at",
        ] {
            item[key] = json!(r.get::<_, String>(key)?);
        }
        records(&mut k, "receipts")?.push(item);
    }
    Ok(k)
}

fn history(db: &Connection, id: &str) -> Result<(Value, Vec<Value>, bool)> {
    let mut q=db.prepare("SELECT event_id,sequence,task_version,event_json FROM domain_events WHERE task_id=? ORDER BY sequence")?;
    let mut stream = q.query([id])?;
    let mut events = vec![];
    let mut ids = BTreeSet::new();
    while let Some(r) = stream.next()? {
        let event = parse(r.get(3)?)?;
        let seq = events.len() as u64 + 1;
        ensure!(
            wire::event_contract(&event)
                && matches!(event["schema_version"].as_str(), Some("1.0" | "1.1"))
                && event["event_id"] == r.get::<_, String>(0)?
                && event["task_id"] == id
                && event["task_version"] == seq
                && event["sequence"] == seq
                && seq == r.get::<_, u64>(1)?
                && seq == r.get::<_, u64>(2)?
                && event["payload"].is_object(),
            "version_conflict: inconsistent domain event or sequence {seq}"
        );
        let cmd = identifier(field(&event, "command_id")?)?;
        ensure!(ids.insert(cmd.to_owned()), "duplicate domain command");
        let command_task: Option<String> = db
            .query_row(
                "SELECT task_id FROM domain_commands WHERE command_id=?",
                [cmd],
                |r| r.get(0),
            )
            .optional()?;
        ensure!(
            command_task.as_deref() == Some(id),
            "domain event has no matching command"
        );
        events.push(event);
    }
    let cached: Option<(u64, String)> = db
        .query_row(
            "SELECT task_version,projection_json FROM task_projections WHERE task_id=?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((version, raw)) = cached {
        let p = parse(raw)?;
        ensure!(
            version > 0
                && p["task_id"] == id
                && p["task_version"] == version
                && version == events.len() as u64,
            "version_conflict: projection does not match event head"
        );
        for key in [
            "milestones",
            "reviews",
            "findings",
            "evidence_links",
            "decisions",
            "artifacts",
            "revision_requests",
            "delivery_history",
        ] {
            if let Some(v) = p.get(key) {
                ensure!(
                    v.is_array() && rows(&p, key).iter().all(Value::is_object),
                    "invalid projection field {key}"
                );
            }
        }
        // A matching version alone is insufficient when a projection has
        // been edited by hand. Bind every public item to its publication.
        let mut published = BTreeMap::new();
        for event in events
            .iter()
            .filter(|e| e["event_type"] == "artifact.published")
        {
            let v = &event["payload"];
            published.insert(
                field(v, "artifact_id")?,
                (&v["sha256"], &v["artifact_type"]),
            );
        }
        for a in rows(&p, "artifacts") {
            ensure!(
                published.remove(field(a, "artifact_id")?)
                    == Some((&a["sha256"], &a["artifact_type"])),
                "version_conflict: cached artifact does not match its publication"
            );
        }
        ensure!(
            published.is_empty(),
            "version_conflict: incomplete artifact projection"
        );
        Ok((p, events, false))
    } else if events.is_empty() {
        Ok((json!({}), events, false))
    } else {
        Ok((rebuild(&events)?, events, true))
    }
}

// Domain projections are a cache in P1. Rebuild historical records from the
// append-only stream if that cache was cleared. Never infer valid prior grants.
fn rebuild(events: &[Value]) -> Result<Value> {
    let mut p = json!({"milestones":[],"reviews":[],"findings":[],"evidence_links":[],"decisions":[],"artifacts":[],"revision_requests":[],"delivery_history":[]});
    for e in events {
        let payload = &e["payload"];
        match field(e, "event_type")? {
            "task.opened" | "task.failed" | "materials.authorized" => (),
            "configuration.saved" => p["configuration"] = payload["configuration"].clone(),
            "milestone.committed" => records(&mut p, "milestones")?.push(payload.clone()),
            "revision.requested" => records(&mut p, "revision_requests")?.push(payload.clone()),
            "evidence.bound" => records(&mut p, "evidence_links")?.push(payload.clone()),
            "decision.required" => {
                let mut d = payload.clone();
                d["status"] = json!("pending");
                records(&mut p, "decisions")?.push(d);
            }
            "decision.resolved" => {
                let d = records(&mut p, "decisions")?
                    .iter_mut()
                    .find(|d| d["decision_id"] == payload["decision_id"])
                    .context("decision missing from event stream")?;
                merge(d, payload);
                d["status"] = json!("resolved");
            }
            "artifact.published" => {
                let mut a = payload.clone();
                a["stale"] = json!(true);
                let list = records(&mut p, "artifacts")?;
                list.retain(|v| v["artifact_id"] != a["artifact_id"]);
                list.push(a);
            }
            "review.submitted" => {
                records(&mut p, "reviews")?.push(payload.clone());
                for item in rows(payload, "findings") {
                    ensure!(item.is_object(), "invalid finding");
                    let mut v = item.clone();
                    v["review_id"] = payload["review_id"].clone();
                    v["status"] = json!("open");
                    records(&mut p, "findings")?.push(v);
                }
            }
            "finding.resolved" => {
                // Later P1 writers scope duplicate finding IDs by review.
                // Earlier events resolve the first matching open finding.
                let matches = |f: &Value| {
                    f["finding_id"] == payload["finding_id"]
                        && (payload["review_id"].is_null()
                            || f["review_id"] == payload["review_id"])
                };
                let items = records(&mut p, "findings")?;
                let pos = items
                    .iter()
                    .position(|f| matches(f) && f["status"] == "open")
                    .or_else(|| items.iter().position(matches))
                    .context("finding missing from event stream")?;
                let f = &mut items[pos];
                merge(f, payload);
                f["status"] = json!("resolved");
            }
            "delivery.ready" => records(&mut p, "delivery_history")?.push(payload.clone()),
            _ => bail!("unknown event in uncached domain history"),
        }
        if let Some(stage) = payload.get("stage") {
            p["stage"] = stage.clone();
        }
    }
    Ok(p)
}

// Exclude credential and capability fields even inside nested provenance.
// Original command envelopes, grants and raw Runner state stay in the backup.
pub(super) fn clean(v: &Value) -> Value {
    static SECRET: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)token|password|passwd|credential|secret|authorization|cookie|session|api[_-]?key|private[_-]?key|principal|grant|authority|web_url|material.*root|canonical_target|workspace|run_root|inventory|external_action|submission_ready|download_ready|(?:^|_)(?:uri|url|path|key|jwt|auth|nonce|bearer|headers)$").unwrap()
    });
    static CREDENTIAL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:bearer\s+|(?:access[_-]?token|token|password|secret|api[_-]?key)\s*[:=]\s*|gh[pousr]_|github_pat_|sk-)[^\s,;&]+").unwrap()
    });
    match v {
        Value::Object(obj) => Value::Object(
            obj.iter()
                .filter(|(k, v)| {
                    !SECRET.is_match(k)
                        || (k.as_str() == "token_limit" && (v.is_number() || v.is_null()))
                })
                .map(|(k, v)| (k.clone(), clean(v)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(clean).collect()),
        Value::String(s) => json!(CREDENTIAL.replace_all(s, "[redacted]")),
        _ => v.clone(),
    }
}
pub(super) fn keep(v: &Value, keys: &[&str]) -> Value {
    let mut out = json!({});
    for &key in keys {
        if let Some(value) = v.get(key) {
            out[key] = clean(value);
        }
    }
    out
}
pub(super) fn configuration(v: &Value) -> Result<Value> {
    if v.is_null() {
        return Ok(json!({}));
    }
    ensure!(v.is_object(), "invalid configuration");
    let schema: Value = serde_json::from_str(include_str!("../configuration.schema.json"))?;
    let keys = schema["properties"]
        .as_object()
        .context("configuration schema")?
        .keys()
        .map(String::as_str)
        .collect::<Vec<_>>();
    let mut cfg = keep(v, &keys);
    if cfg.get("network_policy").is_some() {
        cfg["network_policy"] = json!({"allow_network":false,"allow_external_upload":false});
    }
    if cfg.get("privacy").is_some() {
        cfg["privacy"] = json!({"allow_external_processing":false});
    }
    if cfg["formats"].is_null() && v["deliverables"].is_array() {
        cfg["formats"] = json!(
            rows(v, "deliverables")
                .iter()
                .filter_map(|f| match f.as_str()? {
                    "word" => Some("docx"),
                    "latex" => Some("tex"),
                    s @ ("docx" | "pdf" | "tex" | "figures" | "bibliography") => Some(s),
                    _ => None,
                })
                .collect::<Vec<_>>()
        );
    }
    Ok(cfg)
}
fn event(e: &Value, task: &str, domain: bool) -> Result<Value> {
    let mut out = keep(
        e,
        &[
            "event_id",
            "sequence",
            "event_type",
            "command_id",
            "occurred_at",
            "revision",
            "task_version",
        ],
    );
    out["task_id"] = json!(task);
    out["created_at"] = out["occurred_at"].clone();
    out["task_version"] = out["sequence"].clone();
    out["historical"] = json!(true);
    out["external_action_authorized"] = json!(false);
    out["surface"] = json!("legacy");
    if domain {
        out["legacy_surface"] = clean(&e["actor"]["surface"]);
        out["payload"] = keep(
            &e["payload"],
            &[
                "mode",
                "configuration",
                "stage",
                "milestone_id",
                "summary",
                "artifact_ids",
                "claim_id",
                "evidence_id",
                "relation",
                "decision_id",
                "decision_type",
                "prompt",
                "allowed_decisions",
                "option_id",
                "confirmed_at",
                "reason",
                "feedback",
                "scope",
                "artifact_id",
                "artifact_type",
                "sha256",
                "review_id",
                "reviewer_id",
                "reviewed_hashes",
                "finding_id",
                "finding_ids",
                "decision",
                "package_artifact_id",
                "failure_kind",
            ],
        );
    } else {
        out["event_id"] = json!(format!("kernel-{}", &hash(e.to_string())[..32]));
        out["payload"] = keep(
            &e["payload"],
            &[
                "title",
                "description",
                "host",
                "stage",
                "artifact_id",
                "artifact_type",
                "sha256",
                "command_type",
                "status",
            ],
        );
    }
    field(&out, "event_type")?;
    Ok(out)
}
fn decisions(p: &Value) -> Result<Vec<Value>> {
    let mut result = vec![];
    let mut seen = BTreeSet::new();
    for d in rows(p, "decisions") {
        let id = identifier(field(d, "decision_id")?)?;
        ensure!(seen.insert(id), "duplicate legacy decision");
        let mut item = keep(
            d,
            &[
                "decision_id",
                "decision_type",
                "prompt",
                "scope_refs",
                "requested_by_command_id",
                "expires_at",
                "confirmed_at",
                "reason",
                "option_id",
                "figure",
                "stale_reason",
            ],
        );
        let options = if d["allowed_decision_details"].is_array() {
            rows(d, "allowed_decision_details")
        } else {
            rows(d, "allowed_decisions")
        };
        let options = options
            .iter()
            .map(|v| {
                if v.is_string() {
                    json!({"option_id":v,"label":v})
                } else {
                    keep(v, &["option_id", "label", "description", "action"])
                }
            })
            .collect::<Vec<_>>();
        item["allowed_decisions"] = json!(options);
        item["legacy_status"] = d["status"].clone();
        item["historical"] = json!(true);
        item["stale"] = json!(true);
        item["status"] = json!("historical");
        if d["status"] == "resolved" {
            item["resolution"] = keep(d, &["decision_id", "option_id", "confirmed_at", "reason"]);
            item["resolution"]["origin"] = json!("legacy_unverified");
        }
        result.push(item);
    }
    Ok(result)
}
fn pending(db: &Connection, id: &str) -> Result<Vec<Value>> {
    let mut q=db.prepare("SELECT command_id,command_json,state_json FROM operation_intents WHERE json_extract(command_json,'$.task_id')=? ORDER BY command_id")?;
    let mut stream = q.query([id])?;
    let mut result = vec![];
    while let Some(r) = stream.next()? {
        let cmd = parse(r.get(1)?)?;
        let state = parse(r.get(2)?)?;
        ensure!(
            cmd["command_id"] == r.get::<_, String>(0)?,
            "invalid pending operation"
        );
        result.push(json!({"command_id":clean(&cmd["command_id"]),"command_type":clean(&cmd["command_type"]),
            "legacy_status":clean(&state["status"]),"historical":true,"replayed":false}));
    }
    Ok(result)
}
pub(super) fn build(src: &Sources, id: &str, skip: bool) -> Result<Plan> {
    let k = kernel(&src.kernel.db, id)?;
    let (proj, events, rebuilt) = if let Some(d) = &src.domain {
        history(&d.db, id)?
    } else {
        (json!({}), vec![], false)
    };
    let pending = src
        .domain
        .as_ref()
        .map(|d| pending(&d.db, id))
        .transpose()?
        .unwrap_or_default();
    let kernel_events = rows(&k, "events")
        .iter()
        .map(|e| event(e, id, false))
        .collect::<Result<Vec<_>>>()?;
    let active_events = if events.is_empty() {
        kernel_events.clone()
    } else {
        events
            .iter()
            .map(|e| event(e, id, true))
            .collect::<Result<Vec<_>>>()?
    };
    let version = active_events.len() as u64 + 1;
    let config = if proj["configuration"].is_object() {
        &proj["configuration"]
    } else {
        &k["state"]["configuration"]
    };
    let stage = proj["stage"].as_str().unwrap_or("intake");
    let now = stamp();
    let mut t = json!({"task_id":id,"task_version":version,"revision":version,"title":clean(&k["title"]),"description":clean(&k["description"]),
        "created_at":k["created_at"],"updated_at":now,"stage":stage,"status":"active","events":active_events,
        "material_grants":[],"configuration":configuration(config)?,"configuration_origin":"legacy_unverified",
        "configuration_user_confirmed":false,"configuration_stale":true,
        "artifacts":[],"feedback":[],"issues":[],"decisions":decisions(&proj)?,
        "milestones":[],"evidence_links":[],"reviews":[],"findings":[],"delivery":null,"delivery_history":[],
        "readiness":{"local_download_ready":false,"submission_ready":false,"external_action_authorized":false},
        "external_action_authorized":false});
    for key in [
        "milestones",
        "evidence_links",
        "reviews",
        "findings",
        "revision_requests",
    ] {
        for source in rows(&proj, key) {
            let mut v = clean(source);
            v["historical"] = json!(true);
            if key == "reviews" {
                v["stale"] = json!(true);
            }
            if key == "revision_requests" {
                v["origin"] = json!("legacy_unverified");
            }
            records(
                &mut t,
                if key == "revision_requests" {
                    "feedback"
                } else {
                    key
                },
            )?
            .push(v);
        }
    }
    if rows(&t, "findings").iter().any(|f| f["status"] == "open") {
        t["status"] = json!("revision_required");
    }
    for old in rows(&proj, "delivery_history")
        .iter()
        .chain(proj.get("delivery").filter(|v| v.is_object()))
    {
        let mut delivery = keep(
            old,
            &[
                "package_artifact_id",
                "task_version",
                "stale_reason",
                "required_formats",
            ],
        );
        for key in [
            "local_download_ready",
            "submission_ready",
            "external_action_authorized",
        ] {
            delivery[key] = json!(false);
        }
        delivery["historical"] = json!(true);
        records(&mut t, "delivery_history")?.push(delivery);
    }
    let mut skipped = vec![];
    let files = outputs::collect(src, &k, &proj, &mut t, skip, &mut skipped)?;
    let fingerprint = hash(serde_json::to_vec(&(
        &k,
        &pending,
        &proj,
        &events,
        &skipped,
        &t["artifacts"],
        &t["configuration"],
    ))?);
    let cmd = format!("migration-{}", &fingerprint[..32]);
    ensure!(
        !rows(&t, "events").iter().any(|e| e["command_id"] == cmd),
        "duplicate migration command"
    );
    records(&mut t,"events")?.push(json!({"task_id":id,"event_id":uuid(),"event_type":"task.migrated","sequence":version,"task_version":version,"command_id":cmd,"created_at":now,"surface":"migration"}));
    t["migration"] = json!({"source":"legacy_sqlite","kernel_schema":"1.2","kernel_revision":k["revision"],
        "kernel_events":kernel_events,"pending_operations":pending,"domain_version":events.len(),"projection_rebuilt":rebuilt,"original_stage":stage,
        "original_status":proj.get("status").unwrap_or(&k["status"]),"original_updated_at":k["updated_at"],
        "import_version":version,"fingerprint":fingerprint,"skipped":skipped,
        "reauthorization_required":true,"reviews_require_reconfirmation":true});
    // Previous releases recorded fingerprints over the source metadata.
    // Preserve those preimages so an unchanged import remains idempotent.
    normalize_task(&mut t);
    Ok(Plan {
        data: t,
        files,
        skipped,
        fingerprint,
        duplicate: false,
    })
}
