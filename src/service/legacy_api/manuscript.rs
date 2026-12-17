use super::*;
use regex::Regex;
use std::{
    collections::HashSet,
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const HASHES: [&str; 3] = ["source_sha256", "pdf_sha256", "word_sha256"];
const MAX_TEX: u64 = 8 << 20;
struct Manuscript {
    paths: [PathBuf; 3],
    revisions: PathBuf,
    pdf: bool,
    word: bool,
}
struct Sections<'a> {
    preamble: &'a str,
    ending: &'a str,
    front: &'a str,
    items: Vec<Value>,
}

fn parse(text: &str) -> Result<Sections<'_>> {
    let begin = Regex::new(r"\\begin\s*\{document\}")?
        .find(text)
        .context("missing document start")?
        .end();
    let end = Regex::new(r"\\end\s*\{document\}")?
        .find_iter(text)
        .last()
        .context("missing document end")?
        .start();
    ensure!(begin < end, "invalid document");
    let body = &text[begin..end];
    let re = Regex::new(r"(?m)^[ \t]*\\section(\*?)\s*\{([^{}\r\n]+)\}")?;
    let parts = re.captures_iter(body).collect::<Vec<_>>();
    let mut items = Vec::new();
    let mut front = "";
    if parts.is_empty() {
        items.push(json!({"section_id":"section-1","title":"正文","body":body.trim()}));
    } else {
        front = body[..parts[0].get(0).context("section")?.start()].trim();
        for (i, cap) in parts.iter().enumerate() {
            let start = cap.get(0).context("section")?.end();
            let stop = parts
                .get(i + 1)
                .and_then(|c| c.get(0))
                .map_or(body.len(), |m| m.start());
            items.push(json!({"section_id":format!("section-{}",i+1),"title":cap[2].trim(),"body":body[start..stop].trim(),"starred":&cap[1]=="*"}));
        }
    }
    Ok(Sections {
        preamble: &text[..begin],
        ending: &text[end..],
        front,
        items,
    })
}
fn render(parsed: &Sections<'_>, p: &Value) -> Result<Vec<u8>> {
    let front = p
        .get("front_matter")
        .map(|v| v.as_str().context("invalid front_matter"))
        .transpose()?
        .unwrap_or(parsed.front);
    ensure!(front.len() <= 250_000, "front matter too long");
    let sections = rows(p, "sections");
    ensure!(
        (1..=100).contains(&sections.len()),
        "expected 1..100 sections"
    );
    let mut seen = HashSet::new();
    let mut text = format!("{}\n\n{}\n\n", parsed.preamble.trim_end(), front.trim());
    for item in sections {
        let id = identifier(field(item, "section_id")?)?;
        ensure!(seen.insert(id), "duplicate section ID");
        let title = field(item, "title")?.trim();
        ensure!(
            title.chars().count() <= 500 && !title.contains(['{', '}', '\r', '\n']),
            "invalid section title"
        );
        let body = item["body"]
            .as_str()
            .context("expected section body")?
            .trim();
        ensure!(body.chars().count() <= 2_000_000, "section too long");
        let star = match item.get("starred") {
            Some(Value::Bool(true)) => "*",
            Some(Value::Bool(false)) | None => "",
            _ => bail!("starred must be boolean"),
        };
        text.push_str(&format!("\\section{star}{{{title}}}\n{body}\n\n"));
    }
    ensure!(
        !text.contains("\\end{document}"),
        "body must not end the document"
    );
    text.push_str(parsed.ending.trim_end());
    text.push('\n');
    ensure!(text.len() as u64 <= MAX_TEX, "manuscript too large");
    Ok(text.into_bytes())
}
fn tool(dir: &Path, name: &str, args: &[&str]) -> Result<()> {
    let mut child = Command::new(name)
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("install a local {name} for this output"))?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(
                status.success(),
                "{name} rebuild failed ({status}); verify the local toolchain and source"
            );
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(90) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("{name} timed out")
        }
        std::thread::sleep(Duration::from_millis(60));
    }
}
fn compile(j: &Job, m: &Manuscript, candidate: &[u8]) -> Result<Vec<(usize, Vec<u8>)>> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().canonicalize()?;
    fs::write(dir.join("main.tex"), candidate)?;
    let mut artifacts = Vec::new();
    if m.pdf {
        let engine = j.job["manuscript"]["pdf_engine"].as_str().unwrap_or("auto");
        ensure!(
            matches!(engine, "auto" | "tectonic"),
            "controlled builds require pdf_engine=auto or tectonic"
        );
        tool(
            &dir,
            "tectonic",
            &["--untrusted", "--only-cached", "main.tex"],
        )?;
        let bytes = read(&dir, &dir.join("main.pdf"), 128 << 20)?;
        ensure!(bytes.starts_with(b"%PDF-"), "invalid rebuilt PDF");
        artifacts.push((1, bytes));
    }
    if m.word {
        tool(
            &dir,
            "pandoc",
            &[
                "--sandbox",
                "-f",
                "latex",
                "-t",
                "docx",
                "main.tex",
                "-o",
                "main.docx",
            ],
        )?;
        let bytes = read(&dir, &dir.join("main.docx"), 128 << 20)?;
        let mut doc = zip::ZipArchive::new(std::io::Cursor::new(&bytes))?;
        ensure!(
            doc.by_name("word/document.xml").is_ok(),
            "invalid rebuilt DOCX"
        );
        artifacts.push((2, bytes));
    }
    Ok(artifacts)
}
impl Job {
    fn locations(&self) -> Result<Manuscript> {
        let config = &self.settings()?["values"];
        let m = &self.job["manuscript"];
        let resolve = |key: &str, default: PathBuf| -> Result<PathBuf> {
            match m[key].as_str() {
                Some(path) => scoped(&self.root, path),
                None => scoped(&self.root, default),
            }
        };
        let tex = match self.job["assembly"]["main_tex"].as_str() {
            Some(s) => scoped(&self.root, s)?,
            None => self.final_dir.join("main.tex"),
        };
        let word_name = if config["output_language"] == "zh" {
            "paper.zh.docx"
        } else {
            "paper.docx"
        };
        let paths = [
            resolve("source_file", tex)?,
            resolve("pdf_file", self.final_dir.join("paper.pdf"))?,
            resolve("word_file", self.final_dir.join(word_name))?,
        ];
        for (p, ext) in paths.iter().zip(["tex", "pdf", "docx"]) {
            ensure!(
                p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)),
                "invalid manuscript extension"
            );
        }
        Ok(Manuscript {
            paths,
            revisions: resolve("revision_dir", self.out.join("manuscript_revisions"))?,
            pdf: m["require_pdf"].as_bool().unwrap_or(true),
            word: m["require_word"]
                .as_bool()
                .unwrap_or(config["word_output"] != "none"),
        })
    }
    fn hashes(&self, m: &Manuscript) -> Result<Value> {
        let mut map = json!({});
        for (key, p) in HASHES.iter().zip(&m.paths) {
            map[*key] = self.sha(p)?;
        }
        Ok(map)
    }
    fn gates(&self, invalidated: u64) -> Result<Value> {
        let mut result = json!({});
        for (key, defaults) in [
            ("profile", "style_profile.md"),
            ("length", "artifact_check.md publication_surface_check.md"),
            (
                "visual",
                "visual_audit_manifest.json visual_readiness_check.md",
            ),
            (
                "five_dimension",
                "scientific_evidence_check.md visual_readiness_check.md citation_bank_check.md citation_quality_audit.md metadata_readiness_check.md latex_report.md publication_surface_check.md",
            ),
        ] {
            let mut receipts = Vec::new();
            let mut valid = true;
            let group = &self.job["manuscript"]["receipt_groups"][key];
            let paths = match group.as_array() {
                Some(paths) => paths
                    .iter()
                    .map(|v| scoped(&self.root, v.as_str().context("receipt path")?))
                    .collect::<Result<Vec<_>>>()?,
                None => defaults
                    .split_whitespace()
                    .map(|v| self.out.join(v))
                    .collect(),
            };
            for path in paths {
                let digest = self.sha(&path)?;
                let exists = digest.is_string();
                let mut fresh = false;
                if exists {
                    let meta = file(&self.root, &path)?.metadata()?;
                    fresh = meta.len() > 0
                        && meta.modified()?.duration_since(UNIX_EPOCH)?.as_nanos()
                            > invalidated as u128;
                }
                valid &= fresh;
                receipts.push(json!({"path":path,"exists":exists,"fresh":fresh,"sha256":digest}));
            }
            result[key] = json!({"status":if valid&&!receipts.is_empty(){"valid"}else{"invalidated"},"receipts":receipts});
        }
        Ok(result)
    }
    pub(super) fn manuscript(&self, t: &Value) -> Value {
        self.inspect(t).unwrap_or_else(|e|json!({"available":false,"reason":format!("{e:#}"),"editing_contract":"canonical-source-sections; PDF is preview-only"}))
    }
    fn inspect(&self, t: &Value) -> Result<Value> {
        ensure!(canonical(t), "not yet canonical_paper_ready");
        let m = self.locations()?;
        let source = read(&self.root, &m.paths[0], MAX_TEX)?;
        let sections = parse(std::str::from_utf8(&source)?)?;
        let hashes = self.hashes(&m)?;
        ensure!(hashes["source_sha256"] == hash(&source), "source changed");
        let mut revision = t["context"]["manuscript_revision"].clone();
        if !revision.is_object() {
            revision = json!({"revision_id":format!("baseline-{}",&hash(&source)[..12]),"status":"awaiting_confirmation","before_hashes":hashes,"current_hashes":hashes,"history":[]});
        }
        let gates = self.gates(revision["invalidated_at_ns"].as_u64().unwrap_or(0))?;
        let valid = gates
            .as_object()
            .is_some_and(|o| o.values().all(|v| v["status"] == "valid"));
        let pdf = hashes["pdf_sha256"].is_string();
        let word = hashes["word_sha256"].is_string();
        let since = revision["invalidated_at_ns"].as_u64().unwrap_or(0);
        let mut progress_fresh = since == 0;
        if since > 0 {
            for name in [
                "progress.json",
                "progress_check.json",
                "paper_progress.json",
            ] {
                let path = self.out.join(name);
                if path.try_exists()? {
                    let metadata = file(&self.root, &path)?.metadata()?;
                    progress_fresh =
                        metadata.modified()?.duration_since(UNIX_EPOCH)?.as_nanos() > since as u128;
                    break;
                }
            }
        }
        let can = valid
            && progress_fresh
            && (pdf || !m.pdf)
            && (word || !m.word)
            && workflow::ready(&self.progress(t)?)
            && revision["current_hashes"] == hashes
            && !rows(t, "issues").iter().any(|v| v["status"] == "open");
        let confirmed = can
            && revision["status"] == "confirmed"
            && revision["confirmed_hashes"] == hashes
            && revision["confirmation_source"] == "web_user"
            && revision["gate_receipts"] == gates;
        Ok(
            json!({"available":true,"editing_contract":"canonical-source-sections; PDF is preview-only",
            "source_file":m.paths[0],"pdf_file":m.paths[1],"word_file":m.paths[2],"front_matter":sections.front,"sections":sections.items,
            "products":{"pdf":{"required":m.pdf,"exists":pdf},"word":{"required":m.word,"exists":word}},"hashes":hashes,"revision":revision,
            "gates":gates,"gates_valid":valid,"progress_fresh":progress_fresh,"can_confirm":can,"confirmed_current":confirmed}),
        )
    }
    pub(super) fn revise(&self, t: &mut Value, op: &str, p: &Value) -> Result<()> {
        ensure!(
            !rows(t, "issues").iter().any(|i| i["status"] == "open"),
            "resolve issues first"
        );
        let current = self.inspect(t)?;
        let before = &current["hashes"];
        let m = self.locations()?;
        let restore = op == "restore_manuscript_revision";
        let id = format!(
            "{}-{}",
            if restore { "restore" } else { "revision" },
            uuid()
        );
        let dest = m.revisions.join(&id);
        ensure!(!dest.try_exists()?, "backup already exists");
        let backup = dest.join("before");
        let candidate = if restore {
            let old = identifier(field(p, "revision_id")?)?;
            let folder = scoped(&m.revisions, old)?;
            let receipt = self.json(&folder.join("rebuild-receipt.json"))?;
            let bytes = read(
                &self.root,
                &folder
                    .join("before")
                    .join(m.paths[0].strip_prefix(&self.root)?),
                MAX_TEX,
            )?;
            ensure!(
                receipt["revision_id"] == old
                    && receipt["before_hashes"]["source_sha256"] == hash(&bytes),
                "backup hash mismatch"
            );
            parse(std::str::from_utf8(&bytes)?)?;
            bytes
        } else {
            let bytes = read(&self.root, &m.paths[0], MAX_TEX)?;
            ensure!(
                p["base_source_sha256"] == before["source_sha256"]
                    && p["base_source_sha256"] == hash(&bytes),
                "base_source_sha256 mismatch"
            );
            render(&parse(std::str::from_utf8(&bytes)?)?, p)?
        };
        for (key, path) in HASHES.iter().zip(&m.paths) {
            if before[*key].is_string() {
                let data = read(&self.root, path, 128 << 20)?;
                ensure!(hash(&data) == before[*key], "file changed during backup");
                self.write(&backup.join(path.strip_prefix(&self.root)?), data)?;
            }
        }
        self.write(&dest.join("candidate/main.tex"), &candidate)?;
        let mut products = match compile(self, &m, &candidate) {
            Ok(v) => v,
            Err(e) => {
                self.save(&dest.join("rebuild-failure.json"),&json!({"revision_id":id,"status":"BLOCKED","before_hashes":before,"current_hashes":self.hashes(&m)?,"error":e.to_string()}))?;
                bail!(
                    "rebuild failed; original products retained. See {}: {e}",
                    dest.display()
                )
            }
        };
        ensure!(
            self.hashes(&m)? == *before,
            "products changed during rebuild"
        );
        products.push((0, candidate));
        let receipt_path = dest.join("rebuild-receipt.json");
        let apply = || -> Result<Value> {
            for (idx, data) in &products {
                self.write(&m.paths[*idx], data)?;
            }
            let after = self.hashes(&m)?;
            for (idx, data) in &products {
                ensure!(after[HASHES[*idx]] == hash(data), "promoted file mismatch");
            }
            self.save(&receipt_path,&json!({"contract":"paperspine5.manuscript-rebuild","version":"1.0","revision_id":id,"rebuilt_at":stamp(),
                "before_hashes":before,"after_hashes":after,"build":{"pdf":m.pdf,"word":m.word}}))?;
            Ok(after)
        };
        let after = match apply() {
            Ok(v) => v,
            Err(e) => {
                for (i, staged) in products.iter().rev() {
                    let path = &m.paths[*i];
                    if self.sha(path)? != hash(staged) {
                        continue;
                    }
                    if before[HASHES[*i]].is_string() {
                        let bytes = read(
                            &self.root,
                            &backup.join(path.strip_prefix(&self.root)?),
                            128 << 20,
                        )?;
                        ensure!(hash(&bytes) == before[HASHES[*i]], "backup altered");
                        self.write(path, bytes)?;
                    } else {
                        fs::remove_file(path)?;
                    }
                }
                return Err(e);
            }
        };
        let prior = &current["revision"];
        let mut history = rows(prior, "history").to_vec();
        history.push(json!({"revision_id":prior["revision_id"],"status":prior["status"],"current_hashes":before}));
        let ns = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos() as u64;
        t["context"]["manuscript_revision"] = json!({"revision_id":id,"restored_from":p["revision_id"],"status":"awaiting_gate_refresh",
            "current_hashes":after,"before_hashes":before,"invalidated_at":stamp(),"invalidated_at_ns":ns,
            "backup_directory":backup,"rebuild_receipt":receipt_path,"history":history});
        t["context"]["publication_cycle"]["latest"] = Value::Null;
        t["context"]["paper_progress"] = Value::Null;
        t["stage"] = json!("canonical_paper_ready");
        t["next_action"] = json!(
            "Refresh the four receipt groups and five readiness checks, then request confirmation."
        );
        event(
            t,
            "manuscript.receipts_invalidated",
            json!({"revision_id":id}),
        )
    }
    pub(super) fn confirm(&self, s: &Service, t: &mut Value, p: &Value) -> Result<Option<Value>> {
        let status = self.inspect(t)?;
        ensure!(
            status["revision"]["revision_id"] == p["revision_id"]
                && p["hashes"] == status["hashes"],
            "revision or hashes changed"
        );
        ensure!(
            status["can_confirm"] == true,
            "required products or fresh gate receipts missing"
        );
        if status["confirmed_current"] == true {
            return Ok(None);
        }
        if let Some(prompt) =
            self.approval(s, t, "confirm_manuscript_revision", p, &status["gates"])?
        {
            return Ok(Some(prompt));
        }
        let mut revision = status["revision"].clone();
        revision["status"] = json!("confirmed");
        revision["confirmed_hashes"] = status["hashes"].clone();
        revision["confirmed_at"] = json!(stamp());
        revision["confirmation_source"] = json!("web_user");
        revision["gate_receipts"] = status["gates"].clone();
        t["context"]["manuscript_revision"] = revision;
        t["next_action"] = json!("Build a local target bundle.");
        event(t, "manuscript.revision_confirmed", p.clone())?;
        Ok(None)
    }
}
