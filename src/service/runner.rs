//! Local stage coordination. Answers are recorded as supplied evidence, never trusted verdicts.
use super::*;
pub(super) fn validate(schema: &str, value: &Value) -> Result<()> {
    let source: Value = serde_json::from_str(schema)?;
    let validator =
        jsonschema::validator_for(&source).map_err(|e| anyhow::anyhow!("contract: {e}"))?;
    if let Err(e) = validator.validate(value) {
        bail!("validation_failed at {}: {e}", e.instance_path);
    }
    Ok(())
}
pub(super) fn issue(t: &mut Value, stage: &str) {
    t["runner_stage"] = json!(stage);
    t["stage"] = json!(match stage {
        "awaiting_configuration" => "intake",
        "awaiting_research" => "research",
        "awaiting_contribution" => "contribution",
        "awaiting_claim_graph" => "evidence",
        "awaiting_figure_intent" => "figure",
        "awaiting_canonical" => "draft",
        "awaiting_review" => "review",
        _ => "delivery",
    });
    t["issues"] = if stage == "target_package_ready" {
        json!([])
    } else {
        json!([{"issue_id":uuid(),"stage":stage,"resume_token":uuid(),"status":"open","task_id":t["task_id"]}])
    };
}
pub(super) fn snapshot(t: &Value) -> Value {
    json!({"task_id":t["task_id"],"revision":t["revision"],"task_status":t["status"],"workspace_root":t["workspace_root"],
        "run_root":t["workspace_root"],"stage":t["runner_stage"].as_str().unwrap_or("intake"),
        "issues":t["issues"],"open_issues":t["issues"],"material_snapshot_sha256":t["material_snapshot_sha256"],"external_action_authorized":false})
}
pub(super) fn inventory(t: &Value) -> Result<Value> {
    let mut files = Vec::new();
    for grant in rows(t, "material_grants") {
        let root = Path::new(field(grant, "uri")?);
        let mut paths = Vec::new();
        if grant.get("include_paths").is_some() {
            for item in rows(grant, "include_paths") {
                paths.push(item.as_str().context("path")?.to_owned());
            }
        } else {
            for e in walkdir::WalkDir::new(root)
                .follow_links(false)
                .sort_by_file_name()
            {
                let e = e?;
                if e.file_type().is_file() {
                    paths.push(
                        e.path()
                            .strip_prefix(root)?
                            .to_str()
                            .context("invalid UTF-8 path")?
                            .replace('\\', "/"),
                    );
                }
                ensure!(
                    paths.len() + files.len() <= 10000,
                    "narrow the material selection to 10000 files"
                );
            }
        }
        for relative in paths {
            let mut f = files::open(root, &relative)?;
            let mut d = Sha256::new();
            let size = io::copy(&mut f, &mut d)?;
            files.push(json!({"grant_id":grant["grant_id"],"relative_path":relative,"size":size,"sha256":format!("{:x}",d.finalize())}));
        }
    }
    Ok(json!(files))
}
pub(super) fn capture_inventory(t: &mut Value) -> Result<()> {
    let data = inventory(t)?;
    t["material_snapshot_sha256"] = json!(hash(serde_json::to_vec(&data)?));
    t["inventory"] = data;
    Ok(())
}
pub(super) fn validate_issue(t: &Value, r: &Value) -> Result<()> {
    let pending = rows(t, "issues").first().context("no open issue")?;
    ensure!(
        pending["issue_id"] == r["issue_id"] && pending["resume_token"] == r["resume_token"],
        "stale issue or token"
    );
    ensure!(
        inventory(t)? == t["inventory"],
        "materials changed, refresh inventory"
    );
    Ok(())
}
fn import_figure(db: &Connection, t: &mut Value, reg: &Value) -> Result<()> {
    ensure!(
        t["runner_stage"] == "awaiting_figure_intent",
        "expected figure stage"
    );
    validate(
        include_str!("figure-candidate-registration.schema.json"),
        reg,
    )?;
    let src = json!({"relative_path":reg["staged_relative_path"]});
    let bytes = files::read(t, &src)?;
    ensure!(
        files::media(&bytes, "figure")?.starts_with("image/"),
        "invalid figure"
    );
    ensure!(
        bytes.len() == reg["size_bytes"] && hash(&bytes) == reg["sha256"],
        "candidate size or SHA-256 mismatch"
    );
    let key = field(reg, "candidate_id")?;
    ensure!(
        t["figure_candidates"].get(key).is_none(),
        "duplicate candidate"
    );
    let digest = field(reg, "sha256")?;
    db.execute(
        "INSERT OR IGNORE INTO objects VALUES(?1,?2,?3)",
        params![field(t, "task_id")?, digest, bytes],
    )?;
    t["figure_candidates"][key] = reg.clone();
    Ok(())
}
fn register_mapping(db: &Connection, t: &mut Value, reg: &Value) -> Result<()> {
    ensure!(
        t["runner_stage"] == "awaiting_canonical",
        "expected canonical stage"
    );
    validate(
        include_str!("figure-final-mapping-registration.schema.json"),
        reg,
    )?;
    let m = &reg["mapping"];
    validate(include_str!("figure-reference-mapping.schema.json"), m)?;
    ensure!(
        m["subject"]["task_id"] == t["task_id"]
            && m["subject"]["material_snapshot_sha256"] == t["material_snapshot_sha256"],
        "stale mapping"
    );
    for aux in rows(reg, "auxiliaries") {
        let data = files::read(t, &json!({"relative_path":aux["staged_relative_path"]}))?;
        ensure!(
            data.len() == aux["size_bytes"] && hash(&data) == aux["sha256"],
            "auxiliary size or hash mismatch"
        );
        db.execute(
            "INSERT OR IGNORE INTO objects VALUES(?1,?2,?3)",
            params![field(t, "task_id")?, field(aux, "sha256")?, data],
        )?;
    }
    for k in ["selected", "publication", "editable_source"] {
        let asset = &m["assets"][k];
        let verified = files::artifact(t, &asset["artifact_id"])
            .is_ok_and(|a| a["sha256"] == asset["sha256"])
            || rows(reg, "auxiliaries").iter().any(|a| {
                a["artifact_id"] == asset["artifact_id"] && a["sha256"] == asset["sha256"]
            })
            || t["figure_candidates"]
                .get(field(asset, "artifact_id")?)
                .is_some_and(|a| a["sha256"] == asset["sha256"]);
        ensure!(verified, "unbound {k} asset");
    }
    t["final_mappings"][field(m, "mapping_id")?] = reg.clone();
    Ok(())
}
impl Service {
    pub(super) fn roots(&self, t: &mut Value, roots: &Value) -> Result<()> {
        let mut grants = Vec::new();
        for path in roots.as_array().context("materials_roots required")? {
            let uri = path.as_str().context("invalid material root")?;
            grants.push(json!({"grant_id":format!("source-{}",&hash(uri)[..16]),"uri":uri,"scope":"read_only"}));
        }
        files::grants(&self.profile, t, &json!({"grants":grants}))
    }
    pub(super) fn compat(&self, op: &str, mut a: Value) -> Result<Value> {
        if legacy_api::handles(op) {
            return legacy_api::call(self, op, a);
        }
        match op {
            "command" => kernel::command(self, &a),
            "runner_request_revision"
            | "runner_renew_delegated_grant"
            | "runner_answer_host_materialized_stage" => {
                self.call(&format!("lumathesis_{op}"), json!({"request":a}), false)
            }
            "health" => {
                Ok(json!({"status":"PASS","name":"LumaThesis","version":env!("CARGO_PKG_VERSION")}))
            }
            "workspace_status" => web::control(self, false),
            "stop_workspace" => web::control(self, true),
            "open_product_workspace" => match a["task_id"].as_str() {
                Some(id) => web::open_task(self, identifier(id)?),
                None => web::start(self, true),
            },
            "create_task" => {
                let mut p = json!({"mode":"open"});
                if let Some(title) = a.get("title") {
                    p["title"] = title.clone();
                }
                a["payload"] = p;
                a["expected_version"] = json!(0);
                self.call("lumathesis_open_task", json!({"request":a}), false)
            }
            "import_legacy_task" => {
                self.call("lumathesis_import_legacy_task", json!({"request":a}), false)
            }
            "get_task" | "list_tasks" => self.call(&format!("lumathesis_{op}"), a, false),
            "runner_snapshot" | "readiness" | "list_artifacts" => {
                let db = self.db()?;
                let t = task(&db, field(&a, "task_id")?)?;
                ensure!(
                    a.get("revision").is_none_or(|v| *v == t["revision"]),
                    "version_conflict"
                );
                if op == "runner_snapshot" {
                    return Ok(snapshot(&t));
                }
                let mut artifacts = Vec::new();
                for item in rows(&t, "artifacts")
                    .iter()
                    .filter(|it| it["stale"] != true)
                {
                    files::verified(&db, &t, item)?;
                    if a.get("artifact_type")
                        .is_none_or(|k| *k == item["artifact_type"])
                    {
                        artifacts.push(item);
                    }
                }
                if op == "readiness" {
                    return Ok(t["readiness"].clone());
                }
                Ok(json!({"task_id":a["task_id"],"revision":t["revision"],"artifacts":artifacts}))
            }
            alias => {
                let op = protocol::runner_alias(
                    alias.strip_prefix("runner_").context("unknown command")?,
                )
                .context("unknown runner")?;
                self.call(
                    &format!("lumathesis_runner_{op}"),
                    json!({"request":a}),
                    false,
                )
            }
        }
    }
    pub(super) fn advance(
        &self,
        db: &Connection,
        t: &mut Value,
        op: &str,
        req: &Value,
    ) -> Result<&'static str> {
        match op {
            "runner_request_revision" => {
                let prior = rows(t, "feedback")
                    .last()
                    .context("Web feedback required")?;
                ensure!(
                    prior["origin"] == "web_user"
                        && prior["scope"] == req["scope"]
                        && prior["feedback"] == req["feedback"]
                        && t["delivery"].is_null(),
                    "feedback must match the latest Web revision request"
                );
                ensure!(
                    t["last_revision_request"] != prior["created_at"],
                    "feedback already acknowledged"
                );
                t["last_revision_request"] = prior["created_at"].clone();
                Ok("runner.revision_acknowledged")
            }
            "runner_renew_delegated_grant" => {
                kernel::renew(t)?;
                Ok("runner.grant_reopened")
            }
            "runner_answer_host_materialized_stage" => kernel::materialize(self, db, t, req),
            "runner_materials" | "runner_bootstrap" => {
                if op == "runner_materials" {
                    ensure!(!rows(req, "materials_roots").is_empty(), "missing roots");
                    self.roots(t, &req["materials_roots"])?;
                } else {
                    ensure!(
                        t["runner_stage"].is_null(),
                        "already bootstrapped, use resume"
                    );
                }
                capture_inventory(t)?;
                issue(
                    t,
                    if t["configuration_origin"] == "web_user" {
                        "awaiting_research"
                    } else {
                        "awaiting_configuration"
                    },
                );
                Ok("runner.inventory")
            }
            "runner_resume" => {
                ensure!(t["runner_stage"].is_string(), "bootstrap first");
                ensure!(inventory(t)? == t["inventory"], "materials changed");
                Ok("runner.resumed")
            }
            "runner_answer_issue" => {
                validate_issue(t, req)?;
                ensure!(t["runner_stage"] == "awaiting_configuration", "wrong stage");
                let answer = &req["answer"];
                let config = answer.get("configuration").unwrap_or(answer);
                validate(include_str!("run-configuration.schema.json"), config)?;
                if config["interaction"]["mode"] == "delegated_local_test" {
                    ensure!(
                        config["interaction"]["grant"] == t["local_grant"]
                            && config["requested_scope"] == t["local_grant"]["requested_scope"],
                        "fresh Web grant required"
                    );
                    kernel::check_grant(
                        t,
                        field(
                            &json!({"key":t["local_grant"]["decision_classes"][0]}),
                            "key",
                        )?,
                    )?;
                }
                t["configuration"] = config.clone();
                t["configuration_origin"] = json!("agent");
                issue(t, "awaiting_research");
                Ok("runner.configured")
            }
            "runner_confirm_contribution" => {
                let d = rows(t, "decisions")
                    .iter()
                    .find(|d| {
                        d["decision_id"] == req["decision_id"]
                            && d["status"] == "resolved"
                            && d["decision_type"] == "contribution"
                    })
                    .context("Web contribution choice required")?;
                t["contribution_decision"] = d.clone();
                Ok("runner.contribution_bound")
            }
            "runner_figure_candidates" => {
                import_figure(db, t, &req["registration"])?;
                Ok("runner.candidate_registered")
            }
            "runner_final_mappings" => {
                register_mapping(db, t, &req["registration"])?;
                Ok("runner.mapping_registered")
            }
            "runner_academic_answer" => {
                validate_issue(t, req)?;
                let answer = &req["answer"];
                validate(include_str!("academic-stage-answer.schema.json"), answer)?;
                let stage = field(answer, "stage")?;
                ensure!(
                    answer["task_id"] == t["task_id"]
                        && answer["issue_id"] == req["issue_id"]
                        && t["runner_stage"] == stage
                        && (answer["expected_revision"] == t["revision"]
                            || answer["expected_revision"]
                                .as_str()
                                .and_then(|v| v.parse::<u64>().ok())
                                == t["revision"].as_u64()),
                    "stale answer"
                );
                verify_bindings(t, &answer["payload"])?;
                let next = match stage {
                    "awaiting_research" => "awaiting_contribution",
                    "awaiting_contribution" => {
                        let options=rows(&answer["payload"],"candidates").iter().map(|c|json!({
                            "option_id":c["candidate_id"],"label":c["statement"],"description":c["boundary_statement"]
                        })).collect::<Vec<_>>();
                        let decision = json!({"decision_id":format!("contribution-{}",uuid()),"task_version":t["task_version"],
                            "decision_type":"contribution","prompt":"请选择论文的主要贡献，并确认适用边界。","allowed_decisions":options,
                            "scope_refs":["contribution"],"requested_by_command_id":req["command_id"],"expires_at":null});
                        protocol::validate("request_decision", &decision)?;
                        self.apply(db, t, "request_decision", req, &decision, false)?;
                        let decision = records(t, "decisions")?
                            .last_mut()
                            .context("missing contribution")?;
                        decision["source_stage"] = json!("awaiting_contribution");
                        t["contribution_decision"] = Value::Null;
                        "awaiting_claim_graph"
                    }
                    "awaiting_claim_graph" => {
                        ensure!(
                            t["contribution_decision"]["status"] == "resolved",
                            "bind a Web contribution decision"
                        );
                        "awaiting_figure_intent"
                    }
                    "awaiting_figure_intent" => "awaiting_canonical",
                    "awaiting_canonical" => {
                        for kind in ["pdf", "docx", "tex"] {
                            ensure!(
                                rows(t, "artifacts")
                                    .iter()
                                    .any(|a| a["artifact_type"] == kind && a["stale"] != true),
                                "publish {kind} first"
                            );
                        }
                        "awaiting_review"
                    }
                    "awaiting_review" => {
                        let last = rows(t, "reviews")
                            .iter()
                            .rev()
                            .find(|r| r["stale"] != true)
                            .context("independent review required")?;
                        ensure!(
                            !rows(&answer["payload"], "producer_ids")
                                .contains(&last["reviewer_id"]),
                            "producer cannot review their own manuscript"
                        );
                        if last["decision"] == "block"
                            || rows(t, "findings").iter().any(|f| f["status"] == "open")
                        {
                            "awaiting_canonical"
                        } else {
                            ensure!(
                                last["decision"] == "pass",
                                "explicit review conclusion required"
                            );
                            "awaiting_package"
                        }
                    }
                    "awaiting_package" => {
                        files::prepare(
                            db,
                            t,
                            &json!({"scope":"local_delivery","required_formats":["pdf","docx","tex"]}),
                        )?;
                        "target_package_ready"
                    }
                    _ => bail!("invalid stage"),
                };
                t["stage_answers"][stage] = answer.clone();
                issue(t, next);
                Ok("runner.stage_recorded")
            }
            _ => bail!("unsupported runner command"),
        }
    }
}

fn verify_bindings(t: &mut Value, p: &Value) -> Result<()> {
    // Upstream uses different preimages for sources and identity attestations.
    if let Some(values) = p["input_artifacts"].as_object() {
        for (key, value) in values {
            if let Some(previous) = t["base_inputs"].get(key) {
                ensure!(previous == value, "immutable input changed: {key}");
            }
            t["base_inputs"][key] = value.clone();
        }
    }
    for source in rows(p, "sources") {
        let key = format!("source:{}", field(source, "source_id")?);
        let frozen = t["base_inputs"]
            .get(&key)
            .context("missing frozen source")?;
        ensure!(
            hash(format!("{frozen}\n")) == source["content_sha256"],
            "source hash mismatch: {key}"
        );
    }
    if let Some(producer) = p.get("producer") {
        let reviewer = &p["challenger"]["reviewer"];
        ensure!(
            p["challenger"]["status"] == "pass",
            "challenger blocked this stage"
        );
        for identity in [producer, reviewer] {
            let mut preimage = json!({});
            for name in ["principal_id", "session_id", "run_id", "independence_group"] {
                ensure!(
                    producer[name] != reviewer[name],
                    "shared review identity: {name}"
                );
                preimage[name] = identity[name].clone();
            }
            ensure!(
                hash(serde_json::to_vec(&preimage)?) == identity["provenance_sha256"]
                    && t["base_inputs"][field(identity, "attestation_input_id")?] == *identity,
                "unbound identity attestation"
            );
        }
    }
    for figure in rows(&p["intent"], "figures") {
        if let Some(comp) = figure.get("independent_comparison") {
            ensure!(
                comp["reviewer_id"] != p["intent"]["producer_id"]
                    && !rows(comp, "producer_ids").contains(&comp["reviewer_id"]),
                "figure reviewer is a producer"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn standalone_contracts_compile() {
        for source in [
            include_str!("academic-stage-answer.schema.json"),
            include_str!("figure-reference-mapping.schema.json"),
            include_str!("figure-candidate-registration.schema.json"),
            include_str!("figure-final-mapping-registration.schema.json"),
            include_str!("integration-job.schema.json"),
            include_str!("run-configuration.schema.json"),
        ] {
            let schema: Value = serde_json::from_str(source).unwrap();
            jsonschema::validator_for(&schema).unwrap();
        }
    }
    #[test]
    fn source_hash_requires_frozen_bytes_and_newline() {
        let mut t = json!({});
        let src = json!({"title":"test","year":2026});
        let mut p = json!({"input_artifacts":{"source:a":src},"sources":[{"source_id":"a","content_sha256":hash(format!("{src}\n"))}]});
        verify_bindings(&mut t, &p).unwrap();
        p["sources"][0]["content_sha256"] = json!(hash(src.to_string()));
        assert!(verify_bindings(&mut t, &p).is_err());
    }
}
