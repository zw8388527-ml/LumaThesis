use super::*;

pub(super) struct Output {
    path: String,
    pub(super) sha: String,
    size: u64,
}
impl Output {
    fn new(path: String, source: &Value) -> Result<Self> {
        let sha = field(source, "sha256")?.to_ascii_lowercase();
        ensure!(
            sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid SHA-256"
        );
        let size = source["size_bytes"]
            .as_u64()
            .context("invalid size_bytes")?;
        ensure!(size <= 128 << 20, "artifact exceeds 128 MiB");
        Ok(Self { path, sha, size })
    }
    pub(super) fn read(&self, root: &Path) -> Result<Vec<u8>> {
        let mut data = vec![];
        files::open(root, &self.path)?
            .take(self.size + 1)
            .read_to_end(&mut data)?;
        ensure!(
            data.len() as u64 == self.size && hash(&data) == self.sha,
            "artifact hash or size mismatch"
        );
        Ok(data)
    }
}

// Only the suffix inside the exact registered run is portable. Absolute paths
// in old Windows registries never grant access to the local filesystem.
fn normalized(s: &str) -> String {
    let path = s.replace('\\', "/");
    path.trim_start_matches("//?/")
        .trim_end_matches('/')
        .to_owned()
}
struct Run<'a> {
    root: &'a Path,
    id: &'a str,
    prefix: String,
    recorded: String,
    revision: u64,
    build: Option<&'a str>,
}
impl<'a> Run<'a> {
    fn new(root: &'a Path, k: &'a Value) -> Result<Self> {
        let id = field(k, "task_id")?;
        let run = identifier(field(k, "active_run_id")?)?;
        let prefix = format!("tasks/{id}/runs/{run}");
        let recorded = normalized(field(k, "run_root")?);
        let workspace = normalized(field(k, "workspace_root")?);
        ensure!(
            workspace.ends_with(&format!("/tasks/{id}"))
                && recorded == format!("{workspace}/runs/{run}"),
            "invalid legacy task path"
        );
        Ok(Self {
            root,
            id,
            prefix,
            recorded,
            revision: k["revision"].as_u64().context("invalid revision")?,
            build: k["product_manifest"]["build_id"].as_str(),
        })
    }
    fn input(&self, source: &Value) -> Result<Output> {
        let path = field(source, "path")?.replace('\\', "/");
        let path = path.strip_prefix("//?/").unwrap_or(&path);
        let rel = path
            .strip_prefix(&format!("{}/", self.recorded))
            .unwrap_or(path);
        // files::open enforces relative paths, rejects links, junctions, drive
        // names, empty components, traversal and non-regular objects.
        Output::new(format!("{}/{rel}", self.prefix), source)
    }
    fn document(&self, source: &Value) -> Result<Value> {
        let input = self.input(source)?;
        ensure!(input.size <= 8 << 20, "legacy descriptor exceeds 8 MiB");
        let data = input.read(self.root)?;
        let v: Value = serde_json::from_slice(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&data))?;
        ensure!(v.is_object(), "invalid legacy descriptor");
        Ok(v)
    }
    fn receipt(&self, row: &Value, p: Option<&Value>) -> Result<(Output, Value)> {
        let r = &row["receipt"];
        let subject = &r["subject"];
        let id = identifier(field(row, "artifact_id")?)?;
        let rev = row["subject_revision"]
            .as_u64()
            .context("invalid receipt revision")?;
        let raw_type = field(row, "artifact_type")?;
        let kind = raw_type
            .strip_prefix("paper.")
            .context("expected a public artifact")?
            .replace('-', "_");
        ensure!(
            r["contract"] == "paperspine5.artifact-receipt"
                && r["schema_version"] == "1.0"
                && r["receipt_id"] == row["receipt_id"]
                && r["artifact_id"] == id
                && r["artifact_type"] == raw_type
                && subject["task_id"] == self.id
                && rev <= self.revision
                && (subject["revision_id"] == rev
                    || subject["revision_id"]
                        .as_str()
                        .and_then(|s| s.parse::<u64>().ok())
                        == Some(rev))
                && r["path"] == row["path"]
                && r["sha256"] == row["sha256"],
            "artifact receipt identity mismatch"
        );
        ensure!(
            r["authority"]["kind"].is_string()
                && r["authority"]["producer_id"].is_string()
                && subject["input_hashes"]
                    .as_object()
                    .is_some_and(|m| !m.is_empty()
                        && m.values().all(|h| h.as_str().is_some_and(
                            |s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
                        ))),
            "invalid receipt provenance"
        );
        if let Some(build) = self.build {
            ensure!(
                r["metadata"]["product_build_id"] == build,
                "artifact from a different product build"
            );
        }
        if let Some(p) = p {
            ensure!(
                p["artifact_id"] == id && p["sha256"] == r["sha256"] && p["artifact_type"] == kind,
                "projection and receipt differ"
            );
        }
        let input = self.input(r)?;
        let mut info = self.describe(&input, id, &kind, r["metadata"]["filename"].as_str())?;
        let historical = p.is_none_or(|x| x["stale"] == true)
            || kind == "delivery_package"
            || rev != self.revision;
        info["historical"] = json!(historical);
        info["stale"] = json!(historical);
        info["freshness"] = json!(if historical { "historical" } else { "fresh" });
        info["receipt_id"] = row["receipt_id"].clone();
        info["subject_revision"] = json!(rev);
        info["created_at"] = row["recorded_at"].clone();
        if let Some(p) = p {
            for key in [
                "stage",
                "document_id",
                "package_scope",
                "producer_id",
                "supersedes_artifact_ids",
            ] {
                if let Some(value) = p.get(key) {
                    info[key] = history::clean(value);
                }
            }
        }
        Ok((input, info))
    }
    fn describe(&self, input: &Output, id: &str, kind: &str, name: Option<&str>) -> Result<Value> {
        let data = input.read(self.root)?;
        let media = files::media(&data, kind)?;
        let fallback = input.path.rsplit('/').next().context("missing file name")?;
        let filename = name
            .filter(|s| {
                !s.is_empty() && !s.contains(['/', '\\', ':']) && !s.chars().any(char::is_control)
            })
            .unwrap_or(fallback);
        Ok(
            json!({"artifact_id":id,"artifact_type":kind,"source":"legacy_sqlite","sha256":input.sha,
            "size":input.size,"size_bytes":input.size,"file_name":filename,"filename":filename,"bytes_verified":true,
            "media_type":media,"historical":true,"stale":true,"freshness":"historical"}),
        )
    }
    fn legacy_output(&self, pointer: &Value, key: &str, kind: &str) -> Result<(Output, Value)> {
        let doc = self.document(pointer)?;
        ensure!(
            matches!(
                doc["contract"].as_str(),
                Some("paperspine5.local-file-byte-evidence" | "paperspine5.local-package-archive")
            ),
            "invalid historical file descriptor"
        );
        let input = self.input(&doc)?;
        let info = self.describe(&input, &format!("legacy:{key}"), kind, None)?;
        Ok((input, info))
    }
}
fn accept<T>(
    result: Result<T>,
    label: &str,
    skip: bool,
    errors: &mut Vec<String>,
) -> Result<Option<T>> {
    match result {
        Ok(v) => Ok(Some(v)),
        Err(_) if skip => {
            errors.push(label.to_string());
            Ok(None)
        }
        Err(e) => Err(e).with_context(|| format!("unverified output {label}")),
    }
}
pub(super) fn collect(
    src: &Sources,
    k: &Value,
    proj: &Value,
    t: &mut Value,
    skip: bool,
    errors: &mut Vec<String>,
) -> Result<Vec<Output>> {
    let run = Run::new(&src.root, k)?;
    let mut files = vec![];
    let mut expected = BTreeMap::new();
    for a in rows(proj, "artifacts") {
        let id = identifier(field(a, "artifact_id")?)?;
        ensure!(
            expected.insert(id, a).is_none(),
            "duplicate projected artifact"
        );
    }
    let mut receipts = BTreeMap::new();
    for row in rows(k, "receipts").iter().rev() {
        if field(row, "artifact_type")?.starts_with("paper.") {
            let id = identifier(field(row, "artifact_id")?)?;
            if expected
                .get(id)
                .is_none_or(|a| a["sha256"] == row["sha256"])
            {
                receipts.entry(id).or_insert(row);
            }
        }
    }
    let ids = expected
        .keys()
        .chain(receipts.keys())
        .copied()
        .collect::<BTreeSet<_>>();
    for id in &ids {
        let result = receipts
            .get(id)
            .context("missing product receipt")
            .and_then(|r| run.receipt(r, expected.get(id).copied()));
        if let Some((input, info)) = accept(result, id, skip, errors)? {
            records(t, "artifacts")?.push(info);
            files.push(input);
        }
    }
    let runner = &k["state"]["runner"];
    for (key, kind) in [
        ("manuscript_pdf", "pdf"),
        ("manuscript_word", "docx"),
        ("manuscript_source", "manuscript_source"),
        ("bundle_archive", "delivery_package"),
    ] {
        let Some(ptr) = runner["academic_base_artifacts"]
            .get(key)
            .filter(|v| !v.is_null())
        else {
            continue;
        };
        let id = format!("legacy:{key}");
        ensure!(!ids.contains(id.as_str()), "duplicate historical artifact");
        if let Some((input, info)) = accept(run.legacy_output(ptr, key, kind), &id, skip, errors)? {
            records(t, "artifacts")?.push(info);
            files.push(input);
        }
    }
    if let Some(ptr) = runner["academic_artifacts"]
        .get("contribution_boundary_decision")
        .filter(|v| !v.is_null())
        && let Some(doc) = accept(
            run.document(ptr),
            "contribution_boundary_decision",
            skip,
            errors,
        )?
    {
        let mut d = history::keep(
            &doc,
            &["accepted", "confirmed_at", "candidates", "decisions"],
        );
        d["decision_id"] = json!("legacy:contribution_boundary_decision");
        d["decision_type"] = json!("contribution");
        d["prompt"] = json!("旧版贡献边界选择");
        d["allowed_decisions"] = json!([]);
        d["historical"] = json!(true);
        d["status"] = json!("historical");
        records(t, "decisions")?.push(d);
    }
    if t["configuration"].as_object().is_some_and(|m| m.is_empty())
        && let Some(ptr) = runner.get("run_contract").filter(|v| !v.is_null())
        && let Some(doc) = accept(run.document(ptr), "run_contract", skip, errors)?
    {
        t["configuration"] = history::configuration(&doc["configuration"])?;
    }
    Ok(files)
}
