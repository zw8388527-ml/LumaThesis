//! Only the compatibility boundary understands the retired wire namespace.
//! Keep it out of the advertised schema, tool lists and migration reports.
use super::*;
use std::sync::LazyLock;

const CURRENT: &str = "lumathesis";
use crate::compat::PRIOR_NAMESPACE as PREVIOUS;

pub(super) fn kernel_id() -> &'static str {
    static ID: LazyLock<String> = LazyLock::new(|| format!("{}5", *PREVIOUS));
    &ID
}

fn suffix(record: &Value) -> Option<&str> {
    record["contract"].as_str()?.strip_prefix(PREVIOUS.as_str())
}

pub(super) fn event_contract(record: &Value) -> bool {
    suffix(record) == Some(".domain-event")
}

pub(super) fn kernel_contract(record: &Value) -> Option<&str> {
    suffix(record)?.strip_prefix("5.")
}

// Recognize complete reserved protocol values, never perform a substring
// replacement on a user's title, research text, file names or identifiers.
fn protocol_value(key: &str, tail: &str) -> bool {
    match key {
        "contract" => matches!(
            tail,
            ".domain-event"
                | ".integration-job"
                | ".delivery-check"
                | ".publication-cycle.result"
                | "5.web-agent-status"
                | "5.manuscript-rebuild"
                | "5.local-delegation-grant"
                | "5.academic-stage-answer"
                | "5.runtime-research-bundle"
                | "5.contribution-candidate-preparation"
                | "5.claim-evidence-argument-graph"
                | "5.figure-candidate-registration"
                | "5.figure-final-mapping-registration"
                | "5.figure-reference-mapping"
                | "5.figure-reference-plan/1.0"
                | "5.figure-correction-request/1.0"
                | "5.target-size-legibility-profile"
                | "5.revision-diff"
                | "5.publication-re-review"
                | "5.web-agent-result"
                | "5.web-agent-independent-review"
        ),
        "producer_id" => matches!(tail, "-public-import" | "5.product-runner.final-mapping"),
        "actor_id" => tail == "-web-agent",
        "source" => tail == "5.skill_bridge",
        "authority_kind" => tail == "_master",
        "probe_version" => tail == "-neutral-background/1.0",
        _ => false,
    }
}

fn translate(data: &mut Value, from: &str, to: &str) -> bool {
    let mut changed = false;
    match data {
        Value::Array(items) => {
            for item in items {
                changed |= translate(item, from, to);
            }
        }
        Value::Object(fields) => {
            for (key, value) in fields {
                match key.as_str() {
                    // These are frozen hash inputs, including arbitrary JSON
                    // supplied by the user. Keep them byte-for-byte comparable.
                    "base_inputs" | "input_artifacts" | "inventory" => continue,
                    _ if value.is_object() || value.is_array() => {
                        changed |= translate(value, from, to);
                    }
                    _ => {
                        if let Some(tail) = value.as_str().and_then(|raw| raw.strip_prefix(from))
                            && protocol_value(key, tail)
                        {
                            *value = Value::String(format!("{to}{tail}"));
                            changed = true;
                        }
                    }
                }
            }
        }
        _ => {}
    }
    changed
}

// Read an existing local profile without a bulk rewrite. The migration
// preflight verifies the original raw snapshot against its stored digest.
pub(in crate::service) fn normalize_task(task: &mut Value) {
    if task["migration"]["source"] == kernel_id() {
        task["migration"]["source"] = json!("legacy_sqlite");
    }
    if let Some(job) = task.get_mut("legacy_job").filter(|v| v.is_object()) {
        crate::compat::job_metadata(job);
    }
    normalize_protocol(task);
}

pub(in crate::service) fn normalize_protocol(value: &mut Value) {
    translate(value, crate::compat::V11, CURRENT);
    translate(value, &PREVIOUS, CURRENT);
}

// Both prior versions include the tool name in each command digest. On a retry the
// operation, caller surface, payload and version still have to match exactly.
pub(in crate::service) fn matches_prior_command(
    digest: &str,
    op: &str,
    web: bool,
    req: &Value,
) -> Result<bool> {
    for prior in [crate::compat::V11, PREVIOUS.as_str()] {
        let name = format!("{prior}_{op}");
        let matches = |request: &Value| -> Result<bool> {
            Ok(hash(serde_json::to_vec(&(&name, web, request))?) == digest)
        };
        if matches(req)? {
            return Ok(true);
        }
        let mut original = req.clone();
        if translate(&mut original, CURRENT, prior) && matches(&original)? {
            return Ok(true);
        }
    }
    Ok(false)
}
