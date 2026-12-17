//! Review rounds and transfer deltas. Nothing here changes the canonical paper.
use super::{
    bundle::{Prepared, encoded, verify},
    *,
};
use std::fmt::Write as _;

fn snapshot(root: Option<&Path>, input: &Input) -> Result<Vec<u8>> {
    let bytes = read(root, &input.path, 8 << 20)?;
    ensure!(
        digest(&bytes) == input.sha,
        "input changed while preparing revision"
    );
    Ok(bytes)
}
fn row(cells: &[&str]) -> String {
    format!(
        "| {} |\n",
        cells
            .iter()
            .map(|v| v.replace('|', "\\|").replace(['\r', '\n'], " "))
            .collect::<Vec<_>>()
            .join(" | ")
    )
}

pub(crate) fn review(
    input: &Input,
    expected: Option<&Path>,
    output: Option<&Path>,
) -> Result<Prepared> {
    let root = input.project(expected)?;
    let r = &input.value;
    let mut a = Audit::new("review_round", &input.path);
    a.require(r["schema_version"] == "1.0", "schema_version must be 1.0.");
    let decision = text(r, "decision_type");
    a.require(
        matches!(
            decision,
            "minor_revision" | "major_revision" | "reject_and_resubmit"
        ),
        "Invalid decision_type.",
    );
    let number = r["round_number"].as_u64().unwrap_or(0);
    a.require(number > 0, "round_number must be a positive integer.");
    a.required(r, "review_round", &["round_id", "cover_note"]);
    let receipt = |a: &mut Audit, v: &Value, key: &str| {
        if let Err(e) = verify(&root, input, v) {
            a.findings.push(format!("{key}: {e:#}"));
        }
    };
    let sources = list(&r["source_decision_files"]);
    a.require(!sources.is_empty(), "Missing source_decision_files.");
    for src in sources {
        receipt(&mut a, src, "source_decision_files");
    }
    if number > 1 {
        receipt(&mut a, &r["previous_round"], "previous_round");
    }
    let comments = list(&r["comments"]);
    a.require(!comments.is_empty(), "Missing atomic reviewer comments.");
    let mut ids = BTreeSet::new();
    let pattern = regex::Regex::new(r"^(E|R\d+)\.C\d+(\.\d+)?$")?;
    let placeholders = bundle::placeholders()?;
    let mut final_count = 0;
    let mut extracted = String::from("# Extracted Reviewer Comments\n\n");
    let mut matrix = String::from(
        "# Response Matrix\n\n| Comment ID | Reviewer | Original Comment | Issue Type | Required Action | Manuscript Change | Evidence | Response Draft | Status |\n|---|---|---|---|---|---|---|---|---|\n",
    );
    let mut letter = format!(
        "# Response to the Editor and Reviewers\n\n{}\n\n",
        text(r, "cover_note")
    );
    let mut log = String::from(
        "# Revision Change Log\n\n| Comment ID | Locator | Change | Evidence |\n|---|---|---|---|\n",
    );
    for c in comments {
        let id = text(c, "id");
        a.require(
            pattern.is_match(id) && ids.insert(id),
            format!("Invalid or duplicate comment id: {id}"),
        );
        a.required(c, id, &["quoted_comment", "atomic_issue"]);
        let quote = text(c, "quoted_comment");
        a.require(
            digest(quote).eq_ignore_ascii_case(text(c, "quoted_comment_sha256")),
            format!("{id}.quoted_comment_sha256 does not match the preserved quote."),
        );
        let issue = text(c, "issue_type");
        a.require(
            matches!(issue, "major" | "minor" | "clarification" | "format"),
            format!("{id}.issue_type is invalid."),
        );
        let strategy = text(c, "strategy");
        a.require(
            matches!(
                strategy,
                "accept" | "clarify" | "defend" | "experiment" | "partial" | "cannot_complete"
            ),
            format!("{id}.strategy is invalid."),
        );
        a.require(
            c["author_intent"]["status"] == "confirmed"
                && !text(&c["author_intent"], "position").is_empty(),
            format!("{id}.author_intent must be explicitly confirmed."),
        );
        let mut evidence = BTreeSet::new();
        a.require(
            c["evidence"].is_array(),
            format!("{id}.evidence must be a list."),
        );
        for e in list(&c["evidence"]) {
            let key = text(e, "id");
            a.require(
                !key.is_empty() && evidence.insert(key) && e["verification_status"] == "verified",
                format!("{id} has unverified or duplicate evidence: {key}"),
            );
            if e.get("path").is_some() {
                receipt(&mut a, e, key);
            }
        }
        if strategy == "experiment" {
            a.require(
                list(&c["evidence"])
                    .iter()
                    .any(|e| matches!(text(e, "type"), "new_result" | "new_analysis")),
                format!("{id} requires verified new_result or new_analysis evidence."),
            );
        }
        let changes = list(&c["manuscript_changes"]);
        a.require(
            c["manuscript_changes"].is_array(),
            format!("{id}.manuscript_changes must be a list."),
        );
        if matches!(strategy, "defend" | "cannot_complete") {
            a.required(c, id, &["constraint_or_evidence"]);
        } else {
            a.require(
                !changes.is_empty(),
                format!("{id} requires at least one locatable manuscript change."),
            );
        }
        let mut descriptions = vec![];
        for ch in changes {
            a.required(ch, id, &["locator", "summary"]);
            a.require(
                ch["status"] == "verified",
                format!("{id} change is not verified."),
            );
            let refs = strings(&ch["evidence_ids"]);
            for key in &refs {
                a.require(
                    evidence.contains(key),
                    format!("{id} references unknown evidence_ids: {key}"),
                );
            }
            let locator = text(ch, "locator");
            let summary = text(ch, "summary");
            descriptions.push(format!("{locator} — {summary}"));
            log.push_str(&row(&[id, locator, summary, &refs.join(", ")]));
        }
        let response = text(&c["response"], "final_text");
        if c["response"]["status"] == "final" && !response.is_empty() {
            final_count += 1;
        } else {
            a.findings.push(format!("{id} requires a final response."));
        }
        a.require(
            !placeholders.is_match(response),
            format!("{id} contains unresolved placeholders."),
        );
        let reviewer = c["reviewer"].as_str().unwrap_or("Reviewer");
        writeln!(extracted, "## {id} — {reviewer}\n\n{quote}\n")?;
        writeln!(
            letter,
            "## {id} — {reviewer}\n\n> {}\n\n**Response**\n\n{response}\n",
            quote.replace('\n', "\n> ")
        )?;
        matrix.push_str(&row(&[
            id,
            reviewer,
            quote,
            issue,
            strategy,
            &descriptions.join(", "),
            &evidence.into_iter().collect::<Vec<_>>().join(", "),
            response,
            "final",
        ]));
    }
    for dim in [
        "scientific_content",
        "visual",
        "citation",
        "metadata",
        "artifact",
    ] {
        let items = list(&r["revalidation"])
            .iter()
            .filter(|x| x["dimension"] == dim)
            .collect::<Vec<_>>();
        match items.as_slice() {
            [v] if v["status"] == "passed" => receipt(&mut a, v, dim),
            [v] if decision == "minor_revision" && v["status"] == "not_affected" => (),
            _ => a.findings.push(format!(
                "Missing, duplicate or unverified revalidation dimension: {dim}"
            )),
        }
    }
    a.details = json!({"decision_type":decision,"round_number":number,"comment_count":comments.len(),"final_response_count":final_count,
        "source_count":sources.len(),"external_action_authorized":false});
    let mut files = BTreeMap::new();
    if let Some(dest) = output {
        if a.ok() {
            for (name, body) in [
                ("reviewer_comments_extracted.md", extracted),
                ("response_matrix.md", matrix),
                ("response_letter.md", letter),
                ("revision_change_log.md", log),
                ("rebuttal_check.md", a.markdown()),
            ] {
                files.insert(name.into(), body.into_bytes());
            }
            files.insert(
                "review_round.snapshot.json".into(),
                snapshot(expected, input)?,
            );
            a.details["output_files"] = json!(files.keys().collect::<Vec<_>>());
        }
        a.kind = "rebuttal_package";
        a.subject = dest.into();
    }
    Ok(Prepared { report: a, files })
}

pub(crate) fn transfer(
    origin: &Input,
    destination: &Input,
    request: &Input,
    dir: &Path,
    expected: Option<&Path>,
) -> Result<Prepared> {
    let mut a = Audit::new("transfer_delta", dir);
    let root = request.project(expected)?;
    let r = &request.value;
    let from = &origin.value;
    let to = &destination.value;
    for input in [origin, destination] {
        let profile = validate_profile(&input.path, &input.value, &input.sha);
        a.findings.extend(profile.findings);
        a.warnings.extend(profile.warnings);
    }
    a.require(
        r["schema_version"] == "1.0",
        "transfer request schema_version must be 1.0.",
    );
    a.require(
        r["origin_target"] == from["target"]["name"]
            && r["selected_target"] == to["target"]["name"]
            && r["selected_target_confirmed"] == true,
        "Unconfirmed transfer destination or mismatched profile.",
    );
    for key in [
        "must_haves",
        "nice_to_haves",
        "deal_breakers",
        "budget_or_access",
        "timing",
        "format_preferences",
    ] {
        a.require(
            r["user_preferences"].get(key).is_some(),
            format!("user_preferences must explicitly record {key}."),
        );
    }
    let candidates = list(&r["candidate_comparison"]);
    a.require(
        candidates
            .iter()
            .any(|c| c["target"] == r["selected_target"])
            && (candidates.len() >= 2 || r["user_named_destination"] == true),
        "Incomplete candidate comparison.",
    );
    for c in candidates {
        a.require(
            matches!(text(c, "verdict"), "submit" | "reshape" | "redirect")
                && !strings(&c["reasons"]).is_empty()
                && !strings(&c["tradeoffs"]).is_empty(),
            "Candidates need verdicts, reasons and tradeoffs.",
        );
    }
    let fit = &r["fit_assessment"];
    a.require(
        !strings(&fit["reasons"]).is_empty(),
        "Missing fit assessment reasons.",
    );
    a.require(
        fit["verdict"] == "submit"
            || (fit["verdict"] == "reshape"
                && fit["reshape_confirmed"] == true
                && !strings(&fit["reshape_actions"]).is_empty()),
        "Choose a suitable destination or confirm the proposed reshape_actions.",
    );
    let identity = &r["paper_identity"];
    a.require(
        identity["confirmed"] == true && !text(identity, "claim_boundary").is_empty(),
        "Missing confirmed paper identity and claim boundary.",
    );
    for key in ["canonical_manuscript", "confirmed_contribution"] {
        if let Err(e) = verify(&root, request, &identity[key]) {
            a.findings.push(format!("{key}: {e:#}"));
        }
    }
    let fields = [from, to]
        .into_iter()
        .filter_map(|v| v["format"].as_object())
        .flat_map(|f| f.keys())
        .filter(|key| *key != "source_ids")
        .collect::<BTreeSet<_>>();
    let format = fields
        .into_iter()
        .map(|key| {
            json!({"field":key,"origin":from["format"][key],"destination":to["format"][key],
        "action":if from["format"][key]==to["format"][key]{"revalidate"}else{"rebuild"}})
        })
        .collect::<Vec<_>>();
    let parts = profile::PARTS.map(|key| {
        json!({"part":key,"origin":from["five_part_preferences"][key],
        "destination":to["five_part_preferences"][key],"action":"rebuild"})
    });
    let package=list(&to["package_requirements"]).iter().map(|req|{
        let action=match text(req,"reuse_policy"){
            "regenerate"=>"regenerate","author_supply"=>"request_from_author",
            _ if !list(&from["package_requirements"]).iter().any(|old|old["id"]==req["id"])=>"create_new",
            _=>"revalidate"
        };
        json!({"requirement_id":req["id"],"role":req["role"],"action":action,"accepted_extensions":req["accepted_extensions"],"condition_status":req["condition_status"]})
    }).collect::<Vec<_>>();
    a.details = json!({"schema_version":"1.0","status":if a.ok(){"READY_TO_REBUILD"}else{"BLOCKED"},
        "origin_target":r["origin_target"],"destination_target":r["selected_target"],"origin_profile_sha256":origin.sha,
        "destination_profile_sha256":destination.sha,"transfer_request_sha256":request.sha,"user_preferences":r["user_preferences"],
        "fit_assessment":fit,"paper_identity":identity,"format_changes":format,"five_part_changes":parts,
        "package_changes":package,"required_next_steps":["Rewrite all five parts for the destination.","Render in the new format.",
        "Rebuild required materials.","Repeat all five readiness checks.","Prepare a new package plan."],"external_action_authorized":false});
    let mut files = BTreeMap::new();
    files.insert("transfer_delta.json".into(), encoded(&a.details)?);
    let mut md = format!(
        "# Journal transfer\n\n{} → {}\n\n| Area | Action |\n|---|---|\n",
        text(r, "origin_target"),
        text(r, "selected_target")
    );
    for (items, key) in [
        (format.as_slice(), "field"),
        (parts.as_slice(), "part"),
        (package.as_slice(), "requirement_id"),
    ] {
        for item in items {
            md.push_str(&row(&[text(item, key), text(item, "action")]));
        }
    }
    for msg in &a.findings {
        writeln!(md, "- {msg}")?;
    }
    files.insert("transfer_delta.md".into(), md.into_bytes());
    for (file, input) in [
        ("origin_target_profile.snapshot.json", origin),
        ("destination_target_profile.snapshot.json", destination),
        ("transfer_request.snapshot.json", request),
    ] {
        files.insert(file.into(), snapshot(expected, input)?);
    }
    Ok(Prepared { report: a, files })
}
