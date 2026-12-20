//! Offline, opt-in migration of legacy kernel and event databases.
//! Never open a source file through SQLite. WAL locks and shared-memory files
//! belong to the private scratch copies, including during a dry run.
use super::*;
use rusqlite::{MAIN_DB, OpenFlags};
use std::collections::{BTreeMap, BTreeSet};
mod history;
mod outputs;
mod wire;
pub(super) use wire::{matches_prior_command, normalize_protocol, normalize_task};

#[derive(clap::Subcommand)]
pub enum Commands {
    /// Preview a legacy SQLite profile. Add --apply to back up and import it.
    #[command(alias = "migrate-sqlite")]
    Migrate {
        /// Old profile or its user data directory.
        #[arg(long)]
        source_root: PathBuf,
        /// New LumaThesis profile, outside the source directory.
        #[arg(long)]
        profile_root: PathBuf,
        /// Explicit path for a nonstandard domain event database.
        #[arg(long)]
        domain_database: Option<PathBuf>,
        /// Import only selected tasks. May be repeated.
        #[arg(long)]
        task_id: Vec<String>,
        /// Import verified bytes and record gaps for missing or invalid outputs.
        #[arg(long)]
        skip_unverified: bool,
        /// Commit all changes atomically. The default is a read-only preview.
        #[arg(long)]
        apply: bool,
    },
}

struct Snapshot {
    db: Connection,
    // The SQLite connection closes before the directory goes away.
    _temp: tempfile::TempDir,
    files: Vec<(PathBuf, Option<String>)>,
}
fn private_directory(parent: Option<&Path>) -> Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix("snapshot-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    Ok(match parent {
        Some(dir) => builder.tempdir_in(dir)?,
        None => builder.tempdir()?,
    })
}
fn regular(path: &Path) -> Result<()> {
    let meta = path.symlink_metadata()?;
    ensure!(
        meta.is_file() && !meta.is_symlink(),
        "expected a regular database file"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(meta.nlink() == 1, "database hard links not supported");
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            meta.file_attributes() & 0x400 == 0,
            "database reparse points not supported"
        );
    }
    Ok(())
}
// Keep the database, WAL, task workspaces and agent leases together. Never
// rename individual SQLite files or silently choose one of two databases.
pub(crate) fn profile_database(root: &Path) -> Result<PathBuf> {
    let current = root.join("lumathesis.sqlite3");
    let previous = root.join(format!("{}.sqlite3", crate::compat::V11));
    let mut selected = None;
    for path in [&current, &previous] {
        let exists = path.try_exists()?;
        if exists || path.is_symlink() {
            regular(path)?;
            ensure!(
                selected.is_none(),
                "ambiguous profile: both databases exist, choose an isolated profile"
            );
            selected = Some(path);
        }
        for suffix in ["-wal", "-shm", "-journal"] {
            let mut sidecar = path.as_os_str().to_owned();
            sidecar.push(suffix);
            let sidecar = PathBuf::from(sidecar);
            ensure!(!sidecar.is_symlink(), "invalid database sidecar link");
            if !exists {
                ensure!(
                    !sidecar.try_exists()?,
                    "orphaned SQLite files, recover the profile before opening it"
                );
            }
        }
    }
    Ok(selected.unwrap_or(&current).clone())
}

const PROFILE_TABLES: &[&str] = &["tasks", "commands", "objects"];
pub(super) fn require_profile_schema(db: &Connection) -> Result<()> {
    require_tables(db, PROFILE_TABLES)
}

fn require_tables(db: &Connection, required: &[&str]) -> Result<()> {
    for name in required {
        let valid:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=? AND sql NOT LIKE 'CREATE VIRTUAL%')",[name],|r|r.get(0))?;
        ensure!(valid, "unsupported database: missing {name} table");
    }
    Ok(())
}

fn digest(path: &Path) -> Result<Option<String>> {
    if !path.try_exists()? {
        return Ok(None);
    }
    regular(path)?;
    Ok(Some(crate::sha(path)?))
}
fn readonly(path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")?;
    Ok(db)
}
fn check(db: &Connection) -> Result<()> {
    let outcome: String = db.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
    ensure!(outcome == "ok", "SQLite integrity check failed");
    ensure!(
        !db.prepare("PRAGMA foreign_key_check")?.exists([])?,
        "invalid SQLite foreign key"
    );
    Ok(())
}
fn backup(db: &Connection, path: &Path) -> Result<String> {
    ensure!(!path.try_exists()?, "backup already exists");
    db.backup(MAIN_DB, path, None)?;
    check(&readonly(path)?)?;
    crate::sha(path)
}
impl Snapshot {
    fn new(path: &Path, required: &[&str]) -> Result<Self> {
        let temp = private_directory(None)?;
        let target = temp.path().join("copy.sqlite3");
        let mut files = vec![];
        for suffix in ["", "-wal", "-journal"] {
            let mut src = path.as_os_str().to_owned();
            src.push(suffix);
            let src = PathBuf::from(src);
            let before = digest(&src)?;
            if let Some(expected) = &before {
                if suffix == "-journal" {
                    ensure!(
                        src.metadata()?.len() == 0,
                        "rollback journal present, close and recover the source before migration"
                    );
                } else {
                    let out = temp.path().join(format!("copy.sqlite3{suffix}"));
                    io::copy(&mut fs::File::open(&src)?, &mut fs::File::create_new(&out)?)?;
                    ensure!(crate::sha(&out)? == *expected, "source changed during copy");
                }
            } else {
                ensure!(!suffix.is_empty(), "source database missing");
            }
            files.push((src, before));
        }
        let db = readonly(&target)?;
        check(&db)?;
        require_tables(&db, required)?;
        let snap = Self {
            db,
            _temp: temp,
            files,
        };
        snap.unchanged()?;
        Ok(snap)
    }
    fn unchanged(&self) -> Result<()> {
        for (path, expected) in &self.files {
            ensure!(
                digest(path)? == *expected,
                "version_conflict: database changed during migration"
            );
        }
        Ok(())
    }
}
struct Sources {
    root: PathBuf,
    kernel: Snapshot,
    domain: Option<Snapshot>,
}
fn discover(paths: Vec<PathBuf>, label: &str) -> Result<Option<PathBuf>> {
    let mut found = BTreeSet::new();
    for path in paths {
        if path.is_file() {
            regular(&path)?;
            found.insert(path.canonicalize()?);
        }
    }
    ensure!(
        found.len() <= 1,
        "ambiguous {label} database, select the exact source root and domain file"
    );
    Ok(found.pop_first())
}
fn destination(path: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    ensure!(
        !absolute
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir)),
        "use a profile path without .."
    );
    let mut parent = absolute.as_path();
    while !parent.try_exists()? {
        ensure!(!parent.is_symlink(), "broken profile link");
        parent = parent.parent().context("invalid profile root")?;
    }
    ensure!(parent.is_dir(), "invalid profile directory");
    Ok(parent.canonicalize()?.join(absolute.strip_prefix(parent)?))
}

impl Sources {
    fn open(src: &Path, explicit: Option<PathBuf>, target: &Path) -> Result<Self> {
        let old = src.canonicalize()?;
        ensure!(
            old.is_dir() && !old.starts_with(target) && !target.starts_with(&old),
            "source and target directories overlap"
        );
        let path = discover(
            ["", "data/tasks", "user", "tasks", "data"]
                .iter()
                .map(|p| old.join(p).join("registry/product-kernel.sqlite3"))
                .collect(),
            "product",
        )?
        .context("missing registry/product-kernel.sqlite3")?;
        ensure!(
            path.starts_with(&old),
            "product database outside source root"
        );
        let root = path
            .parent()
            .and_then(Path::parent)
            .context("invalid registry path")?
            .to_path_buf();
        let mut paths = vec![
            root.join("registry/application.sqlite3"),
            root.join("domain-events.sqlite3"),
            root.join("domain/events.sqlite3"),
        ];
        if (root.ends_with("tasks") || root.ends_with("user"))
            && let Some(p) = root.parent()
        {
            paths.extend([
                p.join("domain-events.sqlite3"),
                p.join("domain/events.sqlite3"),
            ]);
        }
        let domain_path = if let Some(p) = explicit {
            regular(&p)?;
            Some(p.canonicalize()?)
        } else {
            discover(paths, "domain")?
        };
        let kernel = Snapshot::new(
            &path,
            &["schema_meta", "tasks", "events", "artifacts", "commands"],
        )?;
        let supported:bool=kernel.db.query_row(
            "SELECT product_id COLLATE BINARY = ?1 AND schema_version='1.2' AND writer_version='1.2'
                AND min_reader_version<='1.2' AND max_reader_version>='1.2'
             FROM schema_meta WHERE singleton=1",
            [wire::kernel_id()],|r|r.get(0))?;
        ensure!(
            supported,
            "unsupported product kernel schema (expected legacy version 1.2)"
        );
        let domain = domain_path
            .map(|p| -> Result<_> {
                ensure!(
                    p != path && !p.starts_with(target),
                    "invalid domain database location"
                );
                Snapshot::new(
                    &p,
                    &[
                        "domain_events",
                        "domain_commands",
                        "task_projections",
                        "operation_intents",
                    ],
                )
            })
            .transpose()?;
        Ok(Self {
            root,
            kernel,
            domain,
        })
    }
    fn unchanged(&self) -> Result<()> {
        self.kernel.unchanged()?;
        if let Some(d) = &self.domain {
            d.unchanged()?;
        }
        Ok(())
    }
    fn tasks(&self, mut selection: Vec<String>) -> Result<Vec<String>> {
        let kernel = self
            .kernel
            .db
            .prepare("SELECT task_id FROM tasks ORDER BY task_id")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<BTreeSet<_>>>()?;
        if selection.is_empty() {
            if let Some(domain) = &self.domain {
                let mut sql = domain.db.prepare(
                    "SELECT task_id FROM task_projections UNION SELECT task_id FROM domain_events",
                )?;
                for row in sql.query_map([], |r| r.get::<_, String>(0))? {
                    ensure!(
                        kernel.contains(&row?),
                        "domain task missing from product kernel"
                    );
                }
            }
            selection.extend(kernel);
        } else {
            selection.sort();
            selection.dedup();
            for id in &selection {
                ensure!(kernel.contains(id), "unknown legacy task {id}");
            }
        }
        Ok(selection)
    }
}
struct Plan {
    data: Value,
    files: Vec<outputs::Output>,
    skipped: Vec<String>,
    fingerprint: String,
    duplicate: bool,
}
impl Plan {
    fn id(&self) -> Result<&str> {
        field(&self.data, "task_id")
    }
    fn summary(&self) -> Value {
        let m = &self.data["migration"];
        json!({"task_id":self.data["task_id"],"action":if self.duplicate{"unchanged"}else{"import"},
            "domain_version":m["domain_version"],"kernel_revision":m["kernel_revision"],"task_version":self.data["task_version"],
            "verified_outputs":self.files.len(),"skipped":self.skipped,"reviews":rows(&self.data,"reviews").len(),
            "decisions":rows(&self.data,"decisions").len(),"milestones":rows(&self.data,"milestones").len(),
            "fingerprint":self.fingerprint})
    }
    fn preflight(&mut self, db: &Connection) -> Result<()> {
        self.duplicate = false;
        let id = self.id()?;
        let data: Option<String> = db
            .query_row("SELECT data FROM tasks WHERE id=?1", [id], |r| r.get(0))
            .optional()?;
        if let Some(existing) = data {
            let old: Value = serde_json::from_str(&existing)?;
            ensure!(
                old["migration"]["fingerprint"] == self.fingerprint
                    && old["task_version"] == self.data["task_version"]
                    && old["migration"]["import_version"] == old["task_version"],
                "version_conflict: {id} already exists or changed"
            );
            let expected: Option<String> = db
                .query_row(
                    "SELECT digest FROM commands WHERE task=? AND id=?",
                    params![id, format!("migration-{}", &self.fingerprint[..32])],
                    |r| r.get(0),
                )
                .optional()?;
            ensure!(
                expected == Some(hash(&existing)),
                "version_conflict: {id} differs from the imported snapshot"
            );
            for a in rows(&old, "artifacts") {
                files::verified(db, &old, a)?;
            }
            self.duplicate = true;
        }
        Ok(())
    }
    fn insert(&mut self, s: &Service, db: &Connection, source: &Sources) -> Result<()> {
        let id = self.id()?.to_owned();
        let workspace = s.workspace(&id)?;
        self.data["workspace_root"] = json!(workspace);
        for output in &self.files {
            let data = output.read(&source.root)?;
            db.execute(
                "INSERT OR IGNORE INTO objects(task,hash,bytes) VALUES(?,?,?)",
                params![id, output.sha, data],
            )?;
        }
        for a in rows(&self.data, "artifacts") {
            files::verified(db, &self.data, a)?;
        }
        let version = self.data["task_version"]
            .as_u64()
            .context("invalid version")?;
        let serialized = self.data.to_string();
        db.execute(
            "INSERT INTO tasks(id,data,updated) VALUES(?,?,?)",
            params![id, serialized, field(&self.data, "updated_at")?],
        )?;
        let mut commands = BTreeSet::new();
        for e in rows(&self.data, "events") {
            let Some(cmd) = e["command_id"].as_str() else {
                continue;
            };
            if !commands.insert(cmd) {
                continue;
            }
            let migration = e["task_version"] == version;
            let digest = if migration {
                hash(&serialized)
            } else {
                hash(e.to_string())
            };
            db.execute(
                "INSERT INTO commands(task,id,digest,version) VALUES(?,?,?,?)",
                params![id, cmd, digest, e["task_version"].as_u64()],
            )?;
        }
        Ok(())
    }
}

fn commit(
    src: &Sources,
    target: &Path,
    plans: &mut [Plan],
    existing: bool,
    expected: &Path,
) -> Result<PathBuf> {
    ensure!(
        profile_database(target)? == expected && expected.try_exists()? == existing,
        "target profile changed after preview"
    );
    let service = Service::new(Profile {
        legacy_root: None,
        profile_root: target.to_owned(),
        reviewer_id: None,
    })?;
    ensure!(
        service.profile == target && service.database == expected,
        "target profile changed"
    );
    let mut db = service.db()?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    for plan in plans.iter_mut() {
        let was = plan.duplicate;
        plan.preflight(&tx)?;
        ensure!(was == plan.duplicate, "version_conflict: target changed");
    }
    let backups = target.join("migration-backups");
    files::directory(&backups)?;
    let pending = private_directory(Some(&backups))?;
    let dir = pending.path();
    let mut copies = json!({});
    let mut copy = |name: &str, source: &Connection| -> Result<()> {
        copies[name] = json!(backup(source, &dir.join(name))?);
        Ok(())
    };
    copy("product-kernel.sqlite3", &src.kernel.db)?;
    if let Some(d) = &src.domain {
        copy("domain-events.sqlite3", &d.db)?;
    }
    if existing {
        copy("lumathesis-before.sqlite3", &readonly(&service.database)?)?;
    }
    for p in plans.iter_mut().filter(|p| !p.duplicate) {
        p.insert(&service, &tx, src)?;
    }
    src.unchanged()?;
    crate::save_json(
        &dir.join("manifest.json"),
        &json!({
        "captured_at":stamp(),"schema_version":1,"database_sha256":copies,
        "tasks":plans.iter().map(Plan::summary).collect::<Vec<_>>() }),
    )?;
    let kept = pending.keep();
    tx.commit()?;
    Ok(kept)
}

impl Commands {
    pub fn run(self) -> Result<()> {
        let Self::Migrate {
            source_root,
            profile_root,
            domain_database,
            task_id,
            skip_unverified,
            apply,
        } = self;
        let target = destination(&profile_root)?;
        let src = Sources::open(&source_root, domain_database, &target)?;
        let db_path = profile_database(&target)?;
        let existing = db_path.try_exists()?;
        let mut plans = vec![];
        for id in src.tasks(task_id)? {
            plans.push(
                history::build(&src, identifier(&id)?, skip_unverified)
                    .with_context(|| format!("cannot migrate {id}"))?,
            );
        }
        let before = if existing {
            let snap = Snapshot::new(&db_path, PROFILE_TABLES)?;
            for p in &mut plans {
                p.preflight(&snap.db)?;
            }
            Some(snap)
        } else {
            None
        };
        src.unchanged()?;
        let count = plans.iter().filter(|p| !p.duplicate).count();
        let backup = if apply && count > 0 {
            if let Some(snap) = before {
                snap.unchanged()?;
            } else {
                ensure!(!db_path.try_exists()?, "target appeared after preview");
            }
            Some(commit(&src, &target, &mut plans, existing, &db_path)?)
        } else {
            None
        };
        let report = json!({"mode":if apply{"apply"}else{"preview"},"domain_available":src.domain.is_some(),
            "tasks":plans.iter().map(Plan::summary).collect::<Vec<_>>(),"imported":if apply{count}else{0},
            "would_import":count,"unchanged":plans.len()-count,"backup":backup,
            "external_action_authorized":false,"submission_ready":false});
        println!("{}", serde_json::to_string_pretty(&report)?);
        Ok(())
    }
}
