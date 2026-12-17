use super::*;

fn refers_to(value: &Value, root: &Path, target: &Path) -> bool {
    match value {
        Value::Object(fields) => {
            fields
                .get("path")
                .and_then(Value::as_str)
                .is_some_and(|name| {
                    root.join(name)
                        .canonicalize()
                        .is_ok_and(|real| real == target)
                })
                || fields.values().any(|item| refers_to(item, root, target))
        }
        Value::Array(items) => items.iter().any(|item| refers_to(item, root, target)),
        _ => false,
    }
}
fn file(
    root: &Path,
    entry: &Value,
    label: &str,
    issues: &mut Vec<String>,
) -> Result<Option<PathBuf>> {
    if !entry.is_object() {
        issues.push(format!("{label}: file entry must be an object"));
        return Ok(None);
    }
    let name = string(&entry["path"]);
    let path = if name.trim().is_empty() {
        issues.push(format!("{label}: path is required"));
        None
    } else {
        match root.join(name).canonicalize() {
            Ok(p) if !p.starts_with(root) => {
                issues.push(format!("{label}: path escapes package_root: {name}"));
                None
            }
            Ok(p) if p.is_file() => Some(p),
            _ => {
                issues.push(format!("{label}: file does not exist: {name}"));
                None
            }
        }
    };
    let digest = string(&entry["sha256"]);
    if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        issues.push(format!(
            "{label}: sha256 must contain 64 hexadecimal characters"
        ));
    } else if let Some(p) = &path {
        let actual = sha(p)?;
        if !actual.eq_ignore_ascii_case(digest) {
            issues.push(format!(
                "{label}: sha256 mismatch, expected {digest}, observed {actual}"
            ));
        }
    }
    Ok(path)
}
fn manuscript(root: &Path, data: &Value, key: &str, issues: &mut Vec<String>) -> Result<String> {
    if let Some(p) = file(root, &data[key], key, issues)? {
        match fs::read_to_string(p) {
            Ok(raw) => return Ok(raw),
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                issues.push(format!("{key}: expected UTF-8 text"))
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(String::new())
}
pub(super) fn run(index: &Path, report: Option<PathBuf>) -> Result<bool> {
    let data = load(index)?;
    ensure!(
        data["schema_version"] == "1.0",
        "schema_version must be 1.0"
    );
    let base = data
        .get("package_root")
        .map(|v| v.as_str().context("package_root must be a string"))
        .transpose()?
        .unwrap_or(".");
    let root = index
        .canonicalize()?
        .parent()
        .context("index parent")?
        .join(base)
        .canonicalize()?;
    ensure!(root.is_dir(), "invalid package_root");
    let mut issues = vec![];
    let main = manuscript(&root, &data, "main_manuscript", &mut issues)?;
    let supplement = manuscript(&root, &data, "supplementary_material", &mut issues)?;
    let mut claims = BTreeMap::new();
    let mut linked = BTreeSet::new();
    for (i, c) in list(&data["claims"]).iter().enumerate() {
        let id = string(&c["claim_id"]);
        let locator = string(&c["main_text_locator"]);
        if id.trim().is_empty() || claims.contains_key(id) {
            issues.push(format!(
                "claims[{i}]: claim_id must be non-empty and unique"
            ));
            continue;
        }
        if locator.trim().is_empty() || !main.contains(locator) {
            issues.push(format!(
                "claims[{i}]: main_text_locator not found: {locator}"
            ));
        }
        claims.insert(id, c["requires_supplement"] == true);
    }
    if claims.is_empty() {
        issues.push("claims: at least one claim is required".into());
    }
    let mut results = vec![];
    let mut ids = BTreeSet::new();
    for (i, item) in list(&data["items"]).iter().enumerate() {
        let label = format!("items[{i}]");
        let n = issues.len();
        let id = string(&item["supplement_id"]);
        if id.trim().is_empty() || !ids.insert(id) {
            issues.push(format!(
                "{label}: supplement_id must be non-empty and unique"
            ));
        }
        if !matches!(
            string(&item["kind"]),
            "figure" | "table" | "data" | "method" | "note"
        ) {
            issues.push(format!("{label}: invalid kind"));
        }
        if string(&item["scientific_role"]).trim().is_empty() {
            issues.push(format!("{label}: scientific_role is required"));
        }
        let supported = list(&item["supported_claim_ids"]);
        if supported.is_empty() {
            issues.push(format!("{label}: supported_claim_ids must be non-empty"));
        }
        for claim in supported {
            if !claims.contains_key(string(claim)) {
                issues.push(format!("{label}: unknown supported claim: {claim}"));
            } else {
                linked.insert(string(claim));
            }
        }
        for (key, source) in [
            ("main_text_locators", &main),
            ("supplement_locators", &supplement),
        ] {
            if list(&item[key]).is_empty() {
                issues.push(format!("{label}: {key} must be non-empty"));
            }
            for loc in list(&item[key]) {
                if string(loc).trim().is_empty() || !source.contains(string(loc)) {
                    issues.push(format!("{label}: {key} locator not found: {loc}"));
                }
            }
        }
        for key in ["publication_asset", "upload_artifact"] {
            file(&root, &item[key], &format!("{label}.{key}"), &mut issues)?;
        }
        let semantic = &item["semantic_validation"];
        if semantic["status"] != "pass" {
            issues.push(format!(
                "{label}: semantic validation is blocked or missing"
            ));
        }
        for key in ["rendered_surface_summary", "caption_summary"] {
            if string(&semantic[key]).trim().is_empty() {
                issues.push(format!("{label}: semantic_validation.{key} is required"));
            }
        }
        file(
            &root,
            &semantic["review_receipt"],
            &format!("{label}.semantic_validation.review_receipt"),
            &mut issues,
        )?;
        results.push(
            json!({"supplement_id":id,"valid":issues.len()==n,"supported_claim_ids":supported}),
        );
    }
    if results.is_empty() {
        issues.push("items: at least one supplementary evidence item is required".into());
    }
    for (id, required) in claims {
        if required && !linked.contains(id) {
            issues.push(format!(
                "claims.{id}: requires supplementary support but no item links to it"
            ));
        }
    }
    let boundary = issues.len();
    ids.clear();
    if data
        .get("submission_inventory")
        .is_some_and(|v| !v.is_array())
    {
        issues.push("submission_inventory: must be an array".into());
    }
    let inventory = list(&data["submission_inventory"]);
    for (i, item) in inventory.iter().enumerate() {
        let id = string(&item["item_id"]);
        let label = format!("submission_inventory[{i}]");
        if id.trim().is_empty() || !ids.insert(id) {
            issues.push(format!("{label}: item_id must be non-empty and unique"));
        }
        let required = item["required"] == true;
        match string(&item["state"]) {
            "ready" => {
                file(
                    &root,
                    &item["artifact"],
                    &format!("{label}.artifact"),
                    &mut issues,
                )?;
            }
            "needs_author" if required => issues.push(format!(
                "{label} ({id}): required item still needs author input"
            )),
            "not_applicable"
                if required && string(&item["justification"]).trim().chars().count() < 12 =>
            {
                issues.push(format!(
                    "{label}: required not_applicable item needs a specific justification"
                ))
            }
            "needs_author" | "not_applicable" => (),
            _ => issues.push(format!("{label}: invalid state")),
        }
    }
    let out = json!({
        "schema_version":"1.0","status":if issues.is_empty(){"PASS"}else{"BLOCKED"},"package_root":root,
        "signals":{"supplement_evidence_index_valid":boundary==0,"submission_inventory_complete": !inventory.is_empty()&&issues.len()==boundary,"external_submission_ready":false},
        "item_results":results,"evidence_blockers":&issues[..boundary],"inventory_blockers":&issues[boundary..],"blockers":issues,
        "warnings":if inventory.is_empty(){vec!["No submission inventory supplied. Package completeness was not assessed."]}else{vec![]},
        "completion_boundary":"A local index cannot authorize external submission."
    });
    if let Some(path) = report {
        if path.try_exists()? {
            let target = path.canonicalize()?;
            ensure!(
                target != index.canonicalize()? && !refers_to(&data, &root, &target),
                "report would overwrite the index or an indexed artifact"
            );
        }
        save_json(&path, &out)?;
    }
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(issues.is_empty())
}
