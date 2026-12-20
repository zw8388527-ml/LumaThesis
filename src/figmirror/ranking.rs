//! FigMirror's eight weights, hard gates and conservative all-figure policy.
use super::*;

const WEIGHTS: [(&str, f64); 8] = [
    ("scientific_integrity", 0.22),
    ("legibility", 0.13),
    ("editability", 0.12),
    ("composition", 0.13),
    ("aesthetics", 0.10),
    ("reference_learning", 0.10),
    ("reference_complexity", 0.12),
    ("consistency", 0.08),
];

fn pass(v: &V) -> bool {
    v == true
        || v.as_str().is_some_and(|s| {
            matches!(
                s.trim().to_ascii_lowercase().as_str(),
                "pass" | "passed" | "verified" | "true" | "yes"
            )
        })
}

fn publication(base: &Path, figure: &V, fail: &mut Vec<String>) -> Result<()> {
    let mut check = |name: &str| -> V {
        match read_json(base, name) {
            Ok(v) if v.is_object() => v,
            _ => {
                fail.push(format!("missing or invalid publication evidence: {name}"));
                V::Null
            }
        }
    };
    check("reference_deconstruction.json");
    let complexity = check("complexity_audit.json");
    let mut errors = Vec::new();
    let minimum = fraction(&figure["complexity_gate"], "minimum_ratio", 0.8, 1.)?;
    if !complexity["overall_ratio"]
        .as_f64()
        .is_some_and(|n| n >= minimum)
    {
        errors.push("insufficient reference complexity");
    }
    if figure["complexity_gate"]["require_visual_comparison"] != false
        && !pass(&complexity["visual_comparison_status"])
    {
        errors.push("reference comparison did not pass");
    }
    if figure["figure_kind"] == "schematic" {
        if check("architecture_manifest.json")["verified_against_source"] != true {
            errors.push("architecture was not verified against source");
        }
        check("architecture_guide.json");
        let blue = check("vector_blueprint_manifest.json");
        if !pass(&blue["status"])
            || blue["ai_raster_blueprint_used"] != false
            || !blue["hard_gates"]
                .as_object()
                .is_some_and(|g| !g.is_empty() && g.values().all(|v| v == true))
        {
            errors.push("direct-vector blueprint gates did not pass");
        }
        let review = check("visual_feedback_review.json");
        if !pass(&review["status"]) || review["semantic_fields_locked"] != true {
            errors.push("missing rendered feedback or semantic lock");
        }
    }
    fail.extend(errors.into_iter().map(String::from));
    Ok(())
}

fn candidate(base: &Path, id: &str, figure: &V, hashes: &V, auto: bool) -> Result<V> {
    let manifest = read_json(base, "candidate.json")?;
    let native = crate::compat::marker(&manifest["engine"], ENGINE);
    let mut failures = Vec::<String>::new();
    let mut warnings = Vec::<String>::new();
    ensure!(
        manifest.get("candidate_id").is_none_or(|v| v == id),
        "candidate_id mismatch"
    );
    ensure!(
        manifest
            .get("figure_id")
            .is_none_or(|v| v == &figure["figure_id"]),
        "figure_id mismatch"
    );
    let svg_name = manifest["svg"].as_str().unwrap_or("figure.svg");
    let svg = read(base, svg_name, 2 << 20)?;
    let summary = audit::svg(std::str::from_utf8(&svg)?, figure["editable_text"] != false)?;
    if native {
        ensure!(
            svg_name == "figure.svg" && manifest["source_sha256"] == *hashes,
            "source file changed"
        );
        ensure!(
            manifest["request_sha256"] == draw::request_digest(figure),
            "figure request changed"
        );
        for name in [
            "figure.svg",
            "figure.png",
            "figure.pdf",
            "figure_spec.json",
            "layout_report.json",
            "panel_manifest.json",
            "authoring_report.json",
        ] {
            ensure!(
                manifest["exports_sha256"][name] == digest(read(base, name, 64 << 20)?),
                "{name} hash mismatch"
            );
        }
        let panels = read_json(base, "panel_manifest.json")?;
        if panels.get("viewBox").is_some() {
            let entries = panels["panels"].as_array().context("panel exports")?;
            ensure!(
                entries.len() == figure["panels"].as_array().context("missing panels")?.len(),
                "panel count mismatch"
            );
            for panel in entries {
                let panel_id = string(panel, "panel_id")?;
                for ext in ["svg", "pdf", "png"] {
                    let name = format!("{panel_id}.{ext}");
                    let path = format!("panels/{name}");
                    ensure!(
                        panel["exports"][ext] == path
                            && panel["sha256"][&name] == digest(read(base, &path, 64 << 20)?),
                        "{path} hash mismatch"
                    );
                }
            }
        }
    } else {
        warnings.push("externally authored scores and source verification".into());
    }
    for key in ["scientific_status", "programmatic_status"] {
        if !pass(&manifest["verification"][key]) {
            failures.push(format!("{key} did not pass"));
        }
    }
    if figure["figure_kind"] == "data"
        && !match &manifest["data_binding"] {
            V::Object(o) => !o.is_empty(),
            V::Array(a) => !a.is_empty(),
            V::String(s) => !s.trim().is_empty(),
            _ => false,
        }
    {
        failures.push("missing data binding".into());
    }
    let spec = ["figure_spec", "blueprint_ir"]
        .iter()
        .any(|key| !manifest[key].is_null())
        || [
            "figure_spec.json",
            "blueprint_ir.refined.json",
            "blueprint_ir.json",
        ]
        .iter()
        .any(|name| base.join(name).is_file());
    if figure["figure_kind"] == "schematic" {
        if !spec && manifest["source"].is_null() && manifest["scene_source"].is_null() {
            failures.push("missing editable schematic source".into());
        }
        if figure
            .get("schematic_pipeline")
            .is_some_and(|v| v != "direct_vector")
        {
            failures.push("unsupported schematic pipeline for vector review".into());
        }
    }
    if figure["quality_profile"] == "publication" {
        publication(base, figure, &mut failures)?;
    }
    let similarity = fraction(&manifest, "reference_similarity", -1., 100.)?;
    if similarity > fraction(&figure["reference_guard"], "maximum_similarity", 88., 100.)? {
        failures.push("reference similarity exceeds maximum".into());
    }
    let mut scores = manifest["scores"].clone();
    let mut layout = V::Null;
    if spec {
        layout = read_json(base, "layout_report.json")?;
        if !pass(&layout["status"]) {
            failures.push("layout audit did not pass".into());
            failures.extend(strings(&layout, "failures")?.into_iter().map(String::from));
        }
        warnings.extend(strings(&layout, "warnings")?.into_iter().map(String::from));
        if native {
            ensure!(
                scores == layout["scores"]
                    && manifest["reference_similarity"]
                        == layout["metrics"]["reference_similarity"],
                "scores differ from measured layout"
            );
        }
    }
    let independent;
    let judge = if native && base.join("visual_judge.json").try_exists()? {
        independent = read_json(base, "visual_judge.json")?;
        ensure!(
            independent["png_sha256"] == manifest["exports_sha256"]["figure.png"]
                && string(&independent, "reviewer").is_ok(),
            "visual_judge.json must identify the reviewer and current PNG"
        );
        &independent
    } else {
        &manifest["visual_judge"]
    };
    let required = figure["auto_accept"]
        .get("require_visual_judge")
        .and_then(V::as_bool)
        .unwrap_or(auto || !native || figure["quality_profile"] == "publication");
    if (required || !judge.is_null()) && !pass(&judge["status"]) {
        failures.push("visual_judge did not pass or is missing".into());
    }
    let mut total = 0.;
    let mut weighted = json!({});
    for (key, weight) in WEIGHTS {
        let mut score = fraction(&scores, key, -1., 100.)?;
        if matches!(key, "legibility" | "composition") {
            score = score.min(fraction(
                &layout["metrics"],
                "computed_layout_score",
                100.,
                100.,
            )?);
            scores[key] = json!(score);
        }
        total += score * weight;
        weighted[key] = json!(audit::round(score * weight));
    }
    Ok(
        json!({"candidate_id":id,"status":if failures.is_empty(){"PASS"}else{"FAIL"},"strategy":manifest["strategy"],"panel_count":manifest["panel_count"],"score":audit::round(total),"scores":scores,"weighted_scores":weighted,"failures":failures,"warnings":warnings,"svg_audit":summary,"layout_audit":layout,
        "svg_sha256":digest(&svg),"exports_sha256":manifest["exports_sha256"],"visual_judge_required":required,"visual_judge_passed":pass(&judge["status"])}),
    )
}

fn figure_result(root: &Path, job: &Path, config: &Config, figure: &V) -> Result<V> {
    let fid = string(figure, "figure_id")?;
    let hashes = draw::inputs(root, figure)?;
    let mut dir = job.join("candidates").join(fid);
    if !dir.try_exists()? && config.figures.len() == 1 {
        dir.pop();
    }
    let mut evaluated = Vec::new();
    for id in &IDS[..config.count] {
        let base = dir.join(id);
        let result = directory(job, &base, false)
            .and_then(|_| candidate(&base, id, figure, &hashes, config.auto));
        let mut value=result.unwrap_or_else(|e|json!({"candidate_id":id,"status":"FAIL","score":0,"failures":[format!("{e:#}")],"warnings":[]}));
        value["directory"] = json!(base.strip_prefix(job)?.to_string_lossy().replace('\\', "/"));
        evaluated.push(value);
    }
    let mut passing = evaluated
        .iter()
        .filter(|c| c["status"] == "PASS")
        .collect::<Vec<_>>();
    let score = |c: &V| c["score"].as_f64().unwrap_or(0.);
    passing.sort_by(|a, b| score(b).total_cmp(&score(a)));
    let order = passing
        .iter()
        .map(|v| &v["candidate_id"])
        .collect::<Vec<_>>();
    let mut recommended = order.first().copied().cloned().unwrap_or(V::Null);
    let margin = passing
        .first()
        .map(|best| audit::round(score(best) - passing.get(1).map_or(0., |v| score(v))));
    let mut selected = V::Null;
    let mut comparison = V::Null;
    let rules = &figure["auto_accept"];
    let reason = if matches!(figure["decision"].as_str(), Some("redesign" | "improve")) {
        recommended = json!("existing");
        comparison = json!({"selection":"existing","current_sha256":hashes[string(figure,"current_figure")?],"fallback_reason":"independent superiority review required"});
        if config.auto {
            selected = recommended.clone();
        }
        "keep original pending independent superiority review"
    } else if passing.is_empty() {
        "no candidate passed all hard gates"
    } else if !config.auto {
        "manual review requested"
    } else if config.raw["review_points"] == "blueprint_and_final" {
        "blueprint and final review required"
    } else if score(passing[0]) < fraction(rules, "minimum_score", 82., 100.)? {
        "top score below automatic threshold"
    } else if margin.unwrap_or(0.) < fraction(rules, "minimum_margin", 4., 100.)? {
        "top candidates too close for automatic choice"
    } else {
        selected = recommended.clone();
        "all gates, score and margin passed"
    };
    Ok(
        json!({"figure_id":fid,"decision":if selected.is_null(){"manual_review_required"}else{"selected"},
        "selected_candidate":selected,"recommended_candidate":recommended,"ranking":order,"margin":margin,"reason":reason,
        "redesign_comparison":comparison,"candidates":evaluated}),
    )
}

pub(super) fn evaluate(root: &Path, job: &Path, config: &Config) -> Result<V> {
    let mut figures = Vec::new();
    let mut selected = json!({});
    let mut passed = true;
    for fig in &config.figures {
        let result = figure_result(root, job, config, fig)?;
        selected[string(fig, "figure_id")?] = result["selected_candidate"].clone();
        passed &= result["candidates"]
            .as_array()
            .is_some_and(|a| a.iter().all(|v| v["status"] == "PASS"));
        figures.push(result);
    }
    let all = figures.iter().all(|v| v["decision"] == "selected");
    let mut report = json!({"schema_version":"0.2","engine":ENGINE,"project_id":config.raw.get("project_id").unwrap_or(&config.figures[0]["figure_id"]),
        "review_mode":if config.auto{"auto"}else{"manual"},"candidate_count":config.count,
        "review_points":config.raw["review_points"].as_str().unwrap_or("final_only"),"review_scope":"all_figures",
        "figure_count":figures.len(),"all_candidates_passed":passed,"decision":if all{"selected"}else{"manual_review_required"},
        "selected_candidates":selected,"figures":figures,"quality_approval":false,"external_action_authorized":false});
    if figures.len() == 1 {
        for (k, v) in figures[0].as_object().context("figure result")? {
            report[k] = v.clone();
        }
    }
    Ok(report)
}
