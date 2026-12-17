//! V5 source, claim, result and submission records.
use super::*;

const METADATA: &[&str] = &[
    "title",
    "authors",
    "affiliations",
    "corresponding_author",
    "funding",
    "conflicts",
    "ethics",
    "data_availability",
    "code_availability",
    "author_contributions",
    "ai_use_disclosure",
];

pub(super) fn metadata(dir: &Path) -> Value {
    let path = dir.join("submission_metadata.json");
    let mut findings = vec![];
    let data = load_or_note(&path, &mut findings);
    let fields = &data["fields"];
    let mut counts = HashMap::<String, usize>::new();
    if !fields.is_object() {
        findings.push("fields must be a JSON object".into());
    } else {
        for name in METADATA {
            let entry = &fields[*name];
            if !entry.is_object() {
                findings.push(format!("fields.{name} is missing"));
                continue;
            }
            let state = s(&entry["state"]).to_ascii_lowercase();
            match state.as_str() {
                "provided" => {
                    let value = &entry["value"];
                    if blank(value)
                        || value
                            .as_array()
                            .is_some_and(|items| items.iter().all(blank))
                    {
                        findings.push(format!("fields.{name} is provided but value is empty"));
                    }
                }
                "not_applicable" | "blinded" => {
                    if s(&entry["reason"]).is_empty() {
                        findings.push(format!("fields.{name} is {state} but reason is empty"));
                    }
                }
                _ => {
                    findings.push(format!("fields.{name}.state must be provided, not_applicable, or blinded. Got '{state}'"));
                    continue;
                }
            }
            *counts.entry(state).or_default() += 1;
        }
    }
    let count = |key: &str| counts.get(key).copied().unwrap_or_default();
    json!({
        "path":path,"ok":findings.is_empty(),"provided":count("provided"),
        "not_applicable":count("not_applicable"),"blinded":count("blinded"),"findings":findings
    })
}

const GROUPS: [(&str, &str, char); 6] = [
    ("sources", "source_ids", 'S'),
    ("claims", "claim_ids", 'C'),
    ("numeric_facts", "numeric_fact_ids", 'N'),
    ("methods", "method_ids", 'M'),
    ("outcomes", "outcome_ids", 'O'),
    ("results", "result_ids", 'R'),
];

fn links(value: &Value) -> Vec<&str> {
    match value {
        Value::String(value) if !value.trim().is_empty() => vec![value.trim()],
        _ => arr(value).iter().map(s).filter(|v| !v.is_empty()).collect(),
    }
}

fn verify_state(record: &Value, group: &str, phase: &str, findings: &mut Vec<String>) -> bool {
    let id = s(&record["id"]);
    let state = s(&record["verification_state"]).to_ascii_lowercase();
    match state.as_str() {
        "verified" => {
            if s(&record["verified_by"]).is_empty() {
                findings.push(format!("{id} is verified but verified_by is empty"));
            }
        }
        "user_authoritative" => {
            if s(&record["evidence_locator"]).is_empty() {
                findings.push(format!(
                    "{id} is user_authoritative but evidence_locator is empty"
                ));
            }
        }
        "not_applicable" => {}
        "" => {
            if !matches!(group, "claims" | "outcomes") {
                findings.push(format!("{id} must declare verification_state"));
            }
            return false;
        }
        "planned" | "unverified" if phase == "planning" => return false,
        _ => {
            findings.push(format!(
                "{id} verification_state '{state}' is not allowed in {phase} phase"
            ));
            return false;
        }
    }
    true
}
fn content(record: &Value, group: &str, phase: &str, findings: &mut Vec<String>) {
    let id = s(&record["id"]);
    let missing = |name: &str| links(&record[name]).is_empty();
    match group {
        "claims" => {
            for key in ["text", "boundary"] {
                if s(&record[key]).is_empty() {
                    findings.push(format!("{id} claim {key} is empty"));
                }
            }
            if missing("source_ids") && missing("result_ids") {
                findings.push(format!("{id} must link to source_ids or result_ids"));
            }
            if phase == "final" && record["used_in_final"] == true && missing("result_ids") {
                findings.push(format!("{id} is used_in_final but has no result_ids"));
            }
        }
        "results" => {
            if missing("claim_ids") {
                findings.push(format!("{id} must link to at least one claim_id"));
            }
            if missing("method_ids") || missing("outcome_ids") {
                findings.push(format!("{id} must link method_ids and outcome_ids"));
            }
            if blank(&record["conditions"]) {
                findings.push(format!("{id} conditions are empty"));
            }
            if blank(&record["uncertainty"]) {
                findings.push(format!(
                    "{id} uncertainty/statistical-boundary note is empty"
                ));
            }
        }
        _ => {}
    }
}

pub(super) fn evidence(dir: &Path, phase: &str) -> Value {
    let path = dir.join("scientific_evidence_ledger.json");
    let mut findings = vec![];
    let data = load_or_note(&path, &mut findings);
    let valid_root = data.is_object();
    if findings.is_empty() && !valid_root {
        findings.push("ledger root must be a JSON object".into());
    }
    let mut counts = json!({});
    let mut ids = HashSet::new();
    let mut all = vec![];
    // Index first to allow forward links and find duplicate identifiers independently of order.
    for (group, _, prefix) in GROUPS {
        let items = &data["records"][group];
        let records = arr(items);
        counts[group] = json!(records.len());
        if !valid_root {
            continue;
        }
        if group != "numeric_facts" && records.is_empty() {
            findings.push(format!("records.{group} must contain at least one record"));
        } else if !items.is_null() && !items.is_array() {
            findings.push(format!("records.{group} must be a list"));
        }
        for (i, record) in records.iter().enumerate() {
            let id = s(&record["id"]);
            if !id
                .strip_prefix(prefix)
                .is_some_and(|n| n.len() >= 3 && n.bytes().all(|c| c.is_ascii_digit()))
            {
                findings.push(format!(
                    "records.{group}[{}] has invalid id '{id}'. Expected {prefix}###",
                    i + 1
                ));
            } else if !ids.insert(id) {
                findings.push(format!("duplicate record id: {id}"));
            }
            all.push((group, record));
        }
    }
    let mut linked = 0;
    let mut verified = 0;
    for (group, record) in all {
        let id = s(&record["id"]);
        if verify_state(record, group, phase, &mut findings) {
            verified += 1;
        }
        for (_, field, prefix) in GROUPS {
            let value = &record[field];
            if !value.is_null()
                && !value.is_string()
                && (!value.is_array() || arr(value).iter().any(|x| s(x).is_empty()))
            {
                findings.push(format!(
                    "{id}.{field} requires a string ID or a list of IDs"
                ));
            }
            for target in links(value) {
                if !ids.contains(target) {
                    findings.push(format!("{id}.{field} references missing id {target}"));
                } else if !target.starts_with(prefix) {
                    findings.push(format!(
                        "{id}.{field} references {target}, expected {prefix}###"
                    ));
                } else {
                    linked += 1;
                }
            }
        }
        content(record, group, phase, &mut findings);
    }
    if valid_root
        && phase == "final"
        && !s(&data["status"]).eq_ignore_ascii_case("manuscript_ready")
    {
        findings.push("ledger status must be 'manuscript_ready' for final audit".into());
    }
    json!({
        "path":path,"phase":phase,"ok":findings.is_empty(),"counts":counts,
        "linked_records":linked,"verified_records":verified,"findings":findings
    })
}
