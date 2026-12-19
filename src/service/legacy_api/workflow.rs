use super::*;
use std::collections::HashSet;

pub(super) fn ready(progress: &Value) -> bool {
    progress["is_complete"] == true
        && [
            "scientific_content_ready",
            "visual_ready",
            "citation_verified",
            "metadata_ready",
            "artifact_portable",
        ]
        .iter()
        .all(|k| progress["readiness"][*k] == true)
}

impl Job {
    pub(super) fn settings(&self) -> Result<Value> {
        let path = self.out.join("quilltrace_config.json");
        let input = crate::compat::config_path(&self.out);
        let value = self.optional(&input)?;
        Ok(
            json!({"exists":value.is_object(),"values":value,"output_dir":self.out,"config_file":path,"using_previous_config":input!=path,"entry_command":"/quilltrace"}),
        )
    }
    pub(super) fn configuration(&self, t: &mut Value, p: &Value) -> Result<()> {
        ensure!(
            effective(t) == "initialized",
            "configuration is locked after handoff"
        );
        let mut config = json!({"tier":"flash","output_language":"zh","word_output":"docx","translation_package":"none",
            "reference_mode":"local_first","reference_paths":["."],"citation_target_count":20,"author_voice_restoration":"off",
            "humanize_tier":"none","detection_platform":"general","ui_language":"zh","target_name":"","materials_dir":"",
            "draft_path":"","user_motivation":"","official_urls":[],"special_requirements":[]});
        for (k, v) in p.as_object().context("invalid configuration")? {
            config[k] = v.clone();
        }
        if p.get("author_voice_restoration").is_none() {
            config["author_voice_restoration"] = json!(match p["humanize_tier"].as_str() {
                Some("heavy") => "strict",
                Some("light" | "medium") => "standard",
                _ => "off",
            });
        }
        for (key, valid) in [
            ("workflow", "rewrite_existing build_from_materials"),
            ("scene", "journal conference report_review competition"),
            ("tier", "flash pro"),
            ("output_language", "en zh"),
            ("word_output", "none docx"),
            ("translation_package", "none zh"),
            ("reference_mode", "local_first specified_paths web"),
            ("author_voice_restoration", "off standard strict"),
            ("humanize_tier", "none light medium heavy"),
            ("detection_platform", "cnki weipu general"),
            ("ui_language", "zh en"),
        ] {
            let value = field(&config, key)?;
            ensure!(
                valid.split_whitespace().any(|v| v == value),
                "unsupported configuration.{key}"
            );
        }
        for key in [
            "target_name",
            "materials_dir",
            "draft_path",
            "user_motivation",
        ] {
            config[key] = json!(config[key].as_str().context("expected text")?.trim());
        }
        field(&config, "target_name")?;
        for key in ["official_urls", "reference_paths", "special_requirements"] {
            let mut values = Vec::new();
            for item in config[key].as_array().context("expected text list")? {
                let text = item.as_str().context("invalid value")?.trim();
                if !text.is_empty() {
                    values.push(text);
                }
            }
            if key == "reference_paths" && values.is_empty() {
                values.push(".");
            }
            config[key] = json!(values);
        }
        ensure!(
            matches!(config["citation_target_count"].as_u64(), Some(1..=500)),
            "citation_target_count must be 1..500"
        );
        self.save(&self.out.join("quilltrace_config.json"), &config)?;
        let markdown = format!(
            "# QuillTrace\n\n~~~json\n{}\n~~~\n",
            serde_json::to_string_pretty(&config)?
        );
        self.write(&self.out.join("quilltrace_config.md"), markdown)?;
        event(
            t,
            "quilltrace.configuration.saved",
            json!({"target_name":config["target_name"]}),
        )
    }
    pub(super) fn progress(&self, t: &Value) -> Result<Value> {
        for name in [
            "progress.json",
            "progress_check.json",
            "paper_progress.json",
        ] {
            let path = self.out.join(name);
            if path.try_exists()? {
                return self.json(&path);
            }
        }
        Ok(t["context"]["paper_progress"].clone())
    }
    fn requests(&self) -> Result<Value> {
        self.optional(&scoped(
            &self.out,
            self.job["paper"]["figure_requests"]
                .as_str()
                .unwrap_or("figure_requests.json"),
        )?)
    }
    pub(super) fn snapshot(&self, t: &Value, host: &str) -> Result<Value> {
        let text = |name: &str| -> Result<Option<String>> {
            let path = self.out.join(name);
            if !path.try_exists()? {
                return Ok(None);
            }
            Ok(Some(String::from_utf8(read(
                &self.root,
                &path,
                1024 * 1024,
            )?)?))
        };
        let pending = rows(t, "issues")
            .iter()
            .filter(|i| i["status"] == "open")
            .collect::<Vec<_>>();
        let manuscript = self.manuscript(t);
        let action = if !pending.is_empty() {
            "needs_user_input"
        } else {
            match effective(t) {
                "initialized" => "advance",
                "awaiting_candidates" => "author_candidates",
                "awaiting_review" => "request_human_review",
                "figures_confirmed" => "assemble",
                "awaiting_paper_integration" => "continue_paper",
                "canonical_paper_ready" if manuscript["confirmed_current"] != true => {
                    "review_manuscript_revision"
                }
                "canonical_paper_ready" => "choose_publication_operation",
                "target_profile_ready" => "prepare_target_materials",
                "rebuttal_validated" => "render_rebuttal",
                "rebuttal_materials_ready" => "review_rebuttal_materials",
                "destination_rebuild_ready" => "rebuild_for_destination",
                "awaiting_external_authorization" => "request_external_authorization",
                _ => "inspect",
            }
        };
        let job_id = &self.job["job_id"];
        let paper = json!({"contribution":text("confirmed_contribution.md")?,"motivation":text("confirmed_motivation.md")?,
            "requests":self.requests()?,"progress":self.progress(t)?});
        let projection = json!({"protocol_version":"1.1","job_id":job_id,"host":host,"stage":t["stage"],"action":action,
            "instruction":t["next_action"],"events":pending.iter().map(|i|json!({"type":"quilltrace5.needs_user_input","issue":i})).collect::<Vec<_>>(),
            "artifacts":{"job":self.path,"state":self.state_path,"paper_output":self.out,"figure_job":self.figures},
            "continue_signal":{"schema_version":"1.0","job_id":job_id,"signal_type":"continue","source":host}});
        let publication = self.publication(t, &manuscript);
        let mut body = self.optional(&self.out.join("figure_body_contract.json"))?;
        if crate::compat::marker(&body["contract_type"], "quilltrace.figure.body") {
            body["contract_type"] = json!("quilltrace.figure.body");
        }
        Ok(
            json!({"job":{"job_id":job_id,"host":host},"state":t,"paper":paper,
            "review":self.optional(&self.figures.join("review/review-data.json"))?,"host_next":projection,
            "configuration":self.settings()?,"deliverables":{"products":manuscript["products"],"hashes":manuscript["hashes"]},
            "manuscript":manuscript,"publication_cycle":publication,
            "body_contract":body,
            "workflow":{"stage":t["stage"],"open_issues":pending,"next_action":t["next_action"],"external_action_authorized":false}}),
        )
    }
    fn handoff(&self) -> Result<Value> {
        let mandatory = json!([
            "quilltrace_config.json",
            "confirmed_motivation.md",
            "confirmed_contribution.md",
            "section_blueprints.md"
        ]);
        for item in self.job["paper"]
            .get("required_artifacts")
            .unwrap_or(&mandatory)
            .as_array()
            .context("invalid artifacts")?
        {
            let name = item.as_str().context("invalid artifact")?;
            let path = if name == "quilltrace_config.json" {
                crate::compat::config_path(&self.out)
            } else {
                scoped(&self.out, name)?
            };
            ensure!(
                file(&self.root, &path)?.metadata()?.len() > 0,
                "empty artifact"
            );
        }
        let requests = self.requests()?;
        runner::validate(include_str!("figure-requests.schema.json"), &requests)?;
        let mut seen = HashSet::new();
        for fig in rows(&requests, "figures") {
            ensure!(seen.insert(field(fig, "figure_id")?), "duplicate figure ID");
            for field in [
                "source_data",
                "data_evidence",
                "reference_assets",
                "candidate_reference_assets",
            ] {
                for item in rows(fig, field) {
                    let path = scoped(&self.root, item.as_str().context("invalid figure source")?)?;
                    file(&self.root, &path)?;
                }
            }
        }
        Ok(requests)
    }
    fn drawing_config(&self, requests: &Value) -> Value {
        let mut cfg = self.job["figure"].clone();
        cfg["project_id"] = requests["paper_id"].clone();
        cfg["figures"] = json!(
            rows(requests, "figures")
                .iter()
                .filter(|f| f["decision"] != "keep" && f["publication_role"] != "omit")
                .collect::<Vec<_>>()
        );
        cfg
    }

    // External candidates keep the legacy review contract. Native figures also
    // require their original data, editable source and all exports to match.
    fn check_generated(&self, t: &Value, requests: &Value, assets: &[Value]) -> Result<()> {
        let mut ranking = None;
        for asset in assets {
            let id = field(asset, "figure_id")?;
            let choice = field(asset, "selected_candidate")?;
            if choice == "existing" {
                continue;
            }
            let key = format!("{id}/{choice}");
            let pinned = &t["context"]["figmirror"]["generated"][&key];
            if pinned.is_null() {
                continue;
            }
            let manifest = self
                .figures
                .join("candidates")
                .join(id)
                .join(choice)
                .join("candidate.json");
            ensure!(
                self.sha(&manifest)? == *pinned,
                "generated manifest changed for {key}"
            );
            if ranking.is_none() {
                ranking = Some(crate::figmirror::rank(
                    &self.root,
                    &self.figures,
                    &self.drawing_config(requests),
                )?);
            }
            let report = ranking.as_ref().context("missing rank")?;
            let result = rows(report, "figures")
                .iter()
                .find(|v| v["figure_id"] == id)
                .and_then(|v| {
                    rows(v, "candidates")
                        .iter()
                        .find(|c| c["candidate_id"] == choice)
                })
                .context("unknown generated candidate")?;
            ensure!(
                result["status"] == "PASS",
                "{key} failed source or quality checks: {}",
                result["failures"]
            );
            let name = Path::new(field(asset, "source")?)
                .file_name()
                .and_then(|s| s.to_str())
                .context("invalid figure file")?;
            ensure!(
                result["exports_sha256"][name] == asset["sha256"],
                "generated candidate changed for {key}"
            );
        }
        Ok(())
    }

    fn selected(&self, fig: &Value, candidate: &str) -> Result<PathBuf> {
        if candidate == "existing" {
            ensure!(
                matches!(
                    fig["decision"].as_str(),
                    Some("keep" | "redesign" | "improve")
                ),
                "existing not allowed"
            );
            let p = scoped(&self.root, field(fig, "current_figure")?)?;
            file(&self.root, &p)?;
            return Ok(p);
        }
        ensure!(
            fig["decision"] != "keep"
                && (matches!(candidate, "A" | "B")
                    || candidate == "C" && self.job["figure"]["candidate_count"] == 3),
            "unexpected candidate"
        );
        let base = self
            .figures
            .join("candidates")
            .join(field(fig, "figure_id")?)
            .join(candidate);
        let preferred = self.job["figure"]["preferred_format"]
            .as_str()
            .unwrap_or("pdf");
        for ext in [preferred, "svg", "png", "pdf"] {
            let path = base.join(format!("figure.{ext}"));
            if path.try_exists()? {
                file(&self.root, &path)?;
                return Ok(path);
            }
        }
        bail!("missing selected candidate")
    }
    fn selection(&self, requests: &Value, decision: &Value) -> Result<Vec<Value>> {
        let mut assets = Vec::new();
        if !decision.is_null() {
            runner::validate(include_str!("review-decision.schema.json"), decision)?;
            ensure!(
                decision["project_id"] == requests["paper_id"],
                "review project mismatch"
            );
            ensure!(
                rows(requests, "figures").len() == rows(decision, "figures").len(),
                "incomplete selection"
            );
        }
        for fig in rows(requests, "figures") {
            let id = field(fig, "figure_id")?;
            let choice = if decision.is_null() {
                "existing"
            } else {
                let entry = rows(decision, "figures")
                    .iter()
                    .find(|f| f["figure_id"] == id)
                    .context("missing figure")?;
                let mut panels = HashSet::new();
                for panel in rows(entry, "panel_decisions") {
                    ensure!(
                        panels.insert(field(panel, "panel_id")?),
                        "duplicate panel ID"
                    );
                }
                ensure!(
                    panels.is_empty()
                        || !matches!(
                            entry["selected_candidate"].as_str(),
                            Some("existing" | "omitted")
                        ),
                    "unexpected panel decisions"
                );
                field(entry, "selected_candidate")?
            };
            if fig["publication_role"] == "omit" {
                ensure!(
                    decision.is_null() || choice == "omitted",
                    "omitted figure cannot select a candidate"
                );
                continue;
            }
            let source = self.selected(fig, choice)?;
            let ext = source
                .extension()
                .and_then(|v| v.to_str())
                .context("figure extension")?
                .to_ascii_lowercase();
            ensure!(
                matches!(ext.as_str(), "png" | "svg" | "pdf" | "jpg" | "jpeg"),
                "unsupported figure"
            );
            let target = self.final_dir.join("figures").join(format!("{id}.{ext}"));
            assets.push(json!({"figure_id":id,"selected_candidate":choice,"source":source,"target":target,"sha256":self.sha(&source)?,
                "claim":fig["claim"],"caption":fig["caption"],"label":fig["label"]}));
        }
        Ok(assets)
    }
    fn assemble(&self, t: &mut Value, assets: &[Value]) -> Result<()> {
        for asset in assets {
            let target = Path::new(field(asset, "target")?);
            let data = read(&self.root, Path::new(field(asset, "source")?), 128 << 20)?;
            ensure!(
                asset["sha256"] == hash(&data) && !data.is_empty(),
                "candidate changed"
            );
            if target.try_exists()? {
                ensure!(
                    self.sha(target)? == asset["sha256"],
                    "refusing to replace an existing figure with different bytes"
                );
            } else {
                self.write(target, data)?;
            }
        }
        let contract = json!({"schema_version":"1.0","job_id":self.job["job_id"],"figures":assets});
        self.save(
            &self.final_dir.join("figure_integration_manifest.json"),
            &contract,
        )?;
        self.save(&self.out.join("figure_body_contract.json"), &contract)?;
        t["context"]["body_contract"] = json!(self.out.join("figure_body_contract.json"));
        t["stage"] = json!("awaiting_paper_integration");
        t["next_action"] =
            json!("Integrate figures and refresh progress.json after the five readiness checks.");
        event(
            t,
            "integration.figure_assets_ready",
            json!({"figures":assets.len()}),
        )
    }
    pub(super) fn advance(&self, t: &mut Value) -> Result<()> {
        ensure!(
            !rows(t, "issues").iter().any(|i| i["status"] == "open"),
            "resolve open issues first"
        );
        if t["stage"] == "blocked" {
            t["stage"] = json!(effective(t));
            t.as_object_mut().context("state")?.remove("blocked_from");
            t.as_object_mut().context("state")?.remove("last_error");
            event(t, "integration.resumed", json!({}))?;
        }
        if canonical(t) {
            return Ok(());
        }
        if t["stage"] == "awaiting_review" {
            return Ok(());
        }
        let requests = match self.handoff() {
            Ok(r) => r,
            Err(e) => {
                t["blocked_from"] = t["stage"].clone();
                t["stage"] = json!("blocked");
                t["last_error"] = json!(format!("{e:#}"));
                t["next_action"] = json!("Fix the missing or invalid handoff and retry.");
                return event(t, "integration.blocked", json!({"error":t["last_error"]}));
            }
        };
        if matches!(effective(t), "initialized" | "awaiting_candidates") {
            let ids = if self.job["figure"]["candidate_count"] == 3 {
                vec!["A", "B", "C"]
            } else {
                vec!["A", "B"]
            };
            let mut plan = Vec::new();
            let mut missing = Vec::new();
            let config = self.drawing_config(&requests);
            if !rows(&config, "figures").is_empty() {
                t["context"]["figmirror"] = match crate::figmirror::prepare_handoff(
                    &self.root,
                    &self.figures,
                    &config,
                ) {
                    Ok(result) => {
                        json!({"ranking":self.figures.join("ranking.json"),"decision":result["decision"],"deferred":result["deferred"],"generated":{}})
                    }
                    Err(e) => json!({"generation_error":format!("{e:#}"),"generated":{}}),
                };
            }
            for fig in rows(&requests, "figures")
                .iter()
                .filter(|f| f["decision"] != "keep" && f["publication_role"] != "omit")
            {
                let id = field(fig, "figure_id")?;
                for candidate in &ids {
                    let base = self.figures.join("candidates").join(id).join(candidate);
                    for name in [
                        "candidate.json",
                        "authoring_report.json",
                        "panel_manifest.json",
                    ] {
                        let path = base.join(name);
                        let file = self.optional(&path)?;
                        if file.is_null() {
                            missing.push(path);
                        } else if name == "candidate.json"
                            && file["engine"] == crate::figmirror::ENGINE
                        {
                            t["context"]["figmirror"]["generated"][format!("{id}/{candidate}")] =
                                self.sha(&path)?;
                        }
                    }
                    if self.selected(fig, candidate).is_err() {
                        missing.push(base.join("figure.svg"));
                    }
                    plan.push(json!({"figure_id":id,"candidate_id":candidate,"directory":base}));
                }
            }
            t["context"]["paper_id"] = requests["paper_id"].clone();
            if !plan.is_empty() {
                self.save(
                    &self.figures.join("generation_plan.json"),
                    &json!({"paper_id":requests["paper_id"],"candidates":plan}),
                )?;
                t["context"]["missing_candidate_artifacts"] = json!(missing);
                if !missing.is_empty() {
                    t["stage"] = json!("awaiting_candidates");
                    t["next_action"] = json!("Author and finalize the missing figure candidates.");
                } else {
                    t["stage"] = json!("awaiting_review");
                    t["next_action"] = json!("Review and select one candidate per figure.");
                }
                return event(t, "figmirror.plan_ready", json!({"missing":missing.len()}));
            }
            self.assemble(t, &self.selection(&requests, &Value::Null)?)?;
        }
        if effective(t) == "awaiting_paper_integration" {
            let contract = self.json(&self.out.join("figure_body_contract.json"))?;
            for asset in rows(&contract, "figures") {
                if let Some(p) = asset["target"].as_str() {
                    ensure!(
                        self.sha(Path::new(p))? == asset["sha256"],
                        "assembled asset changed"
                    );
                }
            }
            let report = self.progress(t)?;
            t["context"]["paper_progress"] = report.clone();
            if ready(&report) {
                t["stage"] = json!("canonical_paper_ready");
                t["next_action"] = json!(
                    "Inspect the canonical manuscript and refresh receipts before Web confirmation."
                );
                event(
                    t,
                    "quilltrace.final_audit_confirmed",
                    json!({"readiness":report["readiness"]}),
                )?;
            }
        }
        Ok(())
    }
    pub(super) fn workflow_input(
        &self,
        s: &Service,
        t: &mut Value,
        op: &str,
        p: &Value,
    ) -> Result<Option<Value>> {
        match op {
            "record_signal" => {
                ensure!(
                    p["schema_version"] == "1.0" && p["job_id"] == self.job["job_id"],
                    "signal job mismatch"
                );
                let kind = field(p, "signal_type")?;
                let source = field(p, "source")?;
                ensure!(
                    HOSTS.contains(&source) || matches!(source, "user" | "ui"),
                    "unknown signal source"
                );
                ensure!(
                    matches!(
                        kind,
                        "continue"
                            | "motivation_confirmed"
                            | "contribution_confirmed"
                            | "figure_review_confirmed"
                    ),
                    "unknown signal"
                );
                if (kind != "continue" || matches!(source, "user" | "ui"))
                    && let Some(prompt) = self.approval(s, t, op, p, &Value::Null)?
                {
                    return Ok(Some(prompt));
                }
                let mut signal = p.clone();
                signal["recorded_at"] = json!(stamp());
                records(t, "signals")?.push(signal);
                event(t, "integration.signal", p.clone())?;
                if kind == "continue" {
                    self.advance(t)?;
                }
            }
            "record_decision" => {
                ensure!(t["stage"] == "awaiting_review", "not awaiting review");
                let mut normalized = p.clone();
                if matches!(normalized["schema_version"].as_str(), Some("0.5" | "1.0")) {
                    normalized["schema_version"] = json!("1.1");
                    for item in records(&mut normalized, "figures")? {
                        ensure!(item.is_object(), "invalid figure decision");
                        if item.get("panel_decisions").is_none() {
                            item["panel_decisions"] = json!([]);
                        }
                    }
                }
                let p = &normalized;
                let requests = self.handoff()?;
                let assets = self.selection(&requests, p)?;
                self.check_generated(t, &requests, &assets)?;
                let evidence =
                    json!({"figures":assets,"request_sha256":hash(requests.to_string())});
                if let Some(prompt) = self.approval(s, t, op, p, &evidence)? {
                    return Ok(Some(prompt));
                }
                self.save(&self.figures.join("review/review_decision.json"), p)?;
                event(
                    t,
                    "figmirror.decision_recorded",
                    json!({"figures":assets.len()}),
                )?;
                if rows(p, "figures").iter().any(|f| {
                    rows(f, "panel_decisions")
                        .iter()
                        .any(|panel| panel["action"] == "revise")
                }) {
                    t["stage"] = json!("awaiting_candidates");
                    t["next_action"] =
                        json!("Revise the selected panels and finalize candidates again.");
                } else {
                    self.assemble(t, &assets)?;
                    self.advance(t)?;
                }
            }
            "answer_user_input" => {
                let id = identifier(field(p, "issue_id")?)?;
                let idx = rows(t, "issues")
                    .iter()
                    .position(|i| i["issue_id"] == id)
                    .context("unknown issue")?;
                let issue = &t["issues"][idx];
                ensure!(
                    field(p, "resume_token")? == field(&issue["resume"], "token")?,
                    "invalid resume token"
                );
                let action = field(p, "action")?;
                ensure!(
                    rows(issue, "allowed_actions").iter().any(|v| v == action),
                    "action not allowed"
                );
                ensure!(
                    action != "answer" || field(p, "answer").is_ok(),
                    "answer required"
                );
                ensure!(
                    action != "acknowledge"
                        || rows(issue, "missing_fields").is_empty()
                            && rows(issue, "missing_materials").is_empty(),
                    "material or answers required"
                );
                ensure!(
                    action != "provide_material" || !rows(p, "materials").is_empty(),
                    "missing materials"
                );
                let mut assets = json!({});
                for rel in rows(p, "materials") {
                    let name = rel.as_str().context("invalid path")?;
                    let value = self.sha(&scoped(&self.root, name)?)?;
                    ensure!(value.is_string(), "missing material");
                    assets[name] = value;
                }
                ensure!(issue["status"] == "open", "already resolved");
                ensure!(
                    matches!(action, "answer" | "provide_material" | "acknowledge"),
                    "retry the original command after resolving its cause"
                );
                if let Some(prompt) = self.approval(s, t, op, p, &assets)? {
                    return Ok(Some(prompt));
                }
                let issue = &mut t["issues"][idx];
                issue["resolution"] = json!({"source":"user","action":action,"answer":p["answer"],"materials":p["materials"]});
                issue["status"] = json!("resolved");
                issue["resolved_at"] = json!(stamp());
                self.save(
                    &self
                        .out
                        .join("user_input/issues")
                        .join(format!("{id}.resolved.json")),
                    issue,
                )?;
                if t["stage"] == "blocked"
                    && !rows(t, "issues").iter().any(|v| v["status"] == "open")
                {
                    t["stage"] = json!(effective(t));
                    t.as_object_mut().context("state")?.remove("blocked_from");
                    t.as_object_mut().context("state")?.remove("last_error");
                    t["next_action"] = json!("Resume the previous stage.");
                }
                event(
                    t,
                    "needs_user_input.resolved",
                    json!({"issue_id":id,"action":action}),
                )?;
            }
            _ => bail!("unsupported legacy input"),
        }
        Ok(None)
    }
}
