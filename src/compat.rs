//! Narrow input adapters for releases before 0.12. Never rewrite file bytes,
//! user text or paths in place. Only the new names are used for new output.
use serde_json::Value;
use std::path::{Path, PathBuf};

pub(crate) const V11: &str = "quilltrace";
pub(crate) const V11_PRODUCT: &str = "QuillTrace";

pub(crate) fn previous_configs() -> [String; 2] {
    [format!("{V11}_config.json"), prior_config()]
}

pub(crate) static PRIOR_NAMESPACE: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| old_skill("").replace('-', ""));
pub(crate) fn prior_config() -> String {
    format!("{}_config.json", old_skill("").replace('-', "_"))
}

pub(crate) fn config_path(root: &Path) -> PathBuf {
    let current = root.join("lumathesis_config.json");
    if current.exists() || current.is_symlink() {
        return current;
    }
    previous_configs()
        .iter()
        .map(|file| root.join(file))
        .find(|path| path.is_file() && !path.is_symlink())
        .unwrap_or(current)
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
    let Some(tail) = current.strip_prefix("lumathesis") else {
        return false;
    };
    text.strip_prefix(V11) == Some(tail)
        || text.strip_prefix(PRIOR_NAMESPACE.as_str()) == Some(tail)
}

pub(crate) fn figure_table(table: &str) -> bool {
    let method = "/references/figure-reference-mapping.md#1.0";
    if let Some(skill) = table.strip_suffix(method) {
        return skill == "lumathesis" || skill == V11 || skill == old_skill("");
    }
    if let Some((product, version)) = table.split_once("_VERA_FIGURE_MAPPING.md#MASTER_FROZEN_") {
        return matches!(version, "V1" | "V3")
            && (product == "LUMATHESIS"
                || product == V11.to_ascii_uppercase()
                || product == PRIOR_NAMESPACE.to_ascii_uppercase());
    }
    false
}

pub(crate) fn job_metadata(job: &mut Value) {
    let contract = "lumathesis.integration-job";
    if marker(&job["contract"], contract) {
        job["contract"] = Value::String(contract.into());
    }
    if let Some(required) = job
        .get_mut("paper")
        .and_then(|v| v.get_mut("required_artifacts"))
        .and_then(Value::as_array_mut)
    {
        let previous = previous_configs();
        for file in required {
            if previous.iter().any(|old| file.as_str() == Some(old)) {
                *file = Value::String("lumathesis_config.json".into());
            }
        }
    }
}
