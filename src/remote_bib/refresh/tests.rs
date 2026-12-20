//! Feed deterministic responses into exactly the same transaction as HTTPS.
use super::*;
use tempfile::TempDir;

const A: &str = "https://bib.example/a.bib";
const B: &str = "https://bib.example/b.bib";
const FIRST: &str = "@misc{one, title={First},year=2024}";
const LATER: &str = r#"@string{demo = "Later"}
@comment{context}
@misc(one, title=demo # " {and} more",year = 2025,)
% a newly published entry
@book{new, title = {Example {B}ook}}"#;
const SECOND: &str = "@misc{two,title={Second}}";

fn setup(multiple: bool) -> Result<(TempDir, Refresh)> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let cfg = Refresh {
        input: dir.join("remote.tex"),
        pins: dir.join("pins.json"),
        output: dir.join("local.tex"),
        allow_network: true,
        follow_updates: true,
        allow_github_fake_ip: false,
        restore: None,
        rebuild: false,
        allow_engine: false,
        include: vec![],
    };
    let mut source = String::new();
    let mut approved = Pins::new();
    for (url, data) in [(A, FIRST), (B, SECOND)] {
        let h = sha(data.as_bytes());
        fs::write(dir.join(filename(&h)), data)?;
        source.push_str(&format!("\\addbibresource[location=remote]{{{url}}}\n"));
        approved.insert(url.to_owned(), h);
        if !multiple {
            break;
        }
    }
    fs::write(&cfg.input, source)?;
    fs::write(&cfg.pins, serde_json::to_vec(&approved)?)?;
    Import {
        input: cfg.input.clone(),
        output: cfg.output.clone(),
        pins: cfg.pins.clone(),
        allow_network: false,
        allow_github_fake_ip: false,
    }
    .run()?;
    Ok((tmp, cfg))
}

#[test]
fn old_receipts_are_immutable_across_reimport_updates_and_restore() -> Result<()> {
    let (_dir, mut cfg) = setup(false)?;
    let path = cfg.output.with_extension("biber.json");
    let mut first = receipt(&path)?;
    first["contract"] = json!(prior_import());
    let baseline = serde_json::to_string_pretty(&first)? + "\n";
    fs::write(&path, &baseline)?;
    let reimport = || {
        Import {
            input: cfg.input.clone(),
            output: cfg.output.clone(),
            pins: cfg.pins.clone(),
            allow_network: false,
            allow_github_fake_ip: false,
        }
        .run()
    };
    reimport()?;
    assert_eq!(fs::read_to_string(&path)?, baseline);
    fs::write(&path, baseline.replace("biber-import/1", "biber-import/2"))?;
    assert!(reimport().is_err());
    assert!(cfg.session().is_err());
    fs::write(&path, &baseline)?;

    let generation = cfg.session()?.step(|_| Ok(LATER.into()))?;
    let id = generation["revision"].as_str().unwrap();
    let history = cfg.output.with_extension(format!("biber.{id}.json"));
    let mut second = receipt(&history)?;
    assert_eq!(second["contract"], IMPORT);
    // Simulate a revision issued before the upgrade.
    second["contract"] = json!(prior_import());
    let old_history = serde_json::to_string_pretty(&second)? + "\n";
    fs::write(&history, &old_history)?;
    let session = cfg.session()?;
    session.fingerprint()?;
    assert_eq!(session.step(|_| Ok(LATER.into()))?["status"], "unchanged");
    let update = session.step(|_| Ok(LATER.replace("2025", "2026").into_bytes()))?;
    let latest = cfg.output.with_extension(format!(
        "biber.{}.json",
        update["revision"].as_str().unwrap()
    ));
    assert_eq!(receipt(&latest)?["contract"], IMPORT);
    drop(session);
    cfg.allow_network = false;
    cfg.follow_updates = false;
    cfg.restore = Some(id.to_owned());
    let before = fs::read(&cfg.output)?;
    second["sources"][0]["bytes"] = json!(0);
    fs::write(&history, serde_json::to_vec(&second)?)?;
    assert!(cfg.session()?.run().is_err());
    assert_eq!(fs::read(&cfg.output)?, before);
    fs::write(&history, &old_history)?;
    assert_eq!(cfg.session()?.run()?["revision"], id);
    cfg.restore = Some(first["output_sha256"].as_str().unwrap().to_owned());
    assert_eq!(cfg.session()?.run()?["status"], "restored");
    assert_eq!(fs::read_to_string(&path)?, baseline);
    assert_eq!(fs::read_to_string(&history)?, old_history);
    Ok(())
}

#[test]
fn pinned_mode_compares_even_cached_data_and_honours_explicit_repin() -> Result<()> {
    let (_dir, mut cfg) = setup(false)?;
    cfg.follow_updates = false;
    let old = fs::read(&cfg.output)?;
    let check = cfg.session()?;
    let same = check.step(|url| {
        assert_eq!(url, A);
        Ok(FIRST.into())
    })?;
    assert_eq!(same["status"], "unchanged");
    let err = check.step(|_| Ok(LATER.into())).unwrap_err();
    assert!(err.to_string().contains("SHA-256"));
    assert_eq!(fs::read(&cfg.output)?, old);
    fs::write(&cfg.pins, json!({A:sha(LATER.as_bytes())}).to_string())?;
    assert!(check.step(|_| panic!("changed authorization")).is_err());
    drop(check);
    let approved = cfg.session()?.step(|_| Ok(LATER.into()))?;
    assert_eq!(approved["status"], "updated");
    assert_eq!(approved["matches_pins"], true);
    Ok(())
}

#[test]
fn new_generation_is_idempotent_and_reversible_even_after_a_corrupt_snapshot() -> Result<()> {
    let (_dir, mut cfg) = setup(false)?;
    let old = fs::read(&cfg.output)?;
    let session = cfg.session()?;
    assert!(cfg.session().is_err(), "sessions must exclude each other");
    let new = session.step(|_| Ok(LATER.into()))?;
    assert_eq!(new["status"], "updated");
    assert_eq!(new["matches_pins"], false);
    assert_eq!(new["key_count"], 2);
    assert_eq!(new["previous_revision"], sha(&old));
    let updated = fs::read(&cfg.output)?;
    assert_eq!(new["revision"], sha(&updated));
    assert_eq!(session.step(|_| Ok(LATER.into()))?["status"], "unchanged");

    // An interrupted activation can leave all immutable files on disk with the
    // old TeX still active. Retrying uses them without overwriting anything.
    fs::write(&cfg.output, &old)?;
    assert_eq!(session.step(|_| Ok(LATER.into()))?["status"], "updated");
    assert_eq!(fs::read(&cfg.output)?, updated);
    drop(session);
    cfg.allow_network = false;
    cfg.follow_updates = false;
    let checked = cfg.session()?.step(|_| panic!("offline"))?;
    assert_eq!(checked["status"], "verified");
    assert_eq!(checked["revision"], new["revision"]);
    cfg.restore = Some(sha(&old));
    assert_eq!(cfg.session()?.run()?["status"], "restored");
    assert_eq!(fs::read(&cfg.output)?, old);
    cfg.restore = Some(sha(&updated));
    cfg.session()?.run()?;
    assert_eq!(fs::read(&cfg.output)?, updated);

    fs::write(
        _dir.path().join(filename(&sha(LATER.as_bytes()))),
        "damaged",
    )?;
    cfg.restore = None;
    assert!(cfg.session()?.run().is_err());
    cfg.restore = Some(sha(&old));
    cfg.session()?.run()?;
    assert_eq!(fs::read(&cfg.output)?, old);
    Ok(())
}

#[test]
fn rejected_fetches_never_publish_a_partial_version() -> Result<()> {
    let (dir, cfg) = setup(true)?;
    let old = fs::read(&cfg.output)?;
    let locked = cfg.session()?;
    for bad in [
        "@misc{two,title={Truncated}",
        "@misc{two, NOT_A_FIELD}",
        "@misc{two,}",
        "@misc{two,title={duplicate},TITLE={x}}",
        "@misc{two,title={x}} @book{new,title={duplicate key}}",
        "@misc{two,title={x}} @misc{two,title={repeat}}",
        "@misc{two,title={\\input{more}}}",
        "@misc{two,title={x}} @preamble{bad}",
        "@misc{gone,title={missing old key}}",
        "@misc{two,title={x}}\n<html>spoof",
        "timeout",
    ] {
        let attempt = locked.step(|url| {
            if url == A {
                return Ok(LATER.into());
            }
            assert_eq!(url, B);
            if bad == "timeout" {
                bail!("network error")
            }
            Ok(bad.into())
        });
        assert!(attempt.is_err(), "{bad}");
        assert_eq!(fs::read(&cfg.output)?, old);
        assert!(!dir.path().join(filename(&sha(LATER.as_bytes()))).exists());
    }
    let good = locked.step(|url| Ok(if url == A { LATER } else { SECOND }.into()))?;
    assert_eq!(good["status"], "updated");
    assert_eq!(good["key_count"], 3);
    Ok(())
}

#[test]
fn local_edits_during_download_are_not_overwritten() -> Result<()> {
    let (_dir, cfg) = setup(false)?;
    let session = cfg.session()?;
    let result = session.step(|_| {
        fs::write(&cfg.output, "edited")?;
        Ok(LATER.into())
    });
    assert!(result.is_err());
    assert_eq!(fs::read(&cfg.output)?, b"edited");
    assert!(session.step(|_| panic!("local changes")).is_err());
    Ok(())
}

#[test]
fn watching_from_an_explicitly_repinned_baseline_continues_after_new_revisions() -> Result<()> {
    let (_tmp, cfg) = setup(false)?;
    let later = sha(LATER.as_bytes());
    fs::write(&cfg.pins, json!({A:later}).to_string())?;
    assert!(cfg.session().is_err()); // not the initial or active set
    let mut approved = cfg.clone();
    approved.follow_updates = false;
    approved.session()?.step(|_| Ok(LATER.into()))?;
    let watching = cfg.session()?;
    for year in ["2026", "2027"] {
        let body = LATER.replace("2025", year);
        let response = watching.step(|_| Ok(body.clone().into_bytes()))?;
        assert_eq!(response["status"], "updated");
        assert_eq!(response["sources"][0]["sha256"], sha(body.as_bytes()));
        assert_eq!(response["matches_pins"], false);
    }
    Ok(())
}

#[test]
fn worker_startup_binds_pins_and_revision_and_stop_prevents_activation() -> Result<()> {
    let (_tmp, cfg) = setup(false)?;
    let old = fs::read(&cfg.output)?;
    let session = cfg.session()?;
    let fingerprint = session.fingerprint()?;
    let stopped = std::cell::Cell::new(false);
    let err = session
        .checked_step(
            |_| {
                stopped.set(true);
                Ok(LATER.into())
            },
            || {
                ensure!(!stopped.get(), "stop request");
                Ok(())
            },
        )
        .unwrap_err();
    assert_eq!(err.to_string(), "stop request");
    assert_eq!(fs::read(&cfg.output)?, old);
    assert_eq!(session.fingerprint()?, fingerprint);
    session.step(|_| Ok(LATER.into()))?;
    let current = session.fingerprint()?;
    assert_ne!(current, fingerprint);
    fs::write(&cfg.pins, json!({A:sha(LATER.as_bytes())}).to_string())?;
    assert!(session.fingerprint().is_err());
    drop(session);
    assert_ne!(cfg.session()?.fingerprint()?, current);
    Ok(())
}

#[test]
fn stop_between_sources_skips_the_next_request() -> Result<()> {
    let (_dir, cfg) = setup(true)?;
    let old = fs::read(&cfg.output)?;
    let stop = std::cell::Cell::new(false);
    let result = cfg.session()?.checked_step(
        |url| {
            assert_eq!(url, A);
            stop.set(true);
            Ok(LATER.into())
        },
        || {
            ensure!(!stop.get(), "stop request");
            Ok(())
        },
    );
    assert!(result.is_err());
    assert_eq!(fs::read(&cfg.output)?, old);
    Ok(())
}

#[test]
fn changed_extra_sources_are_detected_before_any_request() -> Result<()> {
    let (tmp, mut cfg) = setup(false)?;
    cfg.rebuild = true;
    cfg.allow_engine = true;
    cfg.include = vec!["methods.tex".into()];
    let child = tmp.path().join("methods.tex");
    fs::write(&child, "Reviewed.")?;
    let session = cfg.session()?;
    let old = fs::read(&cfg.output)?;
    let before = session.fingerprint()?;
    fs::write(&child, "Unreviewed.")?;
    assert!(session.fingerprint().is_err());
    let error = session
        .step(|_| panic!("must not access network"))
        .unwrap_err();
    assert!(error.to_string().contains("dependency changed"));
    assert_eq!(fs::read(&cfg.output)?, old);
    drop(session);
    assert_ne!(cfg.session()?.fingerprint()?, before);
    Ok(())
}

#[test]
fn rejected_build_never_activates_a_new_version() -> Result<()> {
    let (tmp, mut cfg) = setup(false)?;
    cfg.rebuild = true;
    cfg.allow_engine = true;
    cfg.include = vec!["extra.tex".into()];
    fs::write(tmp.path().join("extra.tex"), r"\write18{test}")?;
    let old = fs::read(&cfg.output)?;
    let session = cfg.session()?;
    let error = session.step(|_| Ok(LATER.into())).unwrap_err();
    assert!(
        format!("{error:#}").contains("unsupported I/O"),
        "{error:#}"
    );
    assert_eq!(fs::read(&cfg.output)?, old);
    assert!(!fs::read_dir(tmp.path())?.any(|p| {
        p.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("qt-build-")
    }));
    session.fingerprint()?;
    Ok(())
}
