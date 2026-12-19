//! JSON envelope for scripts that already issue publication-cycle requests.
use super::*;
const REQUEST: &str = "quilltrace.publication-cycle.invoke-request";
const RESULT: &str = "quilltrace.publication-cycle.result";

fn mode(op: &str) -> &'static str {
    match op {
        "profile_check" | "assemble" => "submission",
        "rebuttal_check" | "rebuttal_render" => "revision",
        "transfer_plan" => "transfer",
        _ => "unknown",
    }
}
fn directory(op: &str) -> bool {
    matches!(op, "assemble" | "rebuttal_render" | "transfer_plan")
}

pub(super) fn describe() -> Value {
    let operations = OPS.map(|(id, keys, outcome, stage)| {
        json!({
        "id":id,"mode":mode(id),"required_inputs":keys.split_whitespace().collect::<Vec<_>>(),
        "required_outputs":if directory(id){vec!["directory"]}else{vec![]},
        "success_outcome":outcome,"success_stage":stage})
    });
    json!({"contract":"quilltrace.publication-cycle.interface","interface_version":"1.0",
        "request_contract":REQUEST,"result_contract":RESULT,"operations":operations,
        "transport":{"cli":"quilltrace publication-cycle invoke <request.json>","describe_cli":"quilltrace publication-cycle describe"},
        "completion_rules":{"canonical_paper_complete_is_not_bundle_ready":true,"target_profile_requires_complete_official_rule_coverage":true,
            "writing_precheck_does_not_replace_final_bundle_revalidation":true,"transfer_delta_ready_requires_destination_rebuild":true,
            "rebuttal_ready_does_not_authorize_resubmission":true,"external_action_requires_separate_user_authorization":true}})
}
fn record(root: &Path, path: &Path, key: &str) -> Result<Value> {
    let resolved = allowed(Some(root), path)?;
    let relative = resolved
        .strip_prefix(root)?
        .to_str()
        .context("invalid path")?
        .replace('\\', "/");
    Ok(
        json!({"role":key,"path":relative,"size_bytes":resolved.metadata()?.len(),"sha256":crate::sha(&resolved)?}),
    )
}
fn execute(
    req: &Input,
    op: &str,
    keys: &str,
    receipts: &mut Vec<Value>,
    artifacts: &mut Vec<Value>,
) -> Result<Audit> {
    let r = &req.value;
    ensure!(
        crate::compat::marker(&r["contract"], REQUEST) && r["interface_version"] == "1.0",
        "expected {REQUEST} version 1.0"
    );
    ensure!(!keys.is_empty(), "unknown operation");
    let root = req.project(None)?;
    ensure!(req.path.starts_with(&root), "request outside project_root");
    ensure!(r["inputs"].is_object(), "inputs must be an object");
    for item in ["outputs", "options"] {
        ensure!(
            r[item].is_null() || r[item].is_object(),
            "{item} must be an object"
        );
    }
    let write = r["options"].get("write_report").map_or(Ok(false), |v| {
        v.as_bool().context("write_report must be boolean")
    })?;
    let mut inputs = BTreeMap::new();
    for key in keys.split_whitespace() {
        let source = req.resolve(text(&r["inputs"], key));
        let input = Input::read(Some(&root), &source)?;
        receipts.push(record(&root, &input.path, key)?);
        inputs.insert(key, input);
    }
    if directory(op) {
        ensure!(
            !text(&r["outputs"], "directory").is_empty(),
            "outputs.directory is required"
        );
    }
    let dir = req.resolve(text(&r["outputs"], "directory"));
    let mut target = root.clone();
    for key in ["plan", "review_round", "transfer_request"] {
        if let Some(v) = inputs.get(key) {
            target = v.project(Some(&root))?;
        }
    }
    let prepared = match op {
        "profile_check" => {
            let p = &inputs["profile"];
            bundle::Prepared {
                report: validate_profile(&p.path, &p.value, &p.sha),
                files: BTreeMap::new(),
            }
        }
        "assemble" => prepare(&inputs["profile"], &inputs["plan"], &dir, Some(&root))?,
        "rebuttal_check" | "rebuttal_render" => review(
            &inputs["review_round"],
            Some(&root),
            directory(op).then_some(dir.as_path()),
        )?,
        "transfer_plan" => transfer(
            &inputs["origin_profile"],
            &inputs["destination_profile"],
            &inputs["transfer_request"],
            &dir,
            Some(&root),
        )?,
        _ => anyhow::bail!("unknown operation"),
    };
    if directory(op) && !prepared.files.is_empty() {
        bundle::write(&target, &dir, &prepared)?;
        for file in prepared.files.keys() {
            artifacts.push(record(&root, &dir.join(file), "generated_artifact")?);
        }
    } else if write && !directory(op) {
        let label = if op == "profile_check" {
            "target_profile_check"
        } else {
            "rebuttal_check"
        };
        let path = prepared
            .report
            .subject
            .with_file_name(format!("{label}.md"));
        ensure!(
            path != req.path && path != prepared.report.subject,
            "report would replace an input"
        );
        crate::save(&path, prepared.report.markdown())?;
        artifacts.push(record(&root, &path, label)?);
    }
    Ok(prepared.report)
}
pub(super) fn invoke(path: &Path) -> Value {
    let req = Input::read(None, path);
    let spec = req
        .as_ref()
        .ok()
        .and_then(|v| OPS.iter().find(|(id, ..)| v.value["operation"] == *id))
        .copied()
        .unwrap_or(("unknown", "", "BLOCKED", "blocked"));
    let (op, keys, outcome, stage) = spec;
    let (mut receipts, mut artifacts) = (vec![], vec![]);
    let sha = req.as_ref().ok().map(|v| v.sha.clone());
    let report = completed(
        "publication_cycle_interface",
        path,
        req.and_then(|v| execute(&v, op, keys, &mut receipts, &mut artifacts)),
    );
    let ok = report.ok();
    let (owner, action) = match op {
        _ if !ok => (
            "author_or_publication_cycle",
            "resolve_blocking_findings_and_reinvoke",
        ),
        "profile_check" => (
            "quilltrace_main_flow",
            "apply_target_format_and_five_part_preferences_then_prepare_package_plan",
        ),
        "assemble" => (
            "user",
            "review_bundle_and_separately_authorize_external_submission",
        ),
        "rebuttal_check" => ("publication_cycle", "render_rebuttal_materials"),
        "rebuttal_render" => (
            "quilltrace_main_flow",
            "assemble_revision_delivery_bundle_then_request_external_resubmission_authorization",
        ),
        _ => (
            "quilltrace_main_flow",
            "rebuild_destination_format_five_part_narrative_and_full_delivery_package",
        ),
    };
    json!({"contract":RESULT,"interface_version":"1.0","request_sha256":sha,"operation":op,"mode":mode(op),
        "ok":ok,"outcome":if ok{outcome}else{"BLOCKED"},"stage":if ok{stage}else{"blocked"},
        "blocking_findings":report.findings,"warnings":report.warnings,"input_receipts":receipts,"artifacts":artifacts,
        "signals":{"operation_complete":ok,"submission_bundle_ready":ok&&op=="assemble","rebuttal_materials_ready":ok&&op=="rebuttal_render",
            "destination_rebuild_ready":ok&&op=="transfer_plan","external_action_authorized":false},
        "next_action":{"owner":owner,"action":action},
        "authority_boundary":{"external_action_authorized":false,"may_infer_author_only_facts":false,
            "may_change_confirmed_scientific_identity":false,"may_accept_fees_or_licenses":false},
        "audit":report.payload()})
}
