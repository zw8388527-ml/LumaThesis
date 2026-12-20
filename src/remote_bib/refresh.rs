//! A refresh writes content-addressed snapshots and a receipt first.
//! The existing local .tex is the only mutable pointer to the active version.
use super::*;
mod rebuild;
use anyhow::bail;
use serde_json::Value;
use std::fs;

#[derive(clap::Args, Clone)]
pub struct Refresh {
    /// Original TeX containing the approved remote URLs.
    pub(crate) input: PathBuf,
    /// Sibling TeX previously created by biber-import.
    #[arg(long)]
    pub(crate) output: PathBuf,
    /// JSON map of exact authorized HTTPS URLs and SHA-256 digests.
    #[arg(long)]
    pub(crate) pins: PathBuf,
    /// Download each listed source, even if a snapshot is present.
    #[arg(long, conflicts_with = "restore")]
    pub allow_network: bool,
    /// Trust updated bibliographies from these exact URLs after structural checks.
    #[arg(long, requires = "allow_network")]
    pub follow_updates: bool,
    /// Allow GitHub commit-pinned .bib files through a trusted Fake-IP DNS network.
    #[arg(long, requires = "allow_network")]
    pub(crate) allow_github_fake_ip: bool,
    /// Build a verified pair of PDF and Word files for each revision.
    #[arg(long, requires = "allow_engine")]
    pub(crate) rebuild: bool,
    /// Authorize offline TeX execution on these trusted sources and updates.
    #[arg(long, requires = "rebuild")]
    pub(crate) allow_engine: bool,
    /// Additional trusted project file relative to the TeX directory. Repeatable.
    #[arg(long, requires = "rebuild")]
    pub(crate) include: Vec<String>,
    /// Reconstruct a previous imported revision by its output SHA-256, offline.
    #[arg(long)]
    pub restore: Option<String>,
}

pub struct Session {
    cfg: Refresh,
    dir: PathBuf,
    tex: String,
    pins: Pins,
    initial: Value,
    dependencies: BTreeMap<String, String>,
    lock: Option<fs::File>,
}

const RECORD_LIMIT: usize = 128 << 10;

fn receipt(path: &Path) -> Result<Value> {
    serde_json::from_slice(&read(path, RECORD_LIMIT)?).context("invalid Biber receipt")
}

fn recorded_pins(value: &Value) -> Result<Pins> {
    let mut result = Pins::new();
    for source in value["sources"].as_array().context("missing source list")? {
        let url = source["url"]
            .as_str()
            .context("expected bibliography URL")?;
        let hash = source["sha256"].as_str().context("missing source digest")?;
        ensure!(
            is_digest(hash)
                && source["file"] == filename(hash)
                && result.insert(url.to_string(), hash.to_string()).is_none(),
            "invalid or duplicate bibliography source"
        );
    }
    Ok(result)
}

fn sibling(p: &Path) -> Result<PathBuf> {
    Ok(parent(p)?.join(name(p)?))
}

impl Refresh {
    // Registration may run as an administrator. Never create a root-owned
    // lock in an author's manuscript directory during plan or installation.
    pub(crate) fn preflight(&self) -> Result<()> {
        self.open_session(false)?.fingerprint()?;
        Ok(())
    }

    pub fn session(&self) -> Result<Session> {
        self.open_session(true)
    }

    fn open_session(&self, exclusive: bool) -> Result<Session> {
        let mut cfg = self.clone();
        cfg.input = sibling(&self.input)?;
        cfg.output = sibling(&self.output)?;
        cfg.pins = sibling(&self.pins)?;
        let dir = parent(&cfg.input)?;
        ensure!(
            dir == parent(&cfg.output)?
                && [&cfg.input, &cfg.output]
                    .iter()
                    .all(|p| p.extension().is_some_and(|s| s.eq_ignore_ascii_case("tex")))
                && cfg.input != cfg.output,
            "refresh requires distinct sibling TeX files"
        );
        if let Some(rev) = &mut cfg.restore {
            ensure!(
                is_digest(rev) && !cfg.allow_network,
                "expected a prior output SHA-256, offline"
            );
            rev.make_ascii_lowercase();
        }
        let initial = receipt(&cfg.output.with_extension("biber.json"))
            .context("start with biber-import before refreshing")?;
        let pins = pins(&read(&cfg.pins, RECORD_LIMIT)?)?;
        let tex = String::from_utf8(read(&cfg.input, TEX_LIMIT)?)?;
        let initial_pins = recorded_pins(&initial)?;
        ensure!(
            initial_pins.keys().eq(pins.keys()),
            "approved URLs do not match original import"
        );
        ensure!(
            (initial["contract"] == IMPORT || initial["contract"] == prior_import())
                && initial["input"] == name(&cfg.input)?
                && initial["output"] == name(&cfg.output)?
                && initial["input_sha256"] == sha(tex.as_bytes())
                && initial["output_sha256"] == sha(localize(&tex, &initial_pins)?.as_bytes()),
            "original TeX or import receipt changed; import into a new output"
        );
        // Keep the lock for the entire watcher lifetime. OS releases it on exit.
        let lock = if exclusive {
            let lock_path = cfg.output.with_extension("biber.lock");
            let lock = match fs::File::create_new(&lock_path) {
                Ok(f) => f,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    files::open(&dir, name(&lock_path)?)?
                }
                Err(e) => return Err(e.into()),
            };
            fs2::FileExt::try_lock_exclusive(&lock).context("another Biber refresh is active")?;
            Some(lock)
        } else {
            None
        };
        // Anchor follow permission once, at startup. Pin files remain fixed
        // during the whole session even after it publishes a new revision.
        if cfg.follow_updates && pins != initial_pins {
            ensure!(
                localize(&tex, &pins)?.as_bytes() == read(&cfg.output, TEX_LIMIT)?,
                "follow mode requires original or current pins"
            );
        }
        let dependencies = rebuild::dependencies(&cfg, &dir)?;
        Ok(Session {
            dependencies,
            cfg,
            dir,
            tex,
            pins,
            initial,
            lock,
        })
    }
}

struct Version {
    report: Value,
    local: String,
    keys: BTreeMap<String, BTreeSet<String>>,
}

impl Session {
    pub fn run(&self) -> Result<Value> {
        self.run_until(|| Ok(()))
    }

    // Validate the current disk contents before detaching. The worker must
    // independently see the same authorization, input and active revision.
    pub fn fingerprint(&self) -> Result<String> {
        let old = read(&self.cfg.output, TEX_LIMIT)?;
        self.verify_inputs(&old)?;
        let active = self.version(&sha(&old))?;
        Ok(sha(&serde_json::to_vec(&(
            &self.pins,
            &self.initial,
            active.report,
            &self.dependencies,
            self.cfg.rebuild,
        ))?))
    }

    pub fn run_until(&self, checkpoint: impl Fn() -> Result<()>) -> Result<Value> {
        self.checked_step(
            |url| transport::fetch(url, self.cfg.allow_github_fake_ip),
            checkpoint,
        )
    }

    fn history_path(&self, digest: &str) -> PathBuf {
        if self.initial["output_sha256"] == digest {
            self.cfg.output.with_extension("biber.json")
        } else {
            self.cfg
                .output
                .with_extension(format!("biber.{digest}.json"))
        }
    }

    fn verify_inputs(&self, old: &[u8]) -> Result<()> {
        ensure!(
            rebuild::dependencies(&self.cfg, &self.dir)? == self.dependencies,
            "approved rebuild dependency changed, review and restart"
        );
        ensure!(
            read(&self.cfg.input, TEX_LIMIT)? == self.tex.as_bytes()
                && pins(&read(&self.cfg.pins, RECORD_LIMIT)?)? == self.pins
                && receipt(&self.cfg.output.with_extension("biber.json"))? == self.initial
                && read(&self.cfg.output, TEX_LIMIT)? == old,
            "TeX, receipt or pins changed during refresh"
        );
        Ok(())
    }

    fn assemble(&self, mapping: &Pins, pending: &BTreeMap<String, Vec<u8>>) -> Result<Version> {
        ensure!(
            mapping.keys().eq(self.pins.keys()),
            "unapproved bibliography address"
        );
        let local = localize(&self.tex, mapping)?;
        let mut sources = Vec::new();
        let mut seen = BTreeMap::new();
        let mut keys = BTreeMap::new();
        let mut total = 0;
        for (url, hash) in mapping {
            let file = filename(hash);
            let bytes = if let Some(&size) = seen.get(hash) {
                size
            } else {
                let cached;
                let bytes = if let Some(b) = pending.get(hash) {
                    b
                } else {
                    cached = read(&self.dir.join(&file), LIMIT)?;
                    &cached
                };
                total += bytes.len();
                ensure!(total <= 16 << 20, "combined bibliography exceeds 16 MiB");
                validate(bytes, hash)?;
                let mut per_source = BTreeSet::new();
                records::collect(bytes, &mut per_source)
                    .with_context(|| format!("invalid BibTeX in {file}"))?;
                keys.insert(hash.to_owned(), per_source);
                seen.insert(hash, bytes.len());
                bytes.len()
            };
            sources.push(json!({"url":url,"sha256":hash,"file":file,"bytes":bytes}));
        }
        let mut all = BTreeSet::new();
        for key in keys.values().flatten() {
            ensure!(
                all.len() < 100_000 && all.insert(key),
                "duplicate or excessive bibliography key {key}"
            );
        }
        let mut report = self.initial.clone();
        report["contract"] = json!(IMPORT);
        report["sources"] = json!(sources);
        report["output_sha256"] = json!(sha(local.as_bytes()));
        Ok(Version {
            report,
            local,
            keys,
        })
    }

    fn version(&self, id: &str) -> Result<Version> {
        let mut report = receipt(&self.history_path(id))?;
        // Keep the initial receipt and all previously issued revisions intact.
        // Compare their contents in the current format without translating any
        // author-controlled strings or accepting unrelated contract versions.
        if self.initial["contract"] == prior_import()
            && report["contract"] == self.initial["contract"]
        {
            report["contract"] = json!(IMPORT);
        }
        let version = self.assemble(&recorded_pins(&report)?, &BTreeMap::new())?;
        ensure!(
            version.report == report && report["output_sha256"] == id,
            "unexpected revision receipt"
        );
        Ok(version)
    }

    #[cfg(test)]
    fn step(&self, fetch: impl FnMut(&str) -> Result<Vec<u8>>) -> Result<Value> {
        self.checked_step(fetch, || Ok(()))
    }

    fn checked_step(
        &self,
        mut fetch: impl FnMut(&str) -> Result<Vec<u8>>,
        checkpoint: impl Fn() -> Result<()>,
    ) -> Result<Value> {
        ensure!(self.lock.is_some(), "refresh requires an exclusive session");
        let old = read(&self.cfg.output, TEX_LIMIT)?;
        let prev = sha(&old);
        self.verify_inputs(&old)?;
        // Reconstructing the current TeX independently prevents data loss even if
        // the user edited it before starting the watcher. A damaged snapshot
        // does not prevent restoring a separate known-good version.
        let current = receipt(&self.history_path(&prev))
            .context("local TeX was edited or current receipt is missing")?;
        let current_pins = recorded_pins(&current)?;
        ensure!(
            current["output_sha256"] == prev
                && current_pins.keys().eq(self.pins.keys())
                && localize(&self.tex, &current_pins)?.as_bytes() == old,
            "local TeX was edited or receipt is invalid"
        );
        let mut pending = BTreeMap::new();
        let (mode, next) = if let Some(restore) = &self.cfg.restore {
            ("restore", self.version(restore)?)
        } else if self.cfg.allow_network {
            let active = self.version(&prev)?;
            let mut mapping = Pins::new();
            let mut total = 0;
            for (url, pin) in &self.pins {
                checkpoint()?;
                let bytes = fetch(url).with_context(|| format!("fetch failed for {url}"))?;
                let hash = sha(&bytes);
                if !self.cfg.follow_updates {
                    ensure!(
                        &hash == pin,
                        "remote SHA-256 mismatch for {url}, received {hash}"
                    );
                }
                if !pending.contains_key(&hash) {
                    total += bytes.len();
                    ensure!(total <= 16 << 20, "combined bibliography exceeds 16 MiB");
                    pending.insert(hash.clone(), bytes);
                }
                mapping.insert(url.clone(), hash);
            }
            let candidate = self.assemble(&mapping, &pending)?;
            for (url, hash) in &current_pins {
                if let Some(key) = active.keys[hash]
                    .difference(&candidate.keys[&mapping[url]])
                    .next()
                {
                    bail!(
                        "update would remove bibliography key {key} from {url}; review and import separately"
                    )
                }
            }
            ensure!(
                self.version(&prev)?.report == active.report,
                "active snapshot changed during refresh"
            );
            (
                if self.cfg.follow_updates {
                    "follow"
                } else {
                    "pinned"
                },
                candidate,
            )
        } else {
            ("offline", self.version(&prev)?)
        };
        let id = sha(next.local.as_bytes());
        let changed = id != prev;
        let path = self.history_path(&id);
        self.verify_inputs(&old)?;
        if changed {
            for (hash, data) in &pending {
                let file = self.dir.join(filename(hash));
                if file.try_exists()? {
                    ensure!(
                        read(&file, LIMIT)? == *data,
                        "conflicting bibliography snapshot"
                    );
                } else {
                    create(&file, data)?;
                }
            }
            if !path.try_exists()? {
                create(
                    &path,
                    (serde_json::to_string_pretty(&next.report)? + "\n").as_bytes(),
                )?;
            }
            // Validate all final disk bytes before the single commit point.
            ensure!(
                self.version(&id)?.report == next.report,
                "version changed before activation"
            );
        }
        // A failed/cancelled build can only leave unreferenced snapshots.
        // Never switch the active manuscript until both exports are verified.
        let build = if self.cfg.rebuild {
            checkpoint()?;
            let pair = self
                .rebuild(&next, &id, &checkpoint)
                .context("automatic PDF and Word rebuild")?;
            checkpoint()?;
            self.verify_inputs(&old)?;
            ensure!(
                self.version(&id)?.report == next.report,
                "version changed during rebuild"
            );
            Some(pair)
        } else {
            None
        };
        if changed {
            let mut tmp = tempfile::NamedTempFile::new_in(&self.dir)?;
            tmp.write_all(next.local.as_bytes())?;
            tmp.as_file().sync_all()?;
            self.verify_inputs(&old)?;
            checkpoint()?;
            tmp.persist(&self.cfg.output)?;
        }
        let status = match mode {
            "offline" => "verified",
            "restore" => "restored",
            _ if changed => "updated",
            _ => "unchanged",
        };
        let mut result = json!({"contract":"lumathesis.biber-refresh/1","status":status,"mode":mode,
            "changed":changed,"output":name(&self.cfg.output)?,"previous_revision":prev,
            "revision":id,"output_sha256":id,"receipt":name(&path)?,
            "initial_revision":self.initial["output_sha256"],"input_sha256":self.initial["input_sha256"],
            "matches_pins":recorded_pins(&next.report)?==self.pins,
            "sources":next.report["sources"],"key_count":next.keys.values().map(BTreeSet::len).sum::<usize>()
        });
        if let Some(info) = build {
            result["build"] = info;
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests;
