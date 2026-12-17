//! Workspace-only production tools. Recommendations do not change the approved manuscript.
use super::*;

fn job_id(p: &Value) -> Result<&str> {
    let job = identifier(field(p, "job_id")?)?;
    ensure!(
        job.len() <= 48 && !job.contains(['.', ':']),
        "invalid job_id"
    );
    Ok(job)
}
fn directory(p: &Value) -> Result<String> {
    Ok(format!("paper/figure-candidates/job-{}", job_id(p)?))
}
fn input(root: &Path, p: &Value, key: &str) -> Result<PathBuf> {
    let rel = field(p, key)?;
    ensure!(rel.starts_with("paper/"), "expected path under paper/");
    files::open(root, rel)?;
    Ok(root.join(rel))
}

pub(super) fn layout(root: &Path, p: &Value) -> Result<Value> {
    let job = job_id(p)?;
    let config = input(root, p, "layout")?;
    let source = input(root, p, "manuscript")?;
    let dir = format!("paper/journal-layouts/job-{job}");
    let out = root.join(&dir);
    files::directory(&root.join("paper/journal-layouts"))?;
    ensure!(
        !out.try_exists()? && !out.is_symlink(),
        "use a new journal job_id"
    );
    let report = crate::journal::layout_project(&config, &source, Some(&out), None)?;
    ensure!(
        report.ok(),
        "layout blocked: {}",
        report.findings.join(", ")
    );
    Ok(
        json!({"job_id":job,"layout":p["layout"],"source":p["manuscript"],
        "manuscript":format!("{dir}/main.tex"),"receipt":format!("{dir}/layout_receipt.json"),
        "layout_sha256":report.details["layout_sha256"],"manuscript_sha256":report.details["manuscript_sha256"],
        "rendered_layout_verified":false,"submission_ready":false}),
    )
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
    let path = |key: &str| input(root, p, key);
    let optional = |k: &str| p.get(k).map(|_| path(k)).transpose();
    if op == "check_journal_layout" {
        return Ok(crate::journal::layout_project(
            &path("layout")?,
            &path("manuscript")?,
            None,
            optional("receipt")?.as_deref(),
        )?
        .payload());
    }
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
