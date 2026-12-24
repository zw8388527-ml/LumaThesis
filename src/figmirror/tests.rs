use super::*;
use tempfile::tempdir;

const REVIEW: &str = "review/review-data.json";

#[test]
fn invalid_second_report_preserves_existing_or_absent_ranking() -> Result<()> {
    for invalid in [r#"{"engine":"other"}"#, "bad json"] {
        let dir = tempdir()?;
        let job = dir.path();
        fs::create_dir(job.join("review"))?;
        let ranking = job.join("ranking.json");
        let review = job.join(REVIEW);
        fs::write(&review, invalid)?;
        for existed in [false, true] {
            let old = json!({"engine":ENGINE, "old":true}).to_string();
            if existed {
                fs::write(&ranking, &old)?;
            }
            assert!(write_reports(job, &json!({"engine":ENGINE})).is_err());
            if existed {
                assert_eq!(fs::read_to_string(&ranking)?, old);
            } else {
                assert!(!ranking.exists());
            }
            assert_eq!(fs::read_to_string(&review)?, invalid);
        }
    }
    Ok(())
}

#[test]
fn second_commit_failure_restores_overwritten_or_removes_new_ranking() -> Result<()> {
    for existed in [false, true] {
        let dir = tempdir()?;
        let job = dir.path().canonicalize()?;
        let old = json!({"engine":ENGINE, "old":true});
        if existed {
            write_reports(&job, &old)?;
        }
        publication::fail_commit_at(&dir, REVIEW);
        let err = write_reports(&job, &json!({"engine":ENGINE, "new":true})).unwrap_err();
        assert!(
            err.to_string().contains("injected commit failure after 1 "),
            "{err}"
        );
        if existed {
            let bytes = serde_json::to_string_pretty(&old)? + "\n";
            for name in ["ranking.json", REVIEW] {
                assert_eq!(fs::read_to_string(job.join(name))?, bytes);
            }
            assert_eq!(fs::read_dir(job.join("review"))?.count(), 1);
            assert_eq!(fs::read_dir(job)?.count(), 2);
        } else {
            assert_eq!(fs::read_dir(job)?.count(), 0);
        }
    }
    Ok(())
}

#[test]
fn report_pair_is_created_and_replaced_together() -> Result<()> {
    let dir = tempdir()?;
    let job = dir.path();
    for version in [1, 2] {
        let value = json!({"engine":ENGINE,"version":version});
        write_reports(job, &value)?;
        let bytes = fs::read(job.join("ranking.json"))?;
        assert_eq!(serde_json::from_slice::<V>(&bytes)?, value);
        assert_eq!(fs::read(job.join(REVIEW))?, bytes);
    }
    Ok(())
}

#[test]
fn second_report_cannot_be_a_link() -> Result<()> {
    let dir = tempdir()?;
    let job = dir.path();
    let old = json!({"engine":ENGINE,"old":true});
    let new = json!({"engine":ENGINE,"new":true});
    write_reports(job, &old)?;
    let other = job.join("other");
    fs::rename(job.join(REVIEW), &other)?;
    fs::hard_link(&other, job.join(REVIEW))?;
    assert!(write_reports(job, &new).is_err());
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        fs::remove_file(job.join(REVIEW))?;
        symlink("missing", job.join(REVIEW))?;
        assert!(write_reports(job, &new).is_err());
        assert!(job.join(REVIEW).is_symlink());
        fs::remove_file(job.join(REVIEW))?;
        fs::rename(job.join("review"), job.join("actual"))?;
        symlink("actual", job.join("review"))?;
        assert!(write_reports(job, &new).is_err());
        assert!(!job.join(REVIEW).exists());
    }
    assert_eq!(read_json(job, "ranking.json")?, old);
    assert_eq!(fs::read(other)?, fs::read(job.join("ranking.json"))?);
    Ok(())
}
