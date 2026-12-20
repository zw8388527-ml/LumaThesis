//! One paper per directory. Only explicitly registered bytes are served or packaged.
use crate::{compat::V11, load, save_json, sha, within};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tiny_http::{Header, Method, Request, Response, Server};
use uuid::Uuid;
const STATE_DIR: &str = ".lumathesis";
#[derive(clap::Subcommand)]
pub enum Commands {
    /// Create a local paper task. Keep original materials outside the workspace.
    Init {
        root: PathBuf,
        #[arg(long)]
        title: String,
        #[arg(long)]
        materials: Option<PathBuf>,
    },
    /// Inspect task versions, saved decisions and registered file integrity.
    Status { root: PathBuf },
    /// Register files relative to ROOT and record a dated stage note.
    Record {
        root: PathBuf,
        #[arg(long,value_parser=["study","followwriting","figures","review","deliver"])]
        stage: String,
        #[arg(long)]
        note: String,
        #[arg(long)]
        version: Option<u64>,
        files: Vec<String>,
    },
    /// Wait until a local decision or revision increments the version.
    Wait {
        root: PathBuf,
        #[arg(long)]
        after: u64,
        #[arg(long, default_value_t = 120)]
        timeout: u64,
    },
    /// Build a ZIP with selected files and a hash manifest. No implicit directory traversal.
    Deliver {
        root: PathBuf,
        #[arg(long)]
        output: PathBuf,
        files: Vec<String>,
    },
    /// Serve a local workbench bound to 127.0.0.1. Stop with Ctrl-C.
    #[command(alias = "launch")]
    Serve {
        root: PathBuf,
        #[arg(long, default_value_t = 0)]
        port: u16,
    },
}
#[derive(Serialize, Deserialize, Default)]
struct Task {
    task_id: String,
    title: String,
    materials: Option<PathBuf>,
    task_version: u64,
    configuration: Value,
    artifacts: BTreeMap<String, String>,
    history: Vec<Value>,
}
// Keep the state and advisory lock together. An existing project stays
// readable by its original client, and a fresh project uses the new name.
fn state_path(root: &Path) -> Result<PathBuf> {
    let current = root.join(STATE_DIR).join("task.json");
    let previous = root.join(format!(".{V11}")).join("task.json");
    let mut selected = None;
    for path in [&current, &previous] {
        ensure!(
            !path.parent().unwrap().is_symlink() && !path.is_symlink(),
            "invalid workspace state link"
        );
        if path.try_exists()? {
            ensure!(
                path.is_file() && path.canonicalize()?.starts_with(root.canonicalize()?),
                "invalid workspace state"
            );
            ensure!(
                selected.is_none(),
                "multiple workspace states, keep only one task per directory"
            );
            selected = Some(path.clone());
        }
    }
    Ok(selected.unwrap_or(current))
}

fn lock(root: &Path) -> Result<(fs::File, PathBuf)> {
    let path = state_path(root)?;
    let dir = path.parent().unwrap();
    fs::create_dir_all(dir)?;
    let lock_file = dir.join("lock");
    ensure!(
        dir.canonicalize()?.starts_with(root.canonicalize()?)
            && !lock_file.is_symlink()
            && (!lock_file.try_exists()? || lock_file.is_file()),
        "invalid workspace lock"
    );
    let f = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock_file)?;
    fs2::FileExt::lock_exclusive(&f)?;
    ensure!(state_path(root)? == path, "workspace state changed, retry");
    Ok((f, path))
}
fn read(path: &Path) -> Result<Task> {
    Ok(serde_json::from_value(load(path)?)?)
}
fn name(rel: &str) -> Result<()> {
    ensure!(
        !rel.contains(['\\', ':', '\0'])
            && !rel.split('/').any(|c| c.starts_with('.') || c.is_empty())
            && rel != "lumathesis-manifest.json",
        "unsafe artifact name: {rel}"
    );
    Ok(())
}
fn snapshot(root: &Path, t: &Task) -> Result<Value> {
    let mut v = serde_json::to_value(t)?;
    v["changed"] = json!(
        t.artifacts
            .iter()
            .filter_map(|(p, h)| {
                let actual = within(root, p).and_then(|p| sha(&p)).ok();
                (actual.as_ref() != Some(h)).then_some(p)
            })
            .collect::<Vec<_>>()
    );
    Ok(v)
}
fn commit(state: &Path, t: &mut Task, mut event: Value) -> Result<()> {
    t.task_version = t.task_version.checked_add(1).context("version overflow")?;
    event["version"] = json!(t.task_version);
    event["time"] = json!(chrono::Utc::now().to_rfc3339());
    t.history.push(event);
    save_json(state, t)
}
fn archive(root: &Path, output: &Path, files: &[String], t: &Task) -> Result<()> {
    let dest = output
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(dest)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dest)?;
    let mut zip = zip::ZipWriter::new(tmp.as_file_mut());
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut manifest = BTreeMap::new();
    ensure!(!files.is_empty(), "no registered files");
    for file in files {
        name(file)?;
        let expected = t
            .artifacts
            .get(file)
            .context("record each file before packaging")?;
        let mut f = fs::File::open(within(root, file)?)?;
        let mut d = sha2::Sha256::default();
        zip.start_file(file, options)?;
        let mut buf = [0; 65536];
        loop {
            let count = f.read(&mut buf)?;
            if count == 0 {
                break;
            }
            zip.write_all(&buf[..count])?;
            io::Write::write_all(&mut d, &buf[..count])?;
        }
        use sha2::Digest;
        ensure!(
            &format!("{:x}", d.finalize()) == expected,
            "changed since record: {file}"
        );
        manifest.insert(file, expected);
    }
    zip.start_file("lumathesis-manifest.json", options)?;
    serde_json::to_writer_pretty(
        &mut zip,
        &json!({"task_id":t.task_id,"task_version":t.task_version,"files":manifest}),
    )?;
    zip.finish()?;
    tmp.persist_noclobber(output)
        .context("refusing to overwrite an existing delivery")?;
    println!(
        "{}",
        json!({"path":output,"sha256":sha(output)?,"files":manifest.len()})
    );
    Ok(())
}
impl Commands {
    pub fn run(self) -> Result<bool> {
        let result = match self {
            Self::Init {
                root,
                title,
                materials,
            } => {
                ensure!(!title.trim().is_empty(), "empty title");
                let materials = materials.map(fs::canonicalize).transpose()?;
                if let Some(m) = &materials {
                    ensure!(m.is_dir(), "expected a materials directory");
                }
                let (_lock, state) = lock(&root)?;
                ensure!(!state.try_exists()?, "task already exists, use status");
                let mut t = Task {
                    task_id: Uuid::new_v4().to_string(),
                    title,
                    materials,
                    ..Default::default()
                };
                commit(
                    &state,
                    &mut t,
                    json!({"stage":"init","note":"Created task"}),
                )?;
                snapshot(&root, &t)?
            }
            Self::Status { root } => snapshot(&root, &read(&state_path(&root)?)?)?,
            Self::Record {
                root,
                stage,
                note,
                version,
                files,
            } => {
                let (_lock, state) = lock(&root)?;
                let mut t = read(&state)?;
                ensure!(version.is_none_or(|n| n == t.task_version), "stale version");
                ensure!(!note.trim().is_empty(), "empty note");
                let mut changes = BTreeMap::new();
                for rel in files {
                    name(&rel)?;
                    let hash = sha(&within(&root, &rel)?)?;
                    changes.insert(rel.clone(), hash.clone());
                    t.artifacts.insert(rel, hash);
                }
                commit(
                    &state,
                    &mut t,
                    json!({"stage":stage,"note":note,"files":changes}),
                )?;
                snapshot(&root, &t)?
            }
            Self::Wait {
                root,
                after,
                timeout,
            } => {
                let start = Instant::now();
                loop {
                    let t = read(&state_path(&root)?)?;
                    if t.task_version > after {
                        break snapshot(&root, &t)?;
                    }
                    if start.elapsed().as_secs() >= timeout {
                        println!("{}", json!({"timeout":true,"task_version":t.task_version}));
                        return Ok(false);
                    }
                    std::thread::sleep(Duration::from_millis(300));
                }
            }
            Self::Deliver {
                root,
                output,
                mut files,
            } => {
                let (_lock, state) = lock(&root)?;
                let t = read(&state)?;
                if files.is_empty() {
                    files.extend(t.artifacts.keys().cloned());
                }
                archive(&root, &output, &files, &t)?;
                return Ok(true);
            }
            Self::Serve { root, port } => {
                serve(&root, port)?;
                return Ok(true);
            }
        };
        let clean = result["changed"].as_array().is_none_or(Vec::is_empty);
        println!("{}", serde_json::to_string_pretty(&result)?);
        Ok(clean)
    }
}
fn header<'a>(req: &'a Request, key: &'static str) -> &'a str {
    req.headers()
        .iter()
        .find(|h| h.field.equiv(key))
        .map(|h| h.value.as_str())
        .unwrap_or_default()
}
fn feedback(root: &Path, v: Value) -> Result<Value> {
    let (_lock, state) = lock(root)?;
    let mut t = read(&state)?;
    ensure!(
        v["task_id"] == t.task_id && v["version"] == t.task_version,
        "task changed, reload before saving"
    );
    let note = v["note"].as_str().unwrap_or_default().trim();
    ensure!(!note.is_empty(), "enter a decision or comment");
    let config = &v["configuration"];
    ensure!(
        config["target"].is_string()
            && config["language"].is_string()
            && matches!(
                config["mode"].as_str(),
                Some("materials_only" | "agent_decide" | "required")
            ),
        "invalid configuration"
    );
    t.configuration = config.clone();
    commit(
        &state,
        &mut t,
        json!({"stage":"feedback","source":"web_user","note":note,"configuration":config}),
    )?;
    snapshot(root, &t)
}
fn route(
    req: &mut Request,
    root: &Path,
    host: &str,
    token: &str,
) -> Result<(&'static str, Vec<u8>)> {
    ensure!(header(req, "Host") == host, "invalid host");
    if req.method() == &Method::Get && req.url() == "/" {
        return Ok((
            "text/html; charset=utf-8",
            include_bytes!("workbench.html").to_vec(),
        ));
    }
    ensure!(
        header(req, "Authorization") == format!("Bearer {token}"),
        "access denied"
    );
    let t = read(&state_path(root)?)?;
    let result = match (req.method(), req.url()) {
        (&Method::Get, "/task") => snapshot(root, &t)?,
        (&Method::Post, "/feedback") => {
            ensure!(
                header(req, "Origin") == format!("http://{host}"),
                "invalid origin"
            );
            let mut b = Vec::new();
            req.as_reader().take(32769).read_to_end(&mut b)?;
            ensure!(b.len() <= 32768, "feedback too large");
            feedback(root, serde_json::from_slice(&b)?)?
        }
        (&Method::Get, url) if url.starts_with("/file/") => {
            let i: usize = url[6..].parse()?;
            let (rel, hash) = t.artifacts.iter().nth(i).context("unknown file")?;
            ensure!(
                header(req, "X-Revision") == t.task_version.to_string(),
                "reload task"
            );
            name(rel)?;
            let path = within(root, rel)?;
            ensure!(
                path.metadata()?.len() <= 64 * 1024 * 1024,
                "file exceeds web preview limit"
            );
            let bytes = fs::read(path)?;
            use sha2::Digest;
            ensure!(
                &format!("{:x}", sha2::Sha256::digest(&bytes)) == hash,
                "artifact changed, record it again"
            );
            return Ok(("application/octet-stream", bytes));
        }
        _ => bail!("unknown request"),
    };
    Ok(("application/json", serde_json::to_vec(&result)?))
}
fn serve(root: &Path, port: u16) -> Result<()> {
    read(&state_path(root)?)?;
    let server = Server::http(("127.0.0.1", port)).map_err(|e| anyhow::anyhow!("{e}"))?;
    let token = Uuid::new_v4().simple().to_string();
    let host = server.server_addr().to_string();
    println!("http://{host}/#{token}");
    io::stdout().flush()?;
    for mut req in server.incoming_requests() {
        let (code, mime, body) = match route(&mut req, root, &host, &token) {
            Ok((mime, b)) => (200, mime, b),
            Err(e) => (400, "text/plain; charset=utf-8", e.to_string().into_bytes()),
        };
        let mut response = Response::from_data(body).with_status_code(code);
        for (k, v) in [
            ("Content-Type", mime),
            ("Cache-Control", "no-store"),
            ("X-Content-Type-Options", "nosniff"),
            ("Referrer-Policy", "no-referrer"),
            (
                "Content-Security-Policy",
                "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; img-src blob:; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
            ),
        ] {
            response.add_header(Header::from_bytes(k, v).unwrap());
        }
        let _ = req.respond(response);
    }
    Ok(())
}
