//! Workspace-only production tools. Recommendations do not change the approved manuscript.
use super::*;

fn directory(p: &Value) -> Result<String> {
    let job = identifier(field(p, "job_id")?)?;
    ensure!(
        job.len() <= 48 && !job.contains(['.', ':']),
        "invalid figure job_id"
    );
    Ok(format!("paper/figure-candidates/job-{job}"))
}

pub(super) fn generate(root: &Path, p: &Value) -> Result<Value> {
    let dir = directory(p)?;
    ensure!(p["config"]["figures"].is_array(), "expected config.figures");
    let report = crate::figmirror::generate(root, &root.join(&dir), &p["config"])?;
    Ok(
        json!({"job_id":p["job_id"],"directory":dir,"report":format!("{dir}/ranking.json"),
        "figure_count":report["figure_count"],"decision":report["decision"],
        "selected_candidates":report["selected_candidates"],"all_candidates_passed":report["all_candidates_passed"],
        "quality_approval":false}),
    )
}

pub(super) fn inspect(root: &Path, op: &str, p: &Value) -> Result<Value> {
    if op == "rank_figures" {
        let dir = directory(p)?;
        let mut report = crate::figmirror::rank(root, &root.join(dir), &Value::Null)?;
        report["job_id"] = p["job_id"].clone();
        return Ok(report);
    }
    let path = |key: &str| -> Result<PathBuf> {
        let rel = field(p, key)?;
        ensure!(rel.starts_with("paper/"), "expected path under paper/");
        files::open(root, rel)?;
        Ok(root.join(rel))
    };
    let optional = |k: &str| p.get(k).map(|_| path(k)).transpose();
    let phase = if p.get("phase").is_some() {
        field(p, "phase")?
    } else {
        "writing"
    };
    crate::journal::audit(
        root,
        &path("profile")?,
        &path("manuscript")?,
        phase,
        optional("plan")?.as_deref(),
        optional("rendered_pdf")?.as_deref(),
    )
}
