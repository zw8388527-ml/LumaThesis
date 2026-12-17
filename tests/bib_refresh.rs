//! Process-boundary tests. The only network mode here is invalid CLI usage.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const URL: &str = "https://journal.example/live.bib";
const TEX: &str = r"\addbibresource[location=remote]{https://journal.example/live.bib}";
const BIB: &str = "@book{example,title={A {small} example},year=2026}\n";

fn digest(b: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(b))
}

fn cli(dir: &Path, verb: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_quilltrace"))
        .current_dir(dir)
        .args([
            verb,
            "source.tex",
            "--pins",
            "pins.json",
            "--output",
            "copy.tex",
        ])
        .args(args)
        .output()
        .unwrap()
}

fn success(out: Output) -> Value {
    assert!(out.status.success(), "{out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}

fn setup(dir: &Path) -> Value {
    let hash = digest(BIB);
    fs::write(dir.join(format!("qt-bib-{hash}.bib")), BIB).unwrap();
    fs::write(dir.join("pins.json"), json!({URL:hash}).to_string()).unwrap();
    fs::write(dir.join("source.tex"), TEX).unwrap();
    success(cli(dir, "biber-import", &[]))
}

#[test]
fn changed_local_manuscripts_and_authorizations_block_refresh() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let report = setup(d);
    let locked = report["output_sha256"].as_str().unwrap();
    let original = fs::read(d.join("copy.tex")).unwrap();
    for (name, changed) in [
        ("source.tex", format!("{TEX}\nEditorial note")),
        (
            "pins.json",
            json!({"https://journal.example/changed.bib":digest(BIB)}).to_string(),
        ),
        (
            "copy.biber.json",
            json!({"contract":"unexpected"}).to_string(),
        ),
        ("copy.tex", "This version belongs to the author.".to_owned()),
    ] {
        let p = d.join(name);
        let old = fs::read(&p).unwrap();
        fs::write(&p, &changed).unwrap();
        for args in [&[][..], &["--restore", locked]] {
            let rejected = cli(d, "biber-refresh", args);
            assert!(!rejected.status.success(), "{name} {args:?}");
            assert_eq!(fs::read_to_string(&p).unwrap(), changed);
        }
        fs::write(p, old).unwrap();
        assert_eq!(fs::read(d.join("copy.tex")).unwrap(), original);
    }
    let clean = success(cli(d, "biber-refresh", &[]));
    assert_eq!(clean["revision"], locked);
    assert_eq!(clean["receipt"], "copy.biber.json");
}

#[test]
fn unknown_and_modified_revisions_cannot_replace_the_active_source() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let mut report = setup(d);
    let original = fs::read(d.join("copy.tex")).unwrap();
    for target in ["../state", &"1".repeat(64)] {
        assert!(
            !cli(d, "biber-refresh", &["--restore", target])
                .status
                .success()
        );
    }
    let newbib = BIB.replace("2026", "2027");
    let hash = digest(&newbib);
    let next = String::from_utf8(original.clone())
        .unwrap()
        .replace(&digest(BIB), &hash);
    let id = digest(&next);
    let file = format!("qt-bib-{hash}.bib");
    report["sources"][0]["sha256"] = json!(hash);
    report["sources"][0]["file"] = json!(file);
    report["output_sha256"] = json!(id);
    fs::write(d.join(format!("copy.biber.{id}.json")), report.to_string()).unwrap();
    fs::write(d.join(&file), "mismatched").unwrap();
    let rejected = cli(d, "biber-refresh", &["--restore", &id]);
    assert!(!rejected.status.success());
    assert_eq!(original, fs::read(d.join("copy.tex")).unwrap());
    fs::write(d.join(file), newbib).unwrap();
    let restored = success(cli(d, "biber-refresh", &["--restore", &id]));
    assert_eq!(restored["status"], "restored");
    assert_eq!(restored["matches_pins"], false);
    assert_eq!(fs::read_to_string(d.join("copy.tex")).unwrap(), next);
    let original_id = digest(&original);
    success(cli(d, "biber-refresh", &["--restore", &original_id]));
    assert_eq!(original, fs::read(d.join("copy.tex")).unwrap());
}

#[cfg(unix)]
#[test]
fn lock_and_revision_links_are_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    setup(d);
    let lock = d.join("copy.biber.lock");
    std::os::unix::fs::symlink(d.join("source.tex"), &lock).unwrap();
    assert!(!cli(d, "biber-refresh", &[]).status.success());
    fs::remove_file(lock).unwrap();
    let id = "a".repeat(64);
    std::os::unix::fs::symlink(
        d.join("copy.biber.json"),
        d.join(format!("copy.biber.{id}.json")),
    )
    .unwrap();
    let rejected = cli(d, "biber-refresh", &["--restore", &id]);
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("links are not supported"));
    assert_eq!(fs::read_to_string(d.join("source.tex")).unwrap(), TEX);
}
