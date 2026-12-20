//! Read-only material grants, immutable SQLite objects and bounded delivery checks.
use super::*;
use std::{collections::HashSet, io::Cursor};
const MAX: u64 = 128 << 20;

fn plain(m: &fs::Metadata) -> Result<()> {
    ensure!(!m.is_symlink(), "links are not supported");
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            m.file_attributes() & 0x400 == 0,
            "reparse points are not supported"
        );
    }
    Ok(())
}
pub(super) fn directory(path: &Path) -> Result<()> {
    match fs::create_dir(path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    let meta = path.symlink_metadata()?;
    plain(&meta)?;
    ensure!(meta.is_dir(), "expected directory");
    Ok(())
}
fn reserved(part: &str) -> bool {
    let base = part
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    matches!(
        base.as_str(),
        "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
    ) || base
        .strip_prefix("LPT")
        .or_else(|| base.strip_prefix("COM"))
        .is_some_and(|n| {
            matches!(
                n,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
}
pub(crate) fn relative_path(s: &str) -> Result<()> {
    ensure!(
        !s.contains(['\\', ':'])
            && !s.chars().any(char::is_control)
            && s.split('/').all(|x| !x.is_empty()
                && x != "."
                && x != ".."
                && !x.ends_with([' ', '.'])
                && !reserved(x)),
        "unsafe path"
    );
    Ok(())
}
pub(crate) fn open(root: &Path, relative: &str) -> Result<fs::File> {
    relative_path(relative)?;
    plain(&root.symlink_metadata()?)?;
    let mut path = root.to_owned();
    for part in relative.split('/') {
        path.push(part);
        plain(&path.symlink_metadata()?)?;
    }
    ensure!(
        path.is_file() && path.canonicalize()?.starts_with(root.canonicalize()?),
        "unsafe source"
    );
    let file = fs::File::open(&path)?;
    let m = file.metadata()?;
    ensure!(
        m.is_file() && m.len() <= MAX,
        "source must be a file of at most 128 MiB"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let current = path.symlink_metadata()?;
        ensure!(
            m.nlink() == 1 && m.ino() == current.ino() && m.dev() == current.dev(),
            "hard link or source changed"
        );
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
        };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: file owns this live handle and info is writable throughout the call.
        let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) };
        ensure!(
            ok != 0 && info.nNumberOfLinks == 1 && info.dwFileAttributes & 0x400 == 0,
            "hard link or invalid handle"
        );
    }
    Ok(file)
}
pub(super) fn grants(profile: &Path, t: &mut Value, p: &Value) -> Result<()> {
    let mut active = if p["replace"] == true {
        Vec::new()
    } else {
        rows(t, "material_grants").to_vec()
    };
    let mut seen = HashSet::new();
    for g in rows(p, "grants") {
        let id = identifier(field(g, "grant_id")?)?;
        ensure!(
            seen.insert(id) && g["scope"] == "read_only",
            "invalid grant"
        );
        let input = Path::new(field(g, "uri")?);
        ensure!(
            input.is_absolute() && input.is_dir(),
            "expected absolute materials directory"
        );
        plain(&input.symlink_metadata()?)?;
        let path = input.canonicalize()?;
        ensure!(
            !path.starts_with(profile) && !profile.starts_with(&path),
            "materials must be separate from the profile"
        );
        let mut grant = g.clone();
        grant["uri"] = json!(path);
        if let Some(old) = rows(t, "material_grants")
            .iter()
            .find(|a| a["grant_id"] == id)
        {
            ensure!(grant["uri"] == old["uri"], "cannot redirect grant_id");
            if grant.get("include_paths").is_none() && old.get("include_paths").is_some() {
                grant["include_paths"] = old["include_paths"].clone();
            }
        }
        for s in rows(&grant, "include_paths") {
            open(&path, s.as_str().context("expected path")?)?;
        }
        active.retain(|a| a["grant_id"] != id);
        active.push(grant);
    }
    t["material_grants"] = json!(active);
    Ok(())
}
pub(super) fn read(t: &Value, src: &Value) -> Result<Vec<u8>> {
    let rel = field(src, "relative_path")?;
    let root = if let Some(id) = src.get("grant_id") {
        let grant = rows(t, "material_grants")
            .iter()
            .find(|g| &g["grant_id"] == id)
            .context("invalid grant_id")?;
        ensure!(
            grant.get("include_paths").is_none()
                || rows(grant, "include_paths").iter().any(|v| v == rel),
            "outside selected material files"
        );
        field(grant, "uri")?
    } else {
        ensure!(
            rel.starts_with("paper/")
                || rel.starts_with("runner/.staging/figure-candidates/")
                || rel.starts_with("runner/.staging/figure-final-mappings/"),
            "use paper/ for this task"
        );
        field(t, "workspace_root")?
    };
    let f = open(Path::new(root), rel)?;
    let expected = f.metadata()?.len();
    let mut data = Vec::new();
    f.take(MAX + 1).read_to_end(&mut data)?;
    ensure!(
        data.len() as u64 == expected && expected > 0,
        "empty or changed file"
    );
    Ok(data)
}
pub(super) fn artifact<'a>(t: &'a Value, id: &Value) -> Result<&'a Value> {
    rows(t, "artifacts")
        .iter()
        .find(|a| &a["artifact_id"] == id && a["stale"] != true)
        .context("not_found: missing or stale artifact")
}
pub(super) fn verified(db: &Connection, t: &Value, a: &Value) -> Result<Vec<u8>> {
    let data: Vec<u8> = db.query_row(
        "SELECT bytes FROM objects WHERE task=?1 AND hash=?2",
        params![field(t, "task_id")?, field(a, "sha256")?],
        |r| r.get(0),
    )?;
    ensure!(
        hash(&data) == a["sha256"] && a["size"] == data.len(),
        "registered bytes changed"
    );
    Ok(data)
}
pub(super) fn media(data: &[u8], kind: &str) -> Result<&'static str> {
    let typ = if data.starts_with(b"%PDF-") {
        "application/pdf"
    } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if data.starts_with(b"\xff\xd8\xff") {
        "image/jpeg"
    } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        "image/webp"
    } else if data.starts_with(b"PK\x03\x04") {
        let z = zip::ZipArchive::new(Cursor::new(data))?;
        if z.index_for_name("word/document.xml").is_some()
            && z.index_for_name("[Content_Types].xml").is_some()
        {
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
        } else {
            "application/zip"
        }
    } else if let Ok(s) = std::str::from_utf8(data) {
        if s.contains("<svg")
            && roxmltree::Document::parse(s)
                .is_ok_and(|d| d.root_element().tag_name().name() == "svg")
        {
            "image/svg+xml"
        } else if kind == "tex" {
            "application/x-tex"
        } else {
            "text/plain"
        }
    } else {
        "application/octet-stream"
    };
    ensure!(
        match kind {
            "pdf" => typ == "application/pdf",
            "docx" => typ.starts_with("application/vnd."),
            "figure" => typ.starts_with("image/") || typ == "application/pdf",
            "delivery_package" => typ == "application/zip",
            "tex" => typ == "application/x-tex",
            "bibliography" => typ == "text/plain",
            _ => true,
        },
        "file type mismatch: {kind}"
    );
    Ok(typ)
}
pub(super) fn publish(db: &Connection, t: &mut Value, p: &Value) -> Result<()> {
    let (data, filename) = if let Some(src) = p.get("source") {
        let name = field(src, "relative_path")?
            .rsplit('/')
            .next()
            .context("invalid filename")?;
        (read(t, src)?, name)
    } else {
        let existing = rows(t, "artifacts")
            .iter()
            .find(|a| a["sha256"] == p["sha256"] && a["stale"] != true)
            .context("source is required for unregistered bytes")?;
        (verified(db, t, existing)?, field(existing, "file_name")?)
    };
    let name = filename.to_owned();
    store_data(db, t, p, data, &name)
}
pub(super) fn store_data(
    db: &Connection,
    t: &mut Value,
    p: &Value,
    data: Vec<u8>,
    filename: &str,
) -> Result<()> {
    ensure!(
        !data.is_empty() && data.len() <= MAX as usize,
        "invalid artifact size"
    );
    let id = identifier(field(p, "artifact_id")?)?;
    let kind = field(p, "artifact_type")?;
    ensure!(
        p.get("package_scope").is_none() || kind == "delivery_package",
        "invalid package_scope"
    );
    ensure!(
        !rows(t, "artifacts").iter().any(|a| a["artifact_id"] == id),
        "duplicate artifact_id"
    );
    let digest = hash(&data);
    let typ = media(&data, kind)?;
    ensure!(
        p.get("sha256").is_none_or(|s| s == &digest)
            && p.get("media_type").is_none_or(|s| s == typ),
        "hash or media type mismatch"
    );
    if kind == "delivery_package" {
        archive(&data, &[])?;
    }
    let mut item = p.clone();
    item["file_name"] = json!(filename);
    item["sha256"] = json!(digest);
    item["media_type"] = json!(typ);
    item["size"] = json!(data.len());
    item["size_bytes"] = item["size"].clone();
    item["created_at"] = json!(stamp());
    let sup = rows(p, "supersedes_artifact_ids");
    for aid in sup {
        ensure!(
            artifact(t, aid)?["artifact_type"] == kind,
            "cannot supersede a different type"
        );
    }
    for old in records(t, "artifacts")? {
        if sup.contains(&old["artifact_id"])
            || (old["artifact_type"] == kind
                && matches!(
                    kind,
                    "pdf" | "docx" | "tex" | "delivery_package" | "manuscript_source"
                )
                && old["document_id"].as_str().unwrap_or("main")
                    == p["document_id"].as_str().unwrap_or("main"))
        {
            old["stale"] = json!(true);
            old["historical"] = json!(true);
        }
    }
    db.execute(
        "INSERT OR IGNORE INTO objects VALUES(?1,?2,?3)",
        params![field(t, "task_id")?, digest, data],
    )?;
    records(t, "artifacts")?.push(item);
    t["stage"] = p["stage"].clone();
    Ok(())
}

fn archive(data: &[u8], required: &[&Value]) -> Result<Value> {
    let mut zip = zip::ZipArchive::new(Cursor::new(data))?;
    ensure!(
        !zip.is_empty() && zip.len() <= 4096,
        "invalid ZIP member count"
    );
    let mut names = HashSet::new();
    let mut hashes = HashSet::new();
    let mut nested = Vec::new();
    let mut expanded = 0u64;
    for i in 0..zip.len() {
        let mut member = zip.by_index(i)?;
        let name = member.name().trim_end_matches('/').to_owned();
        relative_path(&name)?;
        ensure!(
            names.insert(name.to_lowercase())
                && member.enclosed_name().is_some()
                && !member.is_symlink()
                && !member.encrypted(),
            "unsafe or duplicate ZIP member"
        );
        if member.is_dir() {
            continue;
        }
        ensure!(
            member.is_file() && member.size() <= MAX && member.size() + expanded <= 512 << 20,
            "excessive ZIP expansion"
        );
        let mut digest = Sha256::new();
        let mut header = [0u8; 4];
        let n = member.read(&mut header)?;
        digest.update(&header[..n]);
        let remaining = member.size().saturating_sub(n as u64) + 1;
        let count = n as u64 + io::copy(&mut member.by_ref().take(remaining), &mut digest)?;
        ensure!(count == member.size(), "invalid archive size");
        expanded += count;
        let ext = name.rsplit('.').next().unwrap_or_default().to_lowercase();
        if matches!(&*ext, "zip" | "tar" | "gz" | "rar" | "7z")
            || (&header == b"PK\x03\x04" && !matches!(&*ext, "docx" | "xlsx" | "pptx"))
        {
            nested.push(name);
        } else {
            hashes.insert(format!("{:x}", digest.finalize()));
        }
    }
    ensure!(expanded > 0, "empty ZIP");
    let (mut matched, mut missing) = (Vec::new(), Vec::new());
    for a in required {
        if hashes.contains(field(a, "sha256")?) {
            matched.push(&a["artifact_id"]);
        } else {
            missing.push(&a["artifact_id"]);
        }
    }
    Ok(
        json!({"member_count":zip.len(),"expanded_size_bytes":expanded,"nested_archives":nested,"matched_artifact_ids":matched,"missing_artifact_ids":missing}),
    )
}
fn inputs(t: &Value, formats: &Value) -> Result<Value> {
    let formats = formats.as_array().context("required_formats required")?;
    ensure!(!formats.is_empty(), "no required formats");
    let current = rows(t, "artifacts")
        .iter()
        .filter(|a| a["stale"] != true)
        .collect::<Vec<_>>();
    let mut missing = Vec::new();
    let mut required = Vec::new();
    for f in formats {
        let kind = match f.as_str() {
            Some("figures") => "figure",
            Some(k @ ("pdf" | "docx" | "tex" | "bibliography")) => k,
            _ => bail!("unknown required format"),
        };
        let found = current
            .iter()
            .filter(|a| a["artifact_type"] == kind)
            .copied()
            .collect::<Vec<_>>();
        if found.is_empty() {
            missing.push(f);
        }
        required.extend(found);
    }
    let mut unreviewed = Vec::new();
    let mut num = 0;
    for a in &current {
        if !matches!(
            a["artifact_type"].as_str(),
            Some("pdf" | "docx" | "tex" | "figure" | "bibliography")
        ) {
            continue;
        }
        num += 1;
        let id = field(a, "artifact_id")?;
        let last = rows(t, "reviews").iter().rev().find(|r| {
            r["stale"] != true
                && r["reviewed_hashes"][id] == a["sha256"]
                && r.get("report_artifact_id").is_none_or(|rid| {
                    artifact(t, rid).is_ok_and(|report| report["sha256"] == r["report_sha256"])
                })
        });
        if last.is_none_or(|r| r["decision"] == "block") {
            unreviewed.push(*a);
        }
    }
    let pending = rows(t, "decisions")
        .iter()
        .filter(|d| d["status"] == "pending")
        .map(|d| &d["decision_id"])
        .collect::<Vec<_>>();
    let findings = rows(t, "findings")
        .iter()
        .filter(|f| f["status"] == "open")
        .collect::<Vec<_>>();
    Ok(
        json!({"task_id":t["task_id"],"task_version":t["task_version"],"required_formats":formats,"required_artifacts":required,
        "review":{"outputs_present":num>0,"coverage_complete":num>0&&unreviewed.is_empty(),"unreviewed_current_artifacts":unreviewed},
        "pending":{"publish_formats":missing,"publish_candidate":true,"review_artifact_ids":unreviewed.iter().map(|a|&a["artifact_id"]).collect::<Vec<_>>()},
        "pending_decision_ids":pending,"open_findings":findings}),
    )
}
pub(super) fn check(db: &Connection, t: &Value, req: &Value) -> Result<Value> {
    let mut result = inputs(t, &req["required_formats"])?;
    let path = field(req, "package_path")?;
    let data = read(t, &json!({"relative_path":path}))?;
    let digest = hash(&data);
    let published = rows(t, "artifacts")
        .iter()
        .filter(|a| {
            a["stale"] != true && a["artifact_type"] == "delivery_package" && a["sha256"] == digest
        })
        .map(|a| &a["artifact_id"])
        .collect::<Vec<_>>();
    let mut issues = vec![];
    let info = match archive(
        &data,
        &rows(&result, "required_artifacts")
            .iter()
            .collect::<Vec<_>>(),
    ) {
        Ok(info) => {
            if !rows(&info, "missing_artifact_ids").is_empty() {
                issues
                    .push(json!({"code":"validation_failed","message":"missing published bytes"}));
            }
            info
        }
        Err(e) => {
            issues.push(json!({"code":"validation_failed","message":e.to_string()}));
            Value::Null
        }
    };
    let invalid = rows(t, "artifacts")
        .iter()
        .filter(|a| a["stale"] != true && verified(db, t, a).is_err())
        .collect::<Vec<_>>();
    let current = task(db, field(t, "task_id")?)?;
    result["pending"]["publish_candidate"] = json!(published.is_empty());
    merge(
        &mut result,
        &json!({"contract":"lumathesis.delivery-check","schema_version":"1.0","read_only":true,"readiness_evaluated":false,
        "observed_task_version":current["task_version"],"snapshot_changed":current["task_version"]!=t["task_version"],
        "candidate":{"relative_path":path,"max_size_bytes":MAX,"size_bytes":data.len(),"sha256":digest,"archive_checks_passed":issues.is_empty(),"issues":issues,"archive":info,"published_current_artifact_ids":published},
        "current_artifact_issues":invalid,"limitations":["A preflight check does not authorize delivery."]}),
    );
    Ok(result)
}
pub(super) fn prepare(db: &Connection, t: &mut Value, p: &Value) -> Result<()> {
    let inputs = inputs(t, &p["required_formats"])?;
    ensure!(
        rows(&inputs, "pending_decision_ids").is_empty(),
        "user choices pending"
    );
    ensure!(
        rows(&inputs, "open_findings").is_empty(),
        "unresolved findings"
    );
    ensure!(
        rows(&inputs["pending"], "publish_formats").is_empty(),
        "missing required formats"
    );
    ensure!(
        inputs["review"]["coverage_complete"] == true,
        "independent review required"
    );
    let mut package = None;
    for a in rows(t, "artifacts").iter().filter(|a| a["stale"] != true) {
        let data = verified(db, t, a)?;
        if a["artifact_type"] == "delivery_package" {
            package = Some((a["artifact_id"].clone(), data));
        }
    }
    let (id, data) = package.context("no current delivery package")?;
    let info = archive(
        &data,
        &rows(&inputs, "required_artifacts")
            .iter()
            .collect::<Vec<_>>(),
    )?;
    ensure!(
        rows(&info, "missing_artifact_ids").is_empty(),
        "ZIP missing required published bytes"
    );
    t["delivery"] = json!({"scope":p["scope"],"task_version":t["task_version"].as_u64().unwrap_or(0)+1,"package_artifact_id":id,"local_download_ready":true,"submission_ready":false,"archive":info});
    t["stage"] = json!("delivery");
    t["status"] = json!("delivery_ready");
    Ok(())
}
