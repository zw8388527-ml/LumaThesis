//! Narrow input adapters for releases before 0.11. Never rewrite file bytes,
//! user text or paths in place. Only the new names are used for new output.
use serde_json::Value;
use std::path::{Path, PathBuf};

pub(crate) static PRIOR_NAMESPACE: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| old_skill("").replace('-', ""));
pub(crate) fn prior_config() -> String {
    format!("{}_config.json", old_skill("").replace('-', "_"))
}

pub(crate) fn config_path(root: &Path) -> PathBuf {
    let current = root.join("quilltrace_config.json");
    if current.exists() || current.is_symlink() {
        return current;
    }
    let prior = root.join(prior_config());
    if prior.is_file() && !prior.is_symlink() {
        prior
    } else {
        current
    }
}

pub(crate) fn old_skill(suffix: &str) -> String {
    let stage = if suffix == "writing" {
        "followwriting"
    } else {
        suffix
    };
    let base = ["paper", "spine"].join("-");
    if stage.is_empty() {
        base
    } else {
        format!("{base}-{stage}")
    }
}

/// Compare a reserved marker without mutating any data covered by a digest.
pub(crate) fn marker(raw: &Value, current: &str) -> bool {
    let Some(text) = raw.as_str() else {
        return false;
    };
    if text == current {
        return true;
    }
    let Some(tail) = current.strip_prefix("quilltrace") else {
        return false;
    };
    text.strip_prefix(PRIOR_NAMESPACE.as_str()) == Some(tail)
}

pub(crate) fn figure_table(table: &str) -> bool {
    let method = "/references/figure-reference-mapping.md#1.0";
    if let Some(skill) = table.strip_suffix(method) {
        return skill == "quilltrace" || skill == old_skill("");
    }
    if let Some((product, version)) = table.split_once("_VERA_FIGURE_MAPPING.md#MASTER_FROZEN_") {
        return matches!(version, "V1" | "V3")
            && (product == "QUILLTRACE" || product == PRIOR_NAMESPACE.to_ascii_uppercase());
    }
    false
}

pub(crate) fn job_metadata(job: &mut Value) {
    let contract = "quilltrace.integration-job";
    if marker(&job["contract"], contract) {
        job["contract"] = Value::String(contract.into());
    }
    if let Some(required) = job
        .get_mut("paper")
        .and_then(|v| v.get_mut("required_artifacts"))
        .and_then(Value::as_array_mut)
    {
        let previous = prior_config();
        for file in required {
            if file.as_str() == Some(&previous) {
                *file = Value::String("quilltrace_config.json".into());
            }
        }
    }
}
