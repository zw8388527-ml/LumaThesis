//! Local contract checks only. Never run job-specified scripts or submit externally.
use super::*;
use std::collections::BTreeMap;

use crate::journal::OPS;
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

        for key in required.split_whitespace() {
            let path = scoped(&self.root, field(&p["inputs"], key)?)?;
            let bytes = read(&self.root, &path, 8 << 20)?;
            let v: Value = serde_json::from_slice(&bytes)?;
            ensure!(
                v["schema_version"] == "1.0",
                "expected {key} schema_version 1.0"
            );
            if key.ends_with("profile") {
                let report = crate::journal::validate_profile(&path, &v, &hash(&bytes));
                ensure!(report.ok(), "{}", report.findings.join("\n"));
            }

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
        let input = |key: &str| -> Result<crate::journal::Input> {
            Ok(crate::journal::Input {
                path: scoped(&self.root, field(&p["inputs"], key)?)?,
                value: inputs[key].clone(),
                sha: field(&hashes, key)?.to_owned(),
            })
        };

        let mut bundle = BTreeMap::new();
        let mut checks = Value::Null;
        match op {
            "assemble" => {
                let m = self.manuscript(t);
                ensure!(
                    m["confirmed_current"] == true,
                    "Web confirmation of the current manuscript required"
                );
                let prepared = crate::journal::prepare(
                    &input("profile")?,
                    &input("plan")?,
                    &dir,
                    Some(&self.root),
                )?;
                ensure!(
                    prepared.report.ok(),
                    "{}",
                    prepared.report.findings.join("\n")
                );
                checks = prepared.report.details["journal_rules"].clone();
                ensure!(
                    m["hashes"]["source_sha256"].is_string()
                        && m["hashes"]["source_sha256"] == checks["manuscript_sha256"],
                    "rule checks must use the confirmed manuscript source"
                );
                ensure!(
                    rows(&prepared.report.details, "items").iter().any(|v| [
                        "source_sha256",
                        "pdf_sha256",
                        "word_sha256"
                    ]
                    .iter()
                    .any(|k| m["hashes"][*k] == v["source_sha256"])),
                    "missing confirmed manuscript in bundle"
                );
                bundle = prepared.files;
            }
            "rebuttal_check" | "rebuttal_render" => {
                let prepared = crate::journal::review(
                    &input("review_round")?,
                    Some(&self.root),
                    (op == "rebuttal_render").then_some(dir.as_path()),
                )?;
                ensure!(
                    prepared.report.ok(),
                    "{}",
                    prepared.report.findings.join("\n")
                );
                bundle = prepared.files;
                if let Some(letter) = bundle.get("response_letter.md").cloned() {
                    bundle.insert("response_to_reviewers.md".into(), letter);
                }
            }
            "transfer_plan" => {
                let prepared = crate::journal::transfer(
                    &input("origin_profile")?,
                    &input("destination_profile")?,
                    &input("transfer_request")?,
                    &dir,
                    Some(&self.root),
                )?;
                ensure!(
                    prepared.report.ok(),
                    "{}",
                    prepared.report.findings.join("\n")
                );
                bundle = prepared.files;
                if let Some(delta) = bundle.get("transfer_delta.json").cloned() {
                    bundle.insert("transfer_plan.json".into(), delta);
                }
            }
            _ => (),
        }
        if !bundle.is_empty() {
            ensure!(
                !dir.try_exists()? || dir.read_dir()?.next().is_none(),
                "expected empty output directory"
            );
            let file_hashes = bundle
                .iter()
                .map(|(name, bytes)| (name, hash(bytes)))
                .collect::<BTreeMap<_, _>>();
            if let Some(prompt) = self.approval(
                s,
                t,
                op,
                p,
                &json!({"input_hashes":hashes,"files":file_hashes}),
            )? {
                return Ok(Some(prompt));
            }
            self.directory(&dir)?;
            for (name, bytes) in bundle {
                let target = dir.join(name);
                self.write(&target, bytes)?;
                artifacts.push(target);
            }
        }
        let result = json!({"contract":"paperspine.publication-cycle.result","interface_version":"1.0","operation":op,
            "ok":true,"outcome":outcome,"stage":stage,"artifacts":artifacts,"input_hashes":hashes,
            "signals":{"external_action_authorized":false,"submission_bundle_ready":op=="assemble","rebuttal_materials_ready":op=="rebuttal_render","destination_rebuild_ready":op=="transfer_plan"},
            "authority_boundary":{"external_action_authorized":false},"journal_rules":checks,"limitations":["Local evidence only. The declared official sources have not been checked online."]});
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
