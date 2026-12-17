use super::*;
use regex::Regex;
use std::fmt::Write as _;

fn count_attachments(profile: &Value, ready: &BTreeSet<&str>) -> usize {
    ready
        .iter()
        .filter(|id| {
            !list(&profile["package_requirements"]).iter().any(|r| {
                text(r, "id") == **id
                    && matches!(text(r, "role"), "main_manuscript" | "blinded_manuscript")
            })
        })
        .count()
}

pub(super) fn check(
    root: Option<&Path>,
    profile: &Input,
    manuscript: &Path,
    phase: &str,
    plan: Option<&Input>,
    rendered_pdf: Option<&Path>,
) -> Result<Audit> {
    let mut a = validate_profile(&profile.path, &profile.value, &profile.sha);
    a.kind = "journal_rules";
    a.subject = manuscript.into();
    let final_phase = phase == "final";
    a.require(
        !final_phase || plan.is_some(),
        "Final journal-rule validation requires submission_package_plan.json.",
    );
    let project = plan.map(|p| p.project(root)).transpose()?;
    let root = project.as_deref().or(root);
    let mut confirmations = BTreeMap::new();
    let mut ready = BTreeSet::new();
    let mut bibliography = vec![];
    let mut references = 0;
    if let Some(pkg) = plan {
        let p = &pkg.value;
        if final_phase && !p["target_profile_sha256"].is_null() {
            a.require(
                p["target_profile_sha256"] == profile.sha,
                "package plan target_profile_sha256 is stale.",
            );
        }
        for c in list(&p["author_confirmations"]) {
            let key = text(c, "id");
            a.require(
                !key.is_empty() && confirmations.insert(key, text(c, "status")).is_none(),
                format!("Duplicate or empty author confirmation: {key}"),
            );
        }
        let mut ids = BTreeSet::new();
        for item in list(&p["items"]) {
            let key = text(item, "requirement_id");
            a.require(
                !key.is_empty() && ids.insert(key),
                format!("Duplicate or empty package plan requirement_id: {key}"),
            );
            if item["status"] != "ready" {
                continue;
            }
            let path = pkg.resolve(text(item, "source_path"));
            match allowed(root, &path) {
                Ok(file) if file.is_file() => {
                    ready.insert(key);
                }
                _ if final_phase => a.findings.push(format!(
                    "Package item {key} source is missing or outside project_root."
                )),
                _ => (),
            }
        }
        let mut seen = BTreeSet::new();
        for name in strings(&p["compliance_inputs"]["bibliography_paths"]) {
            let path = pkg.resolve(name);
            let bytes = read(root, &path, 32 << 20)?;
            ensure!(
                seen.insert(path.canonicalize()?),
                "Duplicate bibliography path."
            );
            references += metrics::references(&bytes)?;
            bibliography.push(json!({"path":path,"sha256":digest(bytes)}));
        }
    }
    let rendered = rendered_pdf.map(Path::to_owned).or_else(|| {
        plan.and_then(|p| {
            let s = text(&p.value["compliance_inputs"], "rendered_pdf_path");
            (!s.is_empty()).then(|| p.resolve(s))
        })
    });
    let raw = read(root, manuscript, 32 << 20)?;
    let (expanded, tex_inputs) = inputs::expand(manuscript, &raw)?;
    let data = metrics::metrics(manuscript, &expanded, references)?;
    let mut pages = None;
    let mut pdf_hash = None;
    let target = &profile.value;
    let rules = list(&target["compliance"]["rules"]);
    if rules.iter().any(|r| r["metric"] == "page_count") {
        let count = || -> Result<(u32, String)> {
            let path = rendered
                .as_deref()
                .context("No rendered PDF was supplied for the formal page-count rule.")?;
            ensure!(
                extension(path) == "pdf",
                "Rendered manuscript is not a PDF."
            );
            let bytes = read(root, path, 128 << 20)?;
            Ok((metrics::pages(&bytes)?, digest(bytes)))
        };
        match count() {
            Ok((n, h)) => {
                pages = Some(n);
                pdf_hash = Some(h);
            }
            Err(e) => a.warnings.push(format!("{e:#}")),
        }
    }
    let mut results = vec![];
    let words = Regex::new(r"\b[\w'-]+\b")?;
    let attachments = count_attachments(target, &ready);
    for r in rules {
        let id = text(r, "id");
        let verification = text(r, "verification");
        let scope = text(r, "scope");
        let metric = text(r, "metric");
        let advisory = verification == "advisory";
        let deferred = !final_phase
            && (verification == "needs_author_confirmation"
                || metric == "required_material"
                || scope == "attachments");
        let mut observed = Value::Null;
        let limit = &r["limit"];
        let status = if deferred {
            "deferred_to_final"
        } else if verification == "needs_author_confirmation" {
            let confirmation = confirmations
                .get(text(r, "confirmation_id"))
                .copied()
                .unwrap_or("missing");
            observed = json!(confirmation);
            if confirmation == "confirmed" {
                "pass"
            } else {
                "needs_author_confirmation"
            }
        } else if matches!(metric, "required_sections" | "required_material") {
            let mut missing = vec![];
            let values = strings(limit);
            if metric == "required_sections" {
                let present = strings(&data["sections"])
                    .into_iter()
                    .map(metrics::heading)
                    .collect::<BTreeSet<_>>();
                missing.extend(
                    values
                        .into_iter()
                        .filter(|key| !present.contains(&metrics::heading(key))),
                );
                observed = json!({"present":data["sections"],"missing":missing});
            } else {
                missing.extend(values.into_iter().filter(|key| !ready.contains(*key)));
                observed = json!({"ready":ready,"missing":missing});
            }
            if missing.is_empty() { "pass" } else { "fail" }
        } else {
            observed = match metric {
                "word_count" => json!(words.find_iter(text(&data, scope)).count()),
                "character_count" => json!(
                    text(&data, scope)
                        .chars()
                        .filter(|c| !c.is_whitespace())
                        .count()
                ),
                "page_count" => json!(pages),
                "count" if scope == "attachments" => json!(attachments),
                "count" => data[scope].clone(),
                _ => Value::Null,
            };
            match observed.as_f64().zip(limit.as_f64()) {
                None => "pending",
                Some((n, max)) if n <= max => "pass",
                _ => "fail",
            }
        };
        let blocking = !deferred && !advisory && status != "pass";
        let status = if advisory {
            format!("advisory_{status}")
        } else {
            status.to_string()
        };
        let wanted = strings(&r["source_ids"]);
        let sources = list(&target["sources"])
            .iter()
            .filter(|s| wanted.contains(&text(s, "id")))
            .map(|s| json!({"id":s["id"],"url":s["url"]}))
            .collect::<Vec<_>>();
        let remediation = text(r, "remediation");
        let unit = text(r, "unit");
        results.push(json!({"id":id,"area":r["area"],"verification":verification,"observed":observed,
            "limit":limit,"unit":unit,"source":sources,"source_locator":r["source_locator"],"status":status,
            "blocking":blocking,"remediation":remediation}));
        if blocking {
            a.findings.push(format!("Journal rule {id} is {status}: observed={observed}, limit={limit} {unit}. Remediation: {remediation}"));
        } else if advisory && status != "advisory_pass" {
            a.warnings.push(format!(
                "Advisory journal rule {id} is {status}: observed={observed}, limit={limit}."
            ));
        }
    }
    let mut layout_details = Value::Null;
    if target["format"].get("layout").is_some() {
        let report = completed(
            "journal_layout",
            manuscript,
            layout::audit_profile(profile, manuscript, &raw, final_phase),
        );
        a.findings.extend(report.findings);
        a.warnings.extend(report.warnings);
        layout_details = report.details;
    }
    a.details = json!({"layout":layout_details,"phase":phase,"target":target["target"]["name"],"profile_sha256":profile.sha,
        "tex_inputs":tex_inputs,"expanded_sha256":digest(&expanded),"manuscript_path":manuscript,"manuscript_sha256":digest(raw),"counting_method":data["counting_method"],
        "package_plan_sha256":plan.map(|p|&p.sha),"bibliography":bibliography,"rendered_pdf_path":rendered,
        "rendered_pdf_sha256":pdf_hash,"rules":results,"external_action_authorized":false});
    Ok(a)
}

pub(super) fn table(data: &Value) -> String {
    let mut out = format!(
        "\n- Phase — {}\n- Counting method — {}\n\n| Rule | Area | Verification | Observed | Limit | Unit | Source | Status | Remediation |\n|---|---|---|---|---|---|---|---|---|\n",
        text(data, "phase"),
        text(data, "counting_method")
    );
    for r in list(&data["rules"]) {
        let refs = list(&r["source"])
            .iter()
            .map(|s| format!("{} ({})", text(s, "id"), text(s, "url")))
            .collect::<Vec<_>>()
            .join(", ");
        let cells = [
            "id",
            "area",
            "verification",
            "observed",
            "limit",
            "unit",
            "source",
            "status",
            "remediation",
        ]
        .map(|k| {
            let v = if k == "source" {
                format!("{refs} {}", text(r, "source_locator"))
            } else if let Some(s) = r[k].as_str() {
                s.into()
            } else {
                r[k].to_string()
            };
            v.replace('|', "/").replace(['\r', '\n'], " ")
        });
        let _ = writeln!(out, "| {} |", cells.join(" | "));
    }
    out
}
