use super::*;
use regex::Regex;
use std::fmt::Write as _;

// AGU uses portal counts. TeX source alone cannot reliably distinguish the
// included captions, appendices and citations from excluded material.
fn publication_units(counts: &Value) -> Option<f64> {
    let n = |key: &str| u32::try_from(counts[key].as_u64()?).ok().map(f64::from);
    let words = n("words")?;
    if words == 0.0 {
        return None;
    }
    Some((words + (n("figures")? + n("tables")?) * 500.) / 500.)
}

// APS Letter length depends on the rendered column widths. Require
// explicit reviewed counts, including empty arrays for absent material.
// A missing input is not evidence of a zero contribution.
fn aps_equivalents(counts: &Value) -> Option<f64> {
    let integer = |v: &Value| u32::try_from(v.as_u64()?).ok().map(f64::from);
    let positive = |v: &Value| integer(v).filter(|n| *n > 0.);
    let columns = |v: &Value| integer(&v["columns"]).filter(|n| *n == 1. || *n == 2.);
    let mut words = positive(&counts["text_words"])?
        + 16. * integer(&counts["single_equation_rows"])?
        + 32. * integer(&counts["double_equation_rows"])?;
    for table in counts["tables"].as_array()? {
        words += columns(table)? * (13. + 6.5 * positive(&table["lines"])?);
    }
    for fig in counts["figures"].as_array()? {
        let dim = |v: &Value| v.as_f64().filter(|n| n.is_finite() && *n > 0.);
        let aspect = dim(&fig["width"])? / dim(&fig["height"])?;
        if !aspect.is_finite() || aspect <= 0. {
            return None;
        }
        words += if columns(fig)? == 1. {
            150. / aspect + 20.
        } else {
            600. / aspect + 40.
        };
    }
    words.is_finite().then_some(words)
}

// A Note includes caption and reference words, which are absent from our
// ordinary body estimate. Require an explicit breakdown from the final draft.
fn rnaas_words(counts: &Value) -> Option<u32> {
    let fields = [
        "title",
        "abstract",
        "text",
        "headings",
        "captions",
        "acknowledgements",
        "references",
    ];
    if counts.as_object()?.len() != fields.len() {
        return None;
    }
    let mut total = 0u32;
    for key in fields {
        let n = u32::try_from(counts[key].as_u64()?).ok()?;
        if n == 0 && matches!(key, "title" | "abstract" | "text") {
            return None;
        }
        total = total.checked_add(n)?;
    }
    Some(total)
}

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
    let initial = profile.value["target"].get("submission_stage").is_some();
    let mut confirmations = BTreeMap::new();
    let mut package = BTreeMap::new();
    let mut package_stems = BTreeMap::new();
    let mut item_hashes = BTreeMap::new();
    let mut ready = BTreeSet::new();
    let mut bibliography = vec![];
    let mut references = 0;
    if let Some(pkg) = plan {
        let p = &pkg.value;
        if final_phase && initial {
            a.require(
                p["target_name"] == profile.value["target"]["name"],
                "Wrong package target.",
            );
            for req in list(&profile.value["package_requirements"]) {
                a.require(
                    req["condition_status"] != "unresolved",
                    format!(
                        "Resolve conditional item {} for this submission.",
                        text(req, "id")
                    ),
                );
            }
        }
        if final_phase && (initial || !p["target_profile_sha256"].is_null()) {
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
        let mut total_bytes = 0usize;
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
                    if final_phase && initial {
                        let req = list(&profile.value["package_requirements"])
                            .iter()
                            .find(|r| r["id"] == key);
                        let ext = extension(&file);
                        a.require(
                            req.is_some_and(|r| {
                                r["condition_status"] == "applies"
                                    && strings(&r["accepted_extensions"])
                                        .iter()
                                        .any(|x| x.eq_ignore_ascii_case(&format!(".{ext}")))
                            }),
                            format!("Check file extension and applicability of {key}."),
                        );
                        let bytes = read(root, &file, 128 << 20)?;
                        total_bytes += bytes.len();
                        ensure!(
                            total_bytes <= 256 << 20,
                            "submission bundle exceeds 256 MiB"
                        );
                        a.require(
                            !bytes.is_empty() && (ext != "pdf" || bytes.starts_with(b"%PDF-")),
                            format!("Invalid or empty file for {key}."),
                        );
                        let hash = digest(&bytes);
                        a.require(
                            item["source_sha256"] == hash,
                            format!("Check source_sha256 for {key}."),
                        );
                        item_hashes.insert(key, hash);
                    }
                    let output_name = bundle::output_name(item, &file);
                    let name = Path::new(output_name);
                    if name.parent() == Some(Path::new(""))
                        && bundle::safe_name(output_name)
                        && extension(name) == extension(&file)
                        && let Some(stem) = name.file_stem().and_then(|v| v.to_str())
                    {
                        package_stems.insert(key, stem.to_owned());
                    }
                    package.insert(key, file);
                    ready.insert(key);
                }
                _ if final_phase => a.findings.push(format!(
                    "Package item {key} source is missing or outside project_root."
                )),
                _ => (),
            }
        }
        if final_phase && initial {
            for req in list(&profile.value["package_requirements"]) {
                if req["condition_status"] == "applies" && req["disposition"] != "optional" {
                    let key = text(req, "id");
                    a.require(
                        ready.contains(key),
                        format!("Missing applicable item {key}."),
                    );
                }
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
    if final_phase && initial {
        for requirement in list(&profile.value["package_requirements"]) {
            let id = text(requirement, "id");
            if matches!(
                text(requirement, "role"),
                "main_manuscript" | "blinded_manuscript"
            ) && package
                .get(id)
                .is_some_and(|p| matches!(extension(p).as_str(), "tex" | "md" | "txt"))
            {
                a.require(
                    item_hashes.get(id) == Some(&digest(&raw)),
                    format!("The source upload {id} differs from the manuscript being audited."),
                );
            }
        }
    }
    let target = &profile.value;
    let rules = list(&target["compliance"]["rules"]);
    let scopes: BTreeSet<_> = rules.iter().map(|r| text(r, "scope")).collect();
    let (expanded, tex_inputs) = inputs::expand_for_profile(manuscript, &raw, &scopes)?;
    let mut data = metrics::metrics(manuscript, &expanded, references, &scopes)?;
    if scopes.contains("joss_metadata") && extension(manuscript) == "md" {
        metrics::software_paper(std::str::from_utf8(&expanded)?, &mut data);
    }
    // Some portals ask for a selection separate from the keywords in the file.
    // Report only its size, without echoing the list into an audit report.
    data["submission_keywords"] = data["keywords"].clone();
    if let Some(plan) = plan {
        let meta = &plan.value["compliance_inputs"];
        if let Some(selection) = meta.get("submission_keywords")
            && scopes.contains("submission_keywords")
        {
            let mut terms = BTreeSet::new();
            ensure!(
                selection.is_array()
                    && list(selection).iter().all(|v| v
                        .as_str()
                        .is_some_and(
                            |t| !t.trim().is_empty() && terms.insert(t.trim().to_lowercase())
                        )),
                "submission_keywords must be an array of distinct nonempty strings"
            );
            data["submission_keywords"] = json!(terms.len());
        }
        if text(&data, "short_title").is_empty() {
            data["short_title"] = json!(text(meta, "short_title"));
        }
        if let Some(summary) = meta.get("short_summary")
            && scopes.iter().any(|name| name.starts_with("short_summary"))
        {
            metrics::short_summary(
                summary.as_str().context("short_summary must be a string")?,
                &mut data,
            );
        }
        if final_phase && initial {
            a.require(
                meta["expanded_sha256"] == digest(&expanded),
                "Checked manuscript has changed. Review it and update compliance_inputs.expanded_sha256.",
            );
        }
    }
    let mut pages = None;
    let mut pdf_hash = None;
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
    let mut page_counts = BTreeMap::new();
    let words = Regex::new(r"\b[\w'-]+\b")?;
    let attachments = count_attachments(target, &ready);
    let publication_counts =
        plan.and_then(|p| p.value["compliance_inputs"].get("publication_counts"));
    let aps_counts = plan.and_then(|p| p.value["compliance_inputs"].get("aps_counts"));
    let aps_words = aps_counts.and_then(aps_equivalents);
    let note = plan.and_then(|p| p.value["compliance_inputs"].get("rnaas_counts"));
    for r in rules {
        let id = text(r, "id");
        let verification = text(r, "verification");
        let scope = text(r, "scope");
        let metric = text(r, "metric");
        let advisory = verification == "advisory";
        let excluded = matches!(
            metric,
            "package_pages" | "package_bytes" | "page_justification" | "package_stem"
        ) && list(&target["package_requirements"])
            .iter()
            .any(|req| req["id"] == scope && req["condition_status"] == "not_applicable");
        let deferred = !final_phase
            && (verification == "needs_author_confirmation"
                || matches!(
                    metric,
                    "required_material" | "package_pages" | "package_bytes" | "package_stem"
                )
                || (metric == "aps_word_equivalents" && aps_counts.is_none())
                || (metric == "agu_publication_units" && publication_counts.is_none())
                || (metric == "rnaas_word_count" && note.is_none())
                || (scope.starts_with("short_summary") && data["short_summary"].is_null())
                || (scope == "short_title" && text(&data, "short_title").is_empty())
                || (scope == "submission_keywords" && data[scope] == 0 && plan.is_none())
                || scope == "attachments");
        let mut observed = Value::Null;
        let limit = &r["limit"];
        let status = if excluded {
            "not_applicable"
        } else if deferred {
            "deferred_to_final"
        } else if metric == "package_stem" {
            observed = json!(package_stems.get(scope));
            if observed.is_null() {
                "pending"
            } else if observed == *limit {
                "pass"
            } else {
                "fail"
            }
        } else if metric == "abstract_labels" {
            let summary = data["labelled_summary"]
                .as_str()
                .unwrap_or_else(|| text(&data, "abstract"))
                .to_lowercase();
            let mut remaining = summary.as_str();
            let mut missing = None;
            for label in strings(limit) {
                let needle = Regex::new(&format!(
                    r"(?:^|\W){}\s*:",
                    regex::escape(&label.trim_end_matches(':').to_lowercase())
                ))?;
                if let Some(matched) = needle.find(remaining) {
                    remaining = &remaining[matched.end()..];
                } else {
                    missing = Some(label);
                    break;
                }
            }
            observed = json!({"first_out_of_order_or_missing":missing});
            if missing.is_none() { "pass" } else { "fail" }
        } else if verification == "needs_author_confirmation" && metric != "page_justification" {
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
        } else if metric == "section_order" {
            let headings = strings(&data["ordered_sections"]);
            let mut remaining = headings.iter().map(|k| metrics::heading(k));
            let expected = strings(limit);
            let missing = expected.iter().find(|k| {
                let key = metrics::heading(k);
                !remaining.any(|h| h == key)
            });
            observed = json!({"present":headings,"first_out_of_order_or_missing":missing});
            if missing.is_none() { "pass" } else { "fail" }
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
                "aps_word_equivalents" => json!(aps_words),
                "agu_publication_units" => json!(publication_counts.and_then(publication_units)),
                "rnaas_word_count" => json!(note.and_then(rnaas_words)),
                "word_count" => json!(words.find_iter(text(&data, scope)).count()),
                "characters_with_spaces" => {
                    let t = text(&data, scope);
                    if t.is_empty() {
                        Value::Null
                    } else {
                        json!(t.chars().count())
                    }
                }
                "package_pages" | "package_bytes" | "page_justification" => {
                    let mut inspect = || -> Result<Value> {
                        let path = package.get(scope).context("package item not ready")?;
                        let bytes = read(root, path, 128 << 20)?;
                        let hash = digest(&bytes);
                        ensure!(
                            item_hashes.entry(scope).or_insert_with(|| hash.clone()) == &hash,
                            "package item changed during audit"
                        );
                        if metric == "package_bytes" {
                            return Ok(json!(bytes.len()));
                        }
                        if let Some(n) = page_counts.get(scope) {
                            return Ok(json!(n));
                        }
                        let n = metrics::pages(&bytes)?;
                        page_counts.insert(scope, n);
                        Ok(json!(n))
                    };
                    match inspect() {
                        Ok(n) => n,
                        Err(e) => {
                            a.warnings.push(format!("{scope} — {e:#}"));
                            Value::Null
                        }
                    }
                }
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
                Some((pages, threshold)) if metric == "page_justification" => {
                    if pages <= threshold {
                        "not_applicable"
                    } else if confirmations.get(text(r, "confirmation_id")) == Some(&"confirmed") {
                        "pass"
                    } else {
                        "needs_author_confirmation"
                    }
                }
                Some((n, target)) if r["operator"] == "exact" && n == target => "pass",
                Some((n, min)) if r["operator"] == "min" && n >= min => "pass",
                Some((n, max)) if r["operator"] == "max" && n <= max => "pass",
                _ => "fail",
            }
        };
        let blocking = !deferred && !advisory && !matches!(status, "pass" | "not_applicable");
        let status = if advisory && !excluded && !deferred {
            format!("advisory_{status}")
        } else {
            status.to_string()
        };
        let wanted = strings(&r["source_ids"]);
        let sources = list(&target["sources"])
            .iter()
            .filter(|s| wanted.contains(&text(s, "id")))
            .map(|s| json!({"id":s["id"],"url":s["url"],"checked_at":s["checked_at"]}))
            .collect::<Vec<_>>();
        let remediation = text(r, "remediation");
        let unit = text(r, "unit");
        results.push(json!({"id":id,"area":r["area"],"verification":verification,"observed":observed,
            "scope":scope,"metric":metric,"operator":r["operator"],"confirmation_id":r["confirmation_id"],
            "limit":limit,"unit":unit,"source":sources,"source_locator":r["source_locator"],"status":status,
            "blocking":blocking,"remediation":remediation}));
        if blocking {
            a.findings.push(format!("Journal rule {id} is {status}: observed={observed}, limit={limit} {unit}. Remediation: {remediation}"));
        } else if advisory && !excluded && !deferred && status != "advisory_pass" {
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
    a.details = json!({"profile_version":target["target"]["profile_version"],"submission_stage":target["target"]["submission_stage"],
        "checked_package_sha256":item_hashes,"layout":layout_details,"phase":phase,"target":target["target"]["name"],"profile_sha256":profile.sha,
        "tex_inputs":tex_inputs,"expanded_sha256":digest(&expanded),"manuscript_path":manuscript,"manuscript_sha256":digest(raw),"counting_method":data["counting_method"],
        "package_plan_sha256":plan.map(|p|&p.sha),"bibliography":bibliography,"rendered_pdf_path":rendered,
        "rendered_pdf_sha256":pdf_hash,"rules":results,"external_action_authorized":false});
    Ok(a)
}

pub(super) fn table(data: &Value) -> String {
    let mut out = format!(
        "\n- Phase — {}\n- Counting method — {}\n\n| Rule | Area | Verification | Observed | Operator | Limit | Unit | Source | Status | Remediation |\n|---|---|---|---|---|---|---|---|---|---|\n",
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
            "operator",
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
