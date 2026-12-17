//! Local contract checks only. Never run job-specified scripts or submit externally.
use super::*;
use std::collections::{BTreeMap, HashSet};

const OPS: [(&str, &str, &str, &str); 5] = [
    (
        "profile_check",
        "profile",
        "PROFILE_VALID",
        "target_profile_ready",
    ),
    (
        "assemble",
        "profile plan",
        "BUNDLE_READY",
        "target_bundle_ready",
    ),
    (
        "rebuttal_check",
        "review_round",
        "REBUTTAL_VALID",
        "rebuttal_validated",
    ),
    (
        "rebuttal_render",
        "review_round",
        "REBUTTAL_READY",
        "rebuttal_materials_ready",
    ),
    (
        "transfer_plan",
        "origin_profile destination_profile transfer_request",
        "READY_TO_REBUILD",
        "destination_rebuild_ready",
    ),
];
fn profile(p: &Value) -> Result<()> {
    ensure!(p["schema_version"] == "1.0", "expected profile 1.0");
    field(&p["target"], "name")?;
    field(&p["target"], "article_type")?;
    chrono::NaiveDate::parse_from_str(field(&p["target"], "researched_at")?, "%Y-%m-%d")?;
    let mut seen = HashSet::new();
    let mut official = false;
    for source in rows(p, "sources") {
        ensure!(seen.insert(field(source, "id")?), "duplicate source");
        let url = field(source, "url")?;
        ensure!(
            url.starts_with("https://") || url.starts_with("http://"),
            "invalid source URL"
        );
        chrono::NaiveDate::parse_from_str(field(source, "checked_at")?, "%Y-%m-%d")?;
        official |= source["authority"] == "official";
    }
    ensure!(
        official && !rows(&p["format"], "manuscript_formats").is_empty(),
        "official sources and manuscript formats required"
    );
    for key in [
        "front_matter",
        "introduction",
        "methods_or_approach",
        "results_or_analysis",
        "discussion_and_conclusion",
    ] {
        let section = &p["five_part_preferences"][key];
        ensure!(
            !rows(section, "preferred_moves").is_empty()
                && section["avoid"].is_array()
                && section["evidence_expectations"].is_array(),
            "missing five-part preference {key}"
        );
    }
    let mut requirements = HashSet::new();
    for item in rows(p, "package_requirements") {
        ensure!(
            requirements.insert(field(item, "id")?)
                && !rows(item, "accepted_extensions").is_empty(),
            "invalid package requirement"
        );
        ensure!(
            matches!(
                field(item, "disposition")?,
                "required" | "conditional" | "optional"
            ),
            "invalid requirement disposition"
        );
    }
    ensure!(!requirements.is_empty(), "missing package requirements");
    Ok(())
}
fn top(base: &Path, file: &Value, root: &Path) -> Result<()> {
    let project = base.join(field(file, "project_root")?).canonicalize()?;
    ensure!(project == root, "publication project_root mismatch");
    Ok(())
}

impl Job {
    pub(super) fn publication(&self, t: &Value, m: &Value) -> Value {
        let enabled = self.job["publication"]["enabled"] != false;
        let allowed = OPS
            .iter()
            .filter(|(k, ..)| {
                enabled && canonical(t) && (*k != "assemble" || m["confirmed_current"] == true)
            })
            .map(|r| r.0)
            .collect::<Vec<_>>();
        let ctx = &t["context"]["publication_cycle"];
        json!({"enabled":enabled,"stage":effective(t),"canonical_paper_ready":canonical(t),"allowed_operations":allowed,"latest":ctx["latest"],
            "history":rows(ctx,"history"),"external_action_authorized":false,
            "assemble_gate":{"confirmed_current":m["confirmed_current"]==true,"revision_id":m["revision"]["revision_id"]},
            "submission_bundle_ready":m["confirmed_current"]==true && ctx["latest"]["result"]["signals"]["submission_bundle_ready"]==true})
    }
    fn external_file(&self, base: &Path, name: &str) -> Result<PathBuf> {
        let p = base.join(name);
        ensure!(!p.is_symlink(), "linked file rejected");
        let source = scoped(&self.root, p.canonicalize()?)?;
        file(&self.root, &source)?;
        Ok(source)
    }
    fn verify(&self, base: &Path, receipt: &Value) -> Result<()> {
        let path = self.external_file(base, field(receipt, "path")?)?;
        ensure!(
            self.sha(&path)? == receipt["sha256"],
            "invalid receipt hash for {}",
            path.display()
        );
        Ok(())
    }
    fn bundle(
        &self,
        base: &Path,
        p: &Value,
        profile: &Value,
        digest: &Value,
        m: &Value,
    ) -> Result<Vec<Value>> {
        top(base, p, &self.root)?;
        ensure!(
            p["target_name"] == profile["target"]["name"] && p["target_profile_sha256"] == *digest,
            "target profile changed"
        );
        for id in [
            "target_selected",
            "author_identity_and_order",
            "declarations_approved",
            "exclusive_submission",
        ] {
            ensure!(
                rows(p, "author_confirmations")
                    .iter()
                    .any(|r| r["id"] == id && r["status"] == "confirmed"),
                "author confirmation required: {id}"
            );
        }
        let mut items = BTreeMap::new();
        for item in rows(p, "items") {
            ensure!(
                items.insert(field(item, "requirement_id")?, item).is_none(),
                "duplicate package item"
            );
        }
        let mut staged = Vec::new();
        let mut names = HashSet::new();
        let mut manuscript = false;
        for require in rows(profile, "package_requirements") {
            let id = field(require, "id")?;
            let required = match field(require, "disposition")? {
                "required" => true,
                "optional" => false,
                _ => match require["condition_status"].as_str() {
                    Some("applies") => true,
                    Some("not_applicable") => false,
                    _ => bail!("unresolved condition on {id}"),
                },
            };
            let item = items.remove(id);
            if !required && item.is_none_or(|v| v["status"] == "not_applicable") {
                continue;
            }
            let item = item.with_context(|| format!("missing package item {id}"))?;
            ensure!(item["status"] == "ready", "unready package item {id}");
            let path = self.external_file(base, field(item, "source_path")?)?;
            let filename = item["output_name"]
                .as_str()
                .or_else(|| path.file_name()?.to_str())
                .context("invalid filename")?;
            clean(Path::new(filename))?;
            ensure!(
                Path::new(filename).components().count() == 1
                    && names.insert(filename.to_lowercase()),
                "unsafe or duplicate package name"
            );
            let ext = path
                .extension()
                .and_then(|v| v.to_str())
                .context("missing extension")?;
            ensure!(
                Path::new(filename)
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case(ext))
                    && rows(require, "accepted_extensions").iter().any(|v| v
                        .as_str()
                        .is_some_and(|s| s.trim_start_matches('.').eq_ignore_ascii_case(ext))),
                "extension mismatch"
            );
            ensure!(
                !rows(item, "validation_receipts").is_empty(),
                "missing validation receipt"
            );
            for receipt in rows(item, "validation_receipts") {
                self.verify(base, receipt)?;
            }
            let digest = self.sha(&path)?;
            manuscript |= ["source_sha256", "pdf_sha256", "word_sha256"]
                .iter()
                .any(|k| m["hashes"][*k] == digest);
            staged.push(
                json!({"source":path,"output_name":filename,"requirement_id":id,"sha256":digest}),
            );
        }
        ensure!(
            items.is_empty() && manuscript,
            "unknown requirement or no current manuscript in bundle"
        );
        Ok(staged)
    }
    fn review_round(&self, base: &Path, r: &Value) -> Result<String> {
        top(base, r, &self.root)?;
        ensure!(
            matches!(
                field(r, "decision_type")?,
                "minor_revision" | "major_revision" | "reject_and_resubmit"
            ),
            "invalid decision type"
        );
        let n = r["round_number"].as_u64().context("round_number")?;
        ensure!(
            n > 0 && !rows(r, "source_decision_files").is_empty(),
            "decision evidence is required"
        );
        for receipt in rows(r, "source_decision_files") {
            self.verify(base, receipt)?;
        }
        if n > 1 {
            self.verify(base, &r["previous_round"])?;
        }
        let mut text = format!(
            "# {}\n\n{}\n",
            field(r, "round_id")?,
            field(r, "cover_note")?
        );
        let mut ids = HashSet::new();
        let pattern = regex::Regex::new(r"^(E|R\d+)\.C\d+(\.\d+)?$")?;
        for comment in rows(r, "comments") {
            let id = field(comment, "id")?;
            ensure!(pattern.is_match(id) && ids.insert(id), "invalid comment id");
            let quote = field(comment, "quoted_comment")?.trim();
            ensure!(
                hash(quote) == comment["quoted_comment_sha256"],
                "comment quote changed"
            );
            field(comment, "atomic_issue")?;
            ensure!(
                comment["author_intent"]["status"] == "confirmed",
                "unconfirmed author intent"
            );
            field(&comment["author_intent"], "position")?;
            let strategy = field(comment, "strategy")?;
            ensure!(
                matches!(
                    strategy,
                    "accept" | "clarify" | "defend" | "experiment" | "partial" | "cannot_complete"
                ),
                "unknown response strategy"
            );
            if matches!(strategy, "defend" | "cannot_complete") {
                field(comment, "constraint_or_evidence")?;
            }
            let evidence = rows(comment, "evidence");
            ensure!(
                evidence
                    .iter()
                    .all(|v| v["verification_status"] == "verified"),
                "unverified response evidence"
            );
            if strategy == "experiment" {
                ensure!(
                    evidence
                        .iter()
                        .any(|e| e["type"] == "new_result" || e["type"] == "new_analysis"),
                    "missing experiment evidence"
                );
            }
            let response = &comment["response"];
            ensure!(response["status"] == "final", "unfinished response");
            text.push_str(&format!(
                "\n## {id}\n\n> {}\n\n{}\n",
                quote.replace('\n', "\n> "),
                field(response, "final_text")?
            ));
            for change in rows(comment, "manuscript_changes") {
                ensure!(change["status"] == "verified", "unverified change");
                text.push_str(&format!(
                    "\n- {} · {}\n",
                    field(change, "locator")?,
                    field(change, "summary")?
                ));
            }
        }
        ensure!(!ids.is_empty(), "no reviewer comments");
        for dim in [
            "scientific_content",
            "visual",
            "citation",
            "metadata",
            "artifact",
        ] {
            ensure!(
                rows(r, "revalidation").iter().any(|v| v["dimension"] == dim
                    && matches!(v["status"].as_str(), Some("passed" | "not_affected"))),
                "missing revalidation for {dim}"
            );
        }
        Ok(text)
    }
    pub(super) fn publish(&self, s: &Service, t: &mut Value, p: &Value) -> Result<Option<Value>> {
        ensure!(
            self.job["publication"]["enabled"] != false
                && canonical(t)
                && workflow::ready(&self.progress(t)?),
            "publication requires an enabled canonical job with five readiness checks"
        );
        let op = field(p, "operation")?;
        let &(_, required, outcome, stage) = OPS
            .iter()
            .find(|o| o.0 == op)
            .context("unknown publication operation")?;
        let mut inputs = json!({});
        let mut hashes = json!({});
        let mut bases = BTreeMap::new();
        for key in required.split_whitespace() {
            let path = scoped(&self.root, field(&p["inputs"], key)?)?;
            let bytes = read(&self.root, &path, 8 << 20)?;
            let v: Value = serde_json::from_slice(&bytes)?;
            ensure!(
                v["schema_version"] == "1.0",
                "expected {key} schema_version 1.0"
            );
            if key.ends_with("profile") {
                profile(&v)?;
            }
            bases.insert(key, path.parent().context("missing parent")?.to_owned());
            hashes[key] = json!(hash(bytes));
            inputs[key] = v;
        }
        let id = uuid();
        let invocation = match self.job["publication"]["invocation_dir"].as_str() {
            Some(name) => scoped(&self.root, name)?,
            None => self.out.join("publication_cycle/invocations"),
        };
        let dir = match p["outputs"]["directory"].as_str() {
            Some(name) => scoped(&self.root, name)?,
            None => self
                .out
                .join("publication_cycle/outputs")
                .join(format!("{op}-{id}")),
        };
        let mut artifacts = Vec::new();
        let mut output = None;
        let mut bundle = Vec::new();
        match op {
            "assemble" => {
                let m = self.manuscript(t);
                ensure!(
                    m["confirmed_current"] == true,
                    "Web confirmation of the current manuscript required"
                );
                bundle = self.bundle(
                    &bases["plan"],
                    &inputs["plan"],
                    &inputs["profile"],
                    &hashes["profile"],
                    &m,
                )?;
            }
            "rebuttal_check" | "rebuttal_render" => {
                let text = self.review_round(&bases["review_round"], &inputs["review_round"])?;
                if op == "rebuttal_render" {
                    output = Some(("response_to_reviewers.md", text));
                }
            }
            "transfer_plan" => {
                let req = &inputs["transfer_request"];
                top(&bases["transfer_request"], req, &self.root)?;
                ensure!(
                    req["selected_target_confirmed"] == true
                        && req["origin_target"] == inputs["origin_profile"]["target"]["name"]
                        && req["selected_target"]
                            == inputs["destination_profile"]["target"]["name"],
                    "transfer destination mismatch"
                );
                let candidates = rows(req, "candidate_comparison");
                ensure!(
                    (candidates.len() >= 2 || req["user_named_destination"] == true)
                        && candidates
                            .iter()
                            .any(|v| v["target"] == req["selected_target"]),
                    "candidate comparison incomplete"
                );
                let plan = json!({"origin":req["origin_target"],"destination":req["selected_target"],"fit":req["fit_assessment"],
                    "requirements":inputs["destination_profile"]["package_requirements"],"reuse":"revalidate","external_action_authorized":false});
                output = Some(("transfer_plan.json", serde_json::to_string_pretty(&plan)?));
            }
            _ => (),
        }
        if output.is_some() || !bundle.is_empty() {
            ensure!(
                !dir.try_exists()? || dir.read_dir()?.next().is_none(),
                "expected empty output directory"
            );
            if let Some(prompt) =
                self.approval(s, t, op, p, &json!({"input_hashes":hashes,"files":bundle}))?
            {
                return Ok(Some(prompt));
            }
            self.directory(&dir)?;
            for item in &bundle {
                let src = Path::new(field(item, "source")?);
                let target = dir.join("upload").join(field(item, "output_name")?);
                let bytes = read(&self.root, src, 128 << 20)?;
                ensure!(
                    hash(&bytes) == item["sha256"],
                    "source changed during assembly"
                );
                self.write(&target, bytes)?;
                artifacts.push(target);
            }
            if let Some((name, text)) = output {
                self.write(&dir.join(name), text)?;
                artifacts.push(dir.join(name));
            } else {
                self.save(
                    &dir.join("bundle_manifest.json"),
                    &json!({"files":bundle,"external_action_authorized":false}),
                )?;
                artifacts.push(dir.join("bundle_manifest.json"));
            }
        }
        let result = json!({"contract":"paperspine.publication-cycle.result","interface_version":"1.0","operation":op,
            "ok":true,"outcome":outcome,"stage":stage,"artifacts":artifacts,"input_hashes":hashes,
            "signals":{"external_action_authorized":false,"submission_bundle_ready":op=="assemble","rebuttal_materials_ready":op=="rebuttal_render","destination_rebuild_ready":op=="transfer_plan"},
            "authority_boundary":{"external_action_authorized":false},"limitations":["Local subset checks only. Verify the actual target rules and manuscript independently."]});
        let request = invocation.join(format!("{id}-{op}.request.json"));
        let receipt = invocation.join(format!("{id}-{op}.result.json"));
        self.save(&request, p)?;
        self.save(&receipt, &result)?;
        let record = json!({"invocation_id":id,"operation":op,"request":request,"result_file":receipt,"result":result,"recorded_at":stamp()});
        let cycle = &mut t["context"]["publication_cycle"];
        if cycle["history"].is_null() {
            cycle["history"] = json!([]);
        }
        records(cycle, "history")?.push(record.clone());
        cycle["latest"] = record;
        t["stage"] = json!(if op == "assemble" {
            "awaiting_external_authorization"
        } else {
            stage
        });
        t["next_action"] = json!("Inspect local results. No external action authorized.");
        event(t, "publication_cycle.completed", json!({"operation":op}))?;
        Ok(None)
    }
}
