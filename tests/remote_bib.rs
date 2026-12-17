//! All tests are offline. Actual HTTPS requires a separate, explicit CLI grant.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::TempDir;

const CLI: &str = env!("CARGO_BIN_EXE_quilltrace");
const URL: &str = "https://books.example/archive/refs.bib";
const BIB: &str =
    "@article{key, title={An illustrative record}, author={Example, Alice}, year={2026}}\n";

fn digest(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data))
}

struct Job {
    tmp: TempDir,
    paper: PathBuf,
}

impl Job {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let paper = tmp.path().join("job/out/final_paper");
        fs::create_dir_all(&paper).unwrap();
        let j = Self { tmp, paper };
        j.write(
            "remote.tex",
            format!(
                r"\documentclass{{article}}
\usepackage[backend=biber]{{biblatex}}
% \addbibresource[location=remote]{{https://ignore.example/no.bib}}
\addbibresource[location = remote, datatype=bibtex]{{{URL}}}
\begin{{document}}
\section{{Example}}
Text \cite{{key}}.
\printbibliography
\end{{document}}
"
            ),
        );
        j.write("pins.json", json!({URL:digest(BIB)}).to_string());
        j
    }
    fn write(&self, name: impl AsRef<Path>, data: impl AsRef<[u8]>) {
        fs::write(self.paper.join(name), data).unwrap();
    }
    fn cache(&self, contents: impl AsRef<[u8]>) -> String {
        let file = format!("qt-bib-{}.bib", digest(&contents));
        self.write(&file, contents);
        file
    }
    fn run(&self) -> Output {
        Command::new(CLI)
            .current_dir(&self.paper)
            .args([
                "biber-import",
                "remote.tex",
                "--output",
                "local.tex",
                "--pins",
                "pins.json",
            ])
            .output()
            .unwrap()
    }
    fn rejects(&self, expected: &str) {
        let result = self.run();
        assert!(
            !result.status.success() && String::from_utf8_lossy(&result.stderr).contains(expected),
            "{result:?}"
        );
    }
    fn import(&self) -> Value {
        let result = self.run();
        assert!(result.status.success(), "{result:?}");
        let receipt = fs::read(self.paper.join("local.biber.json")).unwrap();
        let report: Value = serde_json::from_slice(&receipt).unwrap();
        assert_eq!(
            report,
            serde_json::from_slice::<Value>(&result.stdout).unwrap()
        );
        report
    }
    fn status(&self) -> Value {
        let root = self.tmp.path().join("job");
        fs::write(root.join("integration_job.json"),json!({"schema_version":"1.0","job_id":"bib-job","project_root":".","paper":{"output_dir":"out"},"figure":{"job_dir":"fig"},"manuscript":{"source_file":"out/final_paper/local.tex","require_pdf":false,"require_word":false}}).to_string()).unwrap();
        fs::write(root.join("integration_state.json"),json!({"job_id":"bib-job","schema_version":"1.3","stage":"canonical_paper_ready","context":{}}).to_string()).unwrap();
        let result = Command::new(CLI)
            .arg("host")
            .arg("--profile-root")
            .arg(self.tmp.path().join("profile"))
            .arg("--legacy-root")
            .arg(root)
            .args([
                "paperspine5_manuscript_status",
                "--arguments",
                r#"{"job_path":"integration_job.json"}"#,
            ])
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        serde_json::from_slice(&result.stdout).unwrap()
    }
}

#[test]
fn offline_snapshots_remain_pinned_in_the_manuscript_project() {
    let j = Job::new();
    j.rejects("--allow-network");
    let original = fs::read(j.paper.join("remote.tex")).unwrap();
    let file = j.cache(BIB);
    let report = j.import();
    assert_eq!(j.import(), report);
    assert_eq!(report["sources"][0]["file"], file);
    assert_eq!(report["sources"][0]["url"], URL);
    assert_eq!(report["sources"][0]["sha256"], digest(BIB));
    assert_eq!(report["input_sha256"], digest(&original));
    assert_eq!(original, fs::read(j.paper.join("remote.tex")).unwrap());
    let localized = fs::read_to_string(j.paper.join("local.tex")).unwrap();
    assert_eq!(report["output_sha256"], digest(&localized));
    assert!(localized.contains(&format!(r"\addbibresource[datatype=bibtex]{{{file}}}")));
    assert!(localized.contains("https://ignore.example/no.bib"));
    assert!(!localized.contains(URL));
    let status = j.status();
    assert_eq!(status["available"], true, "{status}");
    assert_eq!(status["project"]["biber"], true);
    let bib = status["project"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["kind"] == "bibliography")
        .unwrap();
    assert_eq!(bib["editable"], false);
    assert_eq!(bib["sha256"], digest(BIB));
    j.write(&file, BIB.replace("2026", "2025"));
    j.rejects("SHA-256 mismatch");
    assert_eq!(j.status()["available"], false);
}

#[test]
fn all_urls_require_exact_pins_and_options_are_preserved() {
    let j = Job::new();
    let second = "https://other.example/example.bib";
    let source = format!(
        r"\addbibresource{{{URL}}}
\addbibresource[location=remote,label=sec]{{{second}}}
\addbibresource{{local.bib}}
\verb|\addbibresource{{https://unused.example/no.bib}}|"
    );
    j.write("remote.tex", &source);
    j.rejects("unapproved URL");
    let other = BIB.replace("key,", "second,");
    j.write(
        "pins.json",
        json!({URL:digest(BIB), second:digest(&other)}).to_string(),
    );
    let one = j.cache(BIB);
    j.rejects("--allow-network");
    assert!(!j.paper.join("local.tex").exists());
    assert!(!j.paper.join("local.biber.json").exists());
    let two = j.cache(&other);
    assert_eq!(j.import()["sources"].as_array().unwrap().len(), 2);
    let result = fs::read_to_string(j.paper.join("local.tex")).unwrap();
    assert!(result.contains(&format!(r"\addbibresource{{{one}}}")));
    assert!(result.contains(&format!(r"\addbibresource[label=sec]{{{two}}}")));
    assert!(result.contains(r"\addbibresource{local.bib}"));
    assert!(result.contains(r"\verb|\addbibresource{https://unused.example/no.bib}|"));
}

#[test]
fn refuses_ambiguous_or_unapproved_sources_and_conflicting_output() {
    let j = Job::new();
    let hash = digest(BIB);
    j.cache(BIB);
    j.write(
        "pins.json",
        format!(r#"{{"{URL}":"{hash}","{URL}":"{hash}"}}"#),
    );
    j.rejects("duplicate URL");
    j.write("pins.json", json!({URL:"bad"}).to_string());
    j.rejects("invalid SHA-256");
    j.write(
        "pins.json",
        json!({URL:hash,"https://unused.example/data.bib":hash}).to_string(),
    );
    j.rejects("unused bibliography URL");
    j.write("pins.json", json!({URL:hash}).to_string());
    j.write("local.tex", "do not modify");
    j.rejects("refusing to overwrite");
    assert_eq!(
        fs::read_to_string(j.paper.join("local.tex")).unwrap(),
        "do not modify"
    );
    assert!(!j.paper.join("local.biber.json").exists());
    j.write(
        "remote.tex",
        format!(r"\addbibresource[location=remote,glob=true]{{{URL}}}"),
    );
    j.rejects("unsupported remote bibliography option");
}

#[test]
fn invalid_urls_never_reach_dns_even_when_network_is_granted() {
    let j = Job::new();
    for url in [
        "http://books.example/a.bib",
        "https://127.0.0.1/x.bib",
        "https://[::1]/x.bib",
        "https://2130706433/x.bib",
        "https://internal.local/refs.bib",
        "https://a.example:443/x.bib",
        "https://a.example@outside.example/x.bib",
        "https://a.example/../x.bib",
        "https://a.example/x.bib?token=t",
        "https://a.example/a%2Fb.bib",
        "https://a.example/x#anchor",
    ] {
        j.write("pins.json", json!({url:digest(BIB)}).to_string());
        j.write("remote.tex", format!(r"\addbibresource{{{url}}}"));
        let result = Command::new(CLI)
            .current_dir(&j.paper)
            .args([
                "biber-import",
                "remote.tex",
                "--output",
                "local.tex",
                "--pins",
                "pins.json",
                "--allow-network",
            ])
            .output()
            .unwrap();
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success()
                && (error.contains("expected a public")
                    || error.contains("expected an explicit")
                    || error.contains("expected a DNS")),
            "{url}: {error}"
        );
    }
}

#[test]
fn rejects_unsafe_or_invalid_content_even_with_a_matching_hash() {
    let j = Job::new();
    for bytes in [
        b"<!DOCTYPE html>".as_slice(),
        b"\xff",
        b"@article{k,title={Hi}}\0",
        b"@article{k,title={\\input{x}}}",
        b"@preamble{\"hello\"}\n@misc{k,title={A}}",
    ] {
        j.write("pins.json", json!({URL:digest(bytes)}).to_string());
        j.cache(bytes);
        assert!(!j.run().status.success());
    }
    let big = vec![b' '; (4 << 20) + 1];
    j.write("pins.json", json!({URL:digest(&big)}).to_string());
    j.cache(big);
    j.rejects("oversized input");
}

#[cfg(unix)]
#[test]
fn cached_symlinks_are_not_accepted() {
    let j = Job::new();
    let path = j.paper.join(format!("qt-bib-{}.bib", digest(BIB)));
    let other = j.tmp.path().join("outside.bib");
    fs::write(&other, BIB).unwrap();
    std::os::unix::fs::symlink(other, path).unwrap();
    j.rejects("links are not supported");
}

#[test]
fn fake_ip_flag_alone_never_enables_network() {
    let j = Job::new();
    let result = Command::new(CLI)
        .current_dir(&j.paper)
        .args([
            "biber-import",
            "remote.tex",
            "--output",
            "local.tex",
            "--pins",
            "pins.json",
            "--allow-github-fake-ip",
        ])
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("--allow-network"));
    assert!(!j.paper.join("local.tex").exists());
}

#[test]
fn shipped_remote_example_imports_offline_with_both_checkout_line_endings() {
    // The pin covers GitHub's original bytes. Only undo Git's CRLF conversion
    // while preparing this test cache, never for an imported bibliography.
    let bib = include_str!("../examples/journal/refs.bib").replace("\r\n", "\n");
    let source = include_str!("../examples/remote-biber/remote.tex").replace("\r\n", "\n");
    for line_end in ["\n", "\r\n"] {
        let j = Job::new();
        j.write("remote.tex", source.replace('\n', line_end));
        j.write(
            "pins.json",
            include_bytes!("../examples/remote-biber/pins.json"),
        );
        let file = j.cache(&bib);
        let report = j.import();
        assert_eq!(report["sources"][0]["file"], file);
        assert_eq!(report["sources"][0]["sha256"], digest(&bib));
        let local = fs::read_to_string(j.paper.join("local.tex")).unwrap();
        assert!(!local.contains("https://"));
        assert!(local.contains(&format!(r"\addbibresource{{{file}}}")));
        assert!(local.contains(&format!(r"\ifcase\Edition{line_end}")));
        let status = j.status();
        assert_eq!(status["available"], true, "{status}");
        assert_eq!(status["project"]["biber"], true);
        assert_eq!(status["project"]["files"].as_array().unwrap().len(), 2);
    }
}
