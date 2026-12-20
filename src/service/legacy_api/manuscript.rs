mod biber;
mod build;
mod project;
mod runtime;
use super::*;
use crate::tex_syntax as syntax;
use project::Project;
use regex::Regex;
pub(crate) use runtime::{read_runtime_pdf, render_runtime, verify_frozen};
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
    untitled: bool,
}

fn parse(text: &str) -> Result<Sections<'_>> {
    let clean = syntax::visible(text)?;
    let begin = Regex::new(r"\\begin\s*\{document\}")?
        .find(&clean)
        .context("missing document start")?
        .end();
    let end = Regex::new(r"\\end\s*\{document\}")?
        .find_iter(&clean)
        .last()
        .context("missing document end")?
        .start();
    ensure!(begin < end, "invalid document");
    let body = &text[begin..end];
    let re = Regex::new(r"(?m)^[ \t]*\\section(\*?)\s*\{([^{}\r\n]+)\}")?;
    let parts = re.captures_iter(&clean[begin..end]).collect::<Vec<_>>();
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
        untitled: parts.is_empty(),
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
        if parsed.untitled && sections.len() == 1 && title == "正文" && star.is_empty() {
            text.push_str(&format!("{body}\n\n"));
        } else {
            text.push_str(&format!("\\section{star}{{{title}}}\n{body}\n\n"));
        }
    }
    ensure!(
        !syntax::visible(&text)?.contains("\\end{document}"),
        "body must not end the document"
    );
    text.push_str(parsed.ending.trim_end());
    text.push('\n');
    ensure!(text.len() as u64 <= MAX_TEX, "manuscript too large");
    Ok(text.into_bytes())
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
    fn hashes(&self, m: &Manuscript, project: &Project) -> Result<Value> {
        let mut map = json!({"source_sha256":project.files[&project.main].digest});
        if project.files.len() > 1 {
            map["project_sha256"] = json!(project.digest);
        }
        for (key, p) in HASHES.iter().zip(&m.paths).skip(1) {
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
        let project = Project::load(self, &m)?;
        self.inspect_project(t, &m, &project)
    }
    fn inspect_project(&self, t: &Value, m: &Manuscript, project: &Project) -> Result<Value> {
        let sections = parse(std::str::from_utf8(project.source())?)?;
        let hashes = self.hashes(m, project)?;
        let mut revision = t["context"]["manuscript_revision"].clone();
        if !revision.is_object() {
            let digest = if project.files.len() > 1 {
                &project.digest
            } else {
                &project.files[&project.main].digest
            };
            revision = json!({"revision_id":format!("baseline-{}",&digest[..12]),"status":"awaiting_confirmation","before_hashes":hashes,"current_hashes":hashes,"history":[]});
        }
        // Before the first revision there is no persisted digest. Do not let a
        // changed chapter or figure inherit an earlier gate or product.
        let mut newest = 0;
        if project.files.len() > 1 {
            for name in project.files.keys() {
                let modified = file(&self.root, &self.root.join(name))?
                    .metadata()?
                    .modified()?;
                newest = newest.max(modified.duration_since(UNIX_EPOCH)?.as_nanos() as u64);
            }
        }
        let since = revision["invalidated_at_ns"]
            .as_u64()
            .unwrap_or(0)
            .max(newest);
        let gates = self.gates(since)?;
        let valid = gates
            .as_object()
            .is_some_and(|o| o.values().all(|v| v["status"] == "valid"));
        let pdf = hashes["pdf_sha256"].is_string();
        let word = hashes["word_sha256"].is_string();
        let fresh = |exists: bool, path: &Path| -> Result<bool> {
            if !exists || newest == 0 {
                return Ok(exists);
            }
            let modified = file(&self.root, path)?.metadata()?.modified()?;
            Ok(modified.duration_since(UNIX_EPOCH)?.as_nanos() >= newest as u128)
        };
        let pdf_current = fresh(pdf, &m.paths[1])?;
        let word_current = fresh(word, &m.paths[2])?;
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
            && (pdf_current || !m.pdf)
            && (word_current || !m.word)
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
            "source_file":m.paths[0],"pdf_file":m.paths[1],"word_file":m.paths[2],"front_matter":sections.front,"sections":sections.items,"project":project.status(),
            "products":{"pdf":{"required":m.pdf,"exists":pdf,"fresh":pdf_current},"word":{"required":m.word,"exists":word,"fresh":word_current}},"hashes":hashes,"revision":revision,
            "gates":gates,"gates_valid":valid,"progress_fresh":progress_fresh,"can_confirm":can,"confirmed_current":confirmed}),
        )
    }
    pub(super) fn revise(&self, t: &mut Value, op: &str, p: &Value) -> Result<()> {
        ensure!(
            !rows(t, "issues").iter().any(|i| i["status"] == "open"),
            "resolve issues first"
        );
        ensure!(canonical(t), "not yet canonical_paper_ready");
        let m = self.locations()?;
        let project = Project::load(self, &m)?;
        let current = self.inspect_project(t, &m, &project)?;
        let before = &current["hashes"];
        let restore = op == "restore_manuscript_revision";
        let id = format!(
            "{}-{}",
            if restore { "restore" } else { "revision" },
            uuid()
        );
        let dest = m.revisions.join(&id);
        ensure!(!dest.try_exists()?, "backup already exists");
        let backup = dest.join("before");
        if restore && project.files.len() > 1 {
            ensure!(
                current["revision"]["current_hashes"] == *before
                    || p["base_project_sha256"] == project.digest,
                "project changed since last revision"
            );
        }
        let candidate = project.candidate(self, &m, p, restore)?;
        project.save(self, &backup)?;
        for (key, path) in HASHES.iter().zip(&m.paths).skip(1) {
            if before[*key].is_string() {
                let data = read(&self.root, path, 128 << 20)?;
                ensure!(hash(&data) == before[*key], "file changed during backup");
                self.write(&backup.join(path.strip_prefix(&self.root)?), data)?;
            }
        }
        let staged = dest.join("candidate");
        if candidate.files.len() == 1 {
            self.write(&staged.join("main.tex"), candidate.source())?;
        } else {
            candidate.save(self, &staged)?;
        }
        let mut biber = Value::Null;
        let products = match candidate.compile(self, &m, &dest, &mut biber) {
            Ok(v) => v,
            Err(e) => {
                self.save(&dest.join("rebuild-failure.json"),&json!({"revision_id":id,"status":"BLOCKED",
                    "before_hashes":before,"current_hashes":self.hashes(&m,&Project::load(self,&m)?)?,
                    "candidate_project":candidate.manifest(),"error":e.to_string()}))?;
                bail!(
                    "rebuild failed; original products retained. See {}: {e}",
                    dest.display()
                )
            }
        };
        ensure!(
            self.hashes(&m, &Project::load(self, &m)?)? == *before,
            "project or products changed during rebuild"
        );
        let mut changes = Vec::new();
        for (name, entry) in &candidate.files {
            let prev = &project.files[name];
            if entry.digest != prev.digest {
                changes.push((
                    self.root.join(name),
                    entry.bytes.as_ref(),
                    Some(prev.digest.as_str()),
                ));
            }
        }
        for (idx, data) in &products {
            changes.push((
                m.paths[*idx].clone(),
                data.as_slice(),
                before[HASHES[*idx]].as_str(),
            ));
        }
        let receipt_path = dest.join("rebuild-receipt.json");
        let mut promoted = 0;
        let mut apply = || -> Result<Value> {
            for (path, data, old) in &changes {
                ensure!(
                    self.sha(path)?.as_str() == *old,
                    "file changed during promotion"
                );
                self.write(path, data)?;
                promoted += 1;
            }
            let actual = Project::load(self, &m)?;
            ensure!(
                actual.digest == candidate.digest,
                "promoted project mismatch"
            );
            let after = self.hashes(&m, &actual)?;
            for (idx, data) in &products {
                ensure!(after[HASHES[*idx]] == hash(data), "promoted file mismatch");
            }
            self.save(&receipt_path,&json!({"contract":"lumathesis5.manuscript-rebuild","version":"1.0","revision_id":id,"rebuilt_at":stamp(),
                "before_hashes":before,"after_hashes":after,"before_project":project.manifest(),"after_project":candidate.manifest(),
                "build":{"biber":biber,"pdf":m.pdf,"word":m.word,"pdf_engine":m.pdf.then_some("tectonic"),"word_engine":m.word.then_some("pandoc")}}))?;
            Ok(after)
        };
        let after = match apply() {
            Ok(v) => v,
            Err(e) => {
                for (path, staged, old) in changes[..promoted].iter().rev() {
                    if self.sha(path)? != hash(staged) {
                        continue;
                    }
                    if let Some(digest) = old {
                        let bytes = read(
                            &self.root,
                            &backup.join(path.strip_prefix(&self.root)?),
                            128 << 20,
                        )?;
                        ensure!(hash(&bytes) == *digest, "backup altered");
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
