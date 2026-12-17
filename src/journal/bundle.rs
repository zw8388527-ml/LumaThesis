//! Prepare bytes once. The CLI and the Web-approved legacy action write exactly these bytes.
use super::*;
use regex::Regex;
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::SimpleFileOptions};

pub(crate) struct Prepared {
    pub(crate) report: Audit,
    pub(crate) files: BTreeMap<String, Vec<u8>>,
}
pub(super) fn encoded(v: &Value) -> Result<Vec<u8>> {
    Ok((serde_json::to_string_pretty(v)? + "\n").into_bytes())
}
pub(super) fn output_name<'a>(item: &'a Value, path: &'a Path) -> &'a str {
    item["output_name"]
        .as_str()
        .unwrap_or_else(|| path.file_name().and_then(|s| s.to_str()).unwrap_or(""))
}
pub(super) fn safe_name(name: &str) -> bool {
    name.split('/').all(|piece| {
        let base = piece
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end()
            .to_ascii_uppercase();
        !piece.is_empty()
            && !piece.starts_with('.')
            && !piece.ends_with([' ', '.'])
            && !piece
                .chars()
                .any(|c| c.is_control() || "<>:\"\\|?*".contains(c))
            && !matches!(
                base.as_str(),
                "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
            )
            && !base
                .strip_prefix("LPT")
                .or_else(|| base.strip_prefix("COM"))
                .is_some_and(|n| {
                    matches!(
                        n,
                        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                    )
                })
    })
}
fn archive(files: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>> {
    let mut zip = ZipWriter::new(Cursor::new(vec![]));
    let options = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(Some(9))
        .last_modified_time(zip::DateTime::default())
        .unix_permissions(0o644);
    for (path, bytes) in files {
        if let Some(name) = path.strip_prefix("upload/") {
            zip.start_file(name, options)?;
            zip.write_all(bytes)?;
        }
    }
    Ok(zip.finish()?.into_inner())
}

fn searchable(path: &Path, bytes: &[u8]) -> Result<String> {
    match extension(path).as_str() {
        "md" | "txt" | "tex" | "json" | "csv" | "tsv" | "xml" | "bib" => {
            Ok(String::from_utf8_lossy(bytes).into_owned())
        }
        "docx" => {
            let text = crate::documents::text(path)?;
            ensure!(
                crate::sha(path)? == digest(bytes),
                "Word document changed during inspection"
            );
            Ok(text)
        }
        "pdf" => {
            ensure!(bytes.starts_with(b"%PDF-"), "invalid PDF header");
            Ok(String::new())
        }
        _ => Ok(String::new()),
    }
}

pub(super) fn verify(root: &Path, input: &Input, r: &Value) -> Result<Value> {
    let path = input.resolve(text(r, "path"));
    let raw = read(Some(root), &path, 128 << 20)?;
    let hash = digest(raw);
    ensure!(
        hash.eq_ignore_ascii_case(text(r, "sha256")),
        "invalid receipt hash for {}",
        path.display()
    );
    Ok(json!({"path":path,"sha256":hash}))
}

pub(crate) fn prepare(
    profile: &Input,
    plan: &Input,
    output: &Path,
    expected: Option<&Path>,
) -> Result<Prepared> {
    let root = plan.project(expected)?;
    let p = &plan.value;
    let data = &profile.value;
    let target = &data["target"]["name"];
    let mut a = Audit::new("submission_bundle", output);
    let mut files = BTreeMap::new();
    let manuscript = text(&p["compliance_inputs"], "manuscript_path");
    let rule_result = if manuscript.is_empty() {
        let mut r = Audit::new("journal_rules", Path::new("<missing>"));
        r.findings.push("submission_package_plan.compliance_inputs.manuscript_path is required for final journal-rule revalidation.".into());
        r
    } else {
        let path = plan.resolve(manuscript);
        completed(
            "journal_rules",
            &path,
            check(Some(&root), profile, &path, "final", Some(plan), None),
        )
    };
    a.findings.extend(rule_result.findings.iter().cloned());
    a.warnings.extend(rule_result.warnings.iter().cloned());
    a.require(
        p["schema_version"] == "1.0",
        "package plan schema_version must be 1.0.",
    );
    a.require(
        p["target_name"] == *target,
        "package plan target_name does not match the target profile.",
    );
    a.require(
        p["target_profile_sha256"] == profile.sha,
        "package plan target_profile_sha256 is stale.",
    );
    for key in [
        "target_selected",
        "author_identity_and_order",
        "declarations_approved",
        "exclusive_submission",
    ] {
        a.require(
            list(&p["author_confirmations"])
                .iter()
                .any(|c| c["id"] == key && c["status"] == "confirmed"),
            format!("Author confirmation is not complete: {key}"),
        );
    }
    let mut items = BTreeMap::new();
    let mut entries = vec![];
    let mut pending = vec![];
    let mut names = BTreeSet::new();
    let mut total = 0usize;
    for item in list(&p["items"]) {
        let key = text(item, "requirement_id");
        a.require(
            !key.is_empty() && items.insert(key, item).is_none(),
            format!("Duplicate or empty package plan requirement_id: {key}"),
        );
    }
    let placeholders = placeholders()?;
    let forbidden = strings(&p["forbidden_target_terms"]);
    for req in list(&data["package_requirements"]) {
        let id = text(req, "id");
        let item = items.remove(id);
        let optional = req["disposition"] == "optional";
        if req["disposition"] == "conditional" && req["condition_status"] == "unresolved" {
            a.findings.push(format!(
                "Conditional package requirement is unresolved: {id}"
            ));
            pending.push(id);
            continue;
        }
        if req["condition_status"] != "applies" {
            continue;
        }
        let Some(item) = item.filter(|v| v["status"] == "ready") else {
            let message = format!("Missing or unready package item: {id}");
            if optional {
                a.warnings.push(message);
            } else {
                a.findings.push(message);
                pending.push(id);
            }
            continue;
        };
        let stage = || -> Result<(String, Value, Vec<u8>)> {
            let path = plan.resolve(text(item, "source_path"));
            let bytes = read(Some(&root), &path, 128 << 20)?;
            ensure!(!bytes.is_empty(), "empty package item");
            let name = output_name(item, &path);
            ensure!(safe_name(name), "unsafe output_name: {name}");
            let ext = extension(&path);
            ensure!(
                extension(Path::new(name)) == ext
                    && strings(&req["accepted_extensions"])
                        .iter()
                        .any(|s| s.eq_ignore_ascii_case(&format!(".{ext}"))),
                "extension mismatch"
            );
            let visible = searchable(&path, &bytes)?;
            ensure!(
                !placeholders.is_match(&visible),
                "contains unresolved placeholders"
            );
            let lower = visible.to_lowercase();
            for term in &forbidden {
                ensure!(
                    !lower.contains(&term.to_lowercase()),
                    "contains old-target terms: {term}"
                );
            }
            let receipts = list(&item["validation_receipts"]);
            ensure!(!receipts.is_empty(), "no validation_receipts");
            let verified = receipts
                .iter()
                .map(|r| verify(&root, plan, r))
                .collect::<Result<Vec<_>>>()?;
            let hash = digest(&bytes);
            if !item["source_sha256"].is_null() {
                ensure!(item["source_sha256"] == hash, "source_sha256 mismatch");
            }
            if let Some(checked) = rule_result.details["checked_package_sha256"].get(id) {
                ensure!(
                    checked == &hash,
                    "package item changed after rule validation"
                );
            }
            let role = text(req, "role");
            if matches!(role, "main_manuscript" | "blinded_manuscript") {
                if matches!(ext.as_str(), "md" | "txt" | "tex") {
                    ensure!(
                        rule_result.details["manuscript_sha256"] == hash,
                        "checked source differs from packaged manuscript"
                    );
                }
                if ext == "pdf" && !rule_result.details["rendered_pdf_sha256"].is_null() {
                    ensure!(
                        rule_result.details["rendered_pdf_sha256"] == hash,
                        "page count refers to a different PDF"
                    );
                }
            }
            let out = format!("upload/{name}");
            let record = json!({"requirement_id":id,"role":role,"source_path":path,"source_sha256":hash,
                "output_path":out,"output_sha256":hash,"size_bytes":bytes.len(),"validation_receipts":verified,
                "transformation":"copy"});
            Ok((out, record, bytes))
        };
        match stage() {
            Err(e) => a.findings.push(format!("Package item {id}: {e:#}")),
            Ok((out, record, bytes)) => {
                a.require(
                    names.insert(out.to_lowercase()),
                    "Two package items resolve to the same output path.",
                );
                total += bytes.len();
                ensure!(total <= 256 << 20, "submission bundle exceeds 256 MiB");
                files.insert(out, bytes);
                entries.push(record);
            }
        }
    }
    a.require(
        items.is_empty(),
        format!(
            "Package plan contains unknown requirement_ids: {:?}",
            items.keys()
        ),
    );
    // Only explicitly approved files may enter a submission ZIP. A TeX upload
    // must contain the exact child documents counted by the final audit.
    for entry in &entries {
        let output = text(entry, "output_path");
        if matches!(
            text(entry, "role"),
            "main_manuscript" | "blinded_manuscript"
        ) && extension(Path::new(output)) == "tex"
        {
            let dir = output.rsplit_once('/').context("missing upload prefix")?.0;
            for input in list(&rule_result.details["tex_inputs"])
                .iter()
                .chain(list(&rule_result.details["layout"]["dependencies"]))
            {
                let expected = format!("{dir}/{}", text(input, "path"));
                a.require(
                    entries.iter().any(|e| {
                        e["output_path"] == expected && e["output_sha256"] == input["sha256"]
                    }),
                    format!(
                        "Missing or changed TeX dependency in approved package items: {expected}"
                    ),
                );
            }
        }
    }
    a.require(!entries.is_empty(), "No ready package items.");
    if !a.ok() {
        files.clear();
        entries.clear();
    }
    for (name, file) in [
        ("target_profile.snapshot.json", profile),
        ("package_plan.snapshot.json", plan),
    ] {
        let bytes = read(expected, &file.path, 8 << 20)?;
        ensure!(digest(&bytes) == file.sha, "input changed during assembly");
        files.insert(name.to_owned(), bytes);
    }
    let report = encoded(&rule_result.payload())?;
    let markdown = rule_result.markdown().into_bytes();
    let rules = json!({"status":if rule_result.ok(){"PASS"}else{"BLOCKED"},"json_path":"journal_rules_final.json",
        "json_sha256":digest(&report),"markdown_path":"journal_rules_final.md","markdown_sha256":digest(&markdown),
        "rule_count":list(&rule_result.details["rules"]).len(),"manuscript_sha256":rule_result.details["manuscript_sha256"]});
    files.insert("journal_rules_final.json".into(), report);
    files.insert("journal_rules_final.md".into(), markdown);
    let mut zip = Value::Null;
    if a.ok() {
        let bytes = archive(&files)?;
        let hash = digest(&bytes);
        zip = json!({"path":"submission_bundle.zip","sha256":hash,"size_bytes":bytes.len()});
        files.insert("submission_bundle.zip".into(), bytes);
        files.insert(
            "submission_bundle.sha256".into(),
            format!("{hash}  submission_bundle.zip\n").into_bytes(),
        );
    }
    a.details = json!({"schema_version":"1.0","status":if a.ok(){"READY"}else{"BLOCKED"},"target":target,
        "target_profile_sha256":profile.sha,"package_plan_sha256":plan.sha,"items":entries,"pending_actions":pending,
        "warnings":a.warnings,"findings":a.findings,"external_action_authorized":false,"journal_rules":rules,"archive":zip});
    files.insert("bundle_manifest.json".into(), encoded(&a.details)?);
    let mut md = format!(
        "# Submission bundle\n\n- Target — {}\n- Status — {}\n- External action authorized — false\n\n",
        text(&a.details, "target"),
        text(&a.details, "status")
    );
    for item in &entries {
        md.push_str(&format!(
            "- {} — {} — {}\n",
            item["requirement_id"], item["output_path"], item["output_sha256"]
        ));
    }
    for finding in &a.findings {
        md.push_str(&format!("- {finding}\n"));
    }
    files.insert("bundle_manifest.md".into(), md.into_bytes());
    Ok(Prepared { report: a, files })
}

// Resolve the deepest existing ancestor before creating any directory. This
// also handles the canonical verbatim drive prefix used by Windows.
pub(super) fn write(root: &Path, output: &Path, prepared: &Prepared) -> Result<()> {
    let absolute = std::path::absolute(output)?;
    ensure!(
        !absolute
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir)),
        "unsafe output path"
    );
    let mut parent = absolute.as_path();
    while !parent.try_exists()? {
        parent = parent.parent().context("no output parent")?;
    }
    let dir = parent.canonicalize()?.join(absolute.strip_prefix(parent)?);
    ensure!(
        dir.starts_with(root) && dir != root,
        "output_dir must stay within project_root"
    );
    ensure!(
        !dir.try_exists()? || dir.read_dir()?.next().is_none(),
        "output_dir is not empty; use a new immutable bundle directory"
    );
    fs::create_dir_all(&dir)?;
    ensure!(
        dir.canonicalize()?.starts_with(root),
        "unsafe output directory"
    );
    let stage = tempfile::Builder::new()
        .prefix("journal-")
        .tempdir_in(&dir)?;
    for (name, bytes) in &prepared.files {
        ensure!(safe_name(name), "unsafe output name");
        crate::save(&stage.path().join(name), bytes)?;
    }
    let mut outputs = stage
        .path()
        .read_dir()?
        .collect::<std::io::Result<Vec<_>>>()?;
    outputs.sort_by_key(|e| e.file_name() == "bundle_manifest.json");
    for file in outputs {
        let dest = dir.join(file.file_name());
        ensure!(!dest.try_exists()?, "output appeared during assembly");
        fs::rename(file.path(), dest)?;
    }
    Ok(())
}

pub(super) fn placeholders() -> Result<Regex> {
    let placeholders = Regex::new(
        r"\[(?:(?i:NEEDS USER DATA|AUTHOR CONFIRMATION REQUIRED)|[A-Z][A-Z0-9 /._-]{2,})[^\]]*\]|(?i:\bTODO\b)|\[\[|\]\]",
    )?;
    Ok(placeholders)
}
