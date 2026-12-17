//! Inspect a final engine transcript supplied explicitly by the CLI user.
//! A log cannot establish the origin or visual correctness of the rendered PDF.
use super::*;

pub(crate) fn blocking_issue(line: &str) -> Option<&'static str> {
    let issue = if line.starts_with("Overfull \\hbox") || line.starts_with("Overfull \\vbox") {
        "overfull_box"
    } else if line.starts_with("LaTeX Font Warning:")
        || line.starts_with("(Font)") && line.contains("tried instead")
        || line.starts_with("Package fontspec Warning:")
    {
        "font_warning"
    } else if line.starts_with("Missing character:") {
        "missing_glyph"
    } else if line.starts_with("LaTeX Warning:") && line.contains("undefined")
        || line.starts_with("Package biblatex Warning: Please (re)run Biber")
        || line.starts_with("Package natbib Warning:") && line.contains("undefined")
    {
        "unresolved_reference"
    } else if line.starts_with("! ")
        || line.contains("LaTeX Error:")
        || line.contains("Fatal error occurred")
    {
        "engine_error"
    } else {
        return None;
    };
    Some(issue)
}

pub(super) fn inspect(a: &mut Audit, path: &Path) -> Result<()> {
    let bytes = read(None, path, 16 << 20)?;
    let log = std::str::from_utf8(&bytes).context("expected a UTF-8 TeX log")?;
    let class = log.lines().find_map(|s| {
        s.strip_prefix("Document Class: ")?
            .split_whitespace()
            .next()
    });
    let expected = list(&a.details["checks"])
        .iter()
        .find(|c| c["id"] == "document_class")
        .and_then(|c| c["expected"].as_str());
    let class_matches = class.is_some() && class == expected;
    a.require(
        class_matches,
        "TeX log has a missing or different document class.",
    );
    let stem = a
        .subject
        .file_stem()
        .and_then(|s| s.to_str())
        .context("invalid TeX filename")?;
    let finished = log.lines().any(|line| {
        let Some(output) = line.strip_prefix("Output written on ") else {
            return false;
        };
        ["pdf", "xdv", "dvi"].iter().any(|ext| {
            output.starts_with(&format!("{stem}.{ext} ("))
                || output.starts_with(&format!("\"{stem}.{ext}\" ("))
        })
    });
    a.require(
        finished,
        "TeX log has no completed output for this job name.",
    );

    let mut counts = BTreeMap::<&str, usize>::new();
    let mut locations = Vec::new();
    let mut underfull = 0;
    for (index, line) in log.lines().enumerate() {
        let line = line.trim_start();
        let Some(issue) = blocking_issue(line) else {
            if line.starts_with("Underfull \\") {
                underfull += 1;
            }
            continue;
        };
        *counts.entry(issue).or_default() += 1;
        if locations.len() < 40 {
            locations.push(json!({"line":index+1,"issue":issue}));
        }
    }
    for (issue, count) in &counts {
        a.findings.push(format!("TeX log {issue} ({count} lines)."));
    }
    if underfull != 0 {
        a.warnings.push(format!(
            "{underfull} underfull boxes in TeX log. Check spacing."
        ));
    }
    a.details["checks"]
        .as_array_mut()
        .context("missing layout checks")?
        .push(json!({
            "id":"tex_log","observed":counts,"passed":class_matches && finished && counts.is_empty()
        }));
    a.details["tex_log"] = json!({
        "sha256": digest(&bytes), "document_class": class, "output_completed": finished,
        "blocking_lines": counts,"first_locations":locations, "underfull_boxes": underfull
    });
    Ok(())
}
