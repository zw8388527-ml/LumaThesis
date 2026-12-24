use super::*;
use tempfile::{TempDir, tempdir};

fn args(dir: &TempDir) -> Args {
    Args {
        source: dir.path().join("paper.md"),
        output_dir: dir.path().join("out"),
        source_format: "markdown".into(),
        engine: "auto".into(),
        formats: vec!["docx".into(), "tex".into()],
        pdf_engine: "auto".into(),
        pandoc: dir.path().join("unused-pandoc"),
        reference_doc: None,
        bibliography: None,
        csl: None,
        metadata_file: None,
        template: None,
        lua_filter: Vec::new(),
    }
}

fn png(width: u32) -> Vec<u8> {
    resvg::tiny_skia::Pixmap::new(width, 1)
        .unwrap()
        .encode_png()
        .unwrap()
}

fn asset(data: &[u8]) -> String {
    format!("assets/{:x}.png", Sha256::digest(data))
}

#[test]
fn report_protects_json_and_every_layout_input_before_conversion() -> Result<()> {
    for kind in [
        "json",
        "reference",
        "metadata",
        "csl",
        "bibliography",
        "template",
        "filter",
    ] {
        let dir = tempdir()?;
        let mut a = args(&dir);
        let out = a.output_dir.clone();
        fs::create_dir(&out)?;
        let report = out.join(surface::REPORT);
        fs::write(&report, b"original")?;
        fs::write(&a.source, "Draft")?;
        fs::write(&a.pandoc, "must not run")?;
        match kind {
            "json" => {
                a.source_format = kind.into();
                a.source = report.clone();
            }
            "reference" => a.reference_doc = Some(report.clone()),
            "metadata" => a.metadata_file = Some(report.clone()),
            "csl" => a.csl = Some(report.clone()),
            "bibliography" => a.bibliography = Some(report.clone()),
            "template" => a.template = Some(report.clone()),
            "filter" => a.lua_filter = vec![a.source.clone(), report.clone()],
            _ => unreachable!(),
        }
        let err = run(a).unwrap_err();
        assert!(err.to_string().contains("overwrite input"), "{kind}: {err}");
        assert_eq!(fs::read(report)?, b"original");
        assert_eq!(fs::read_dir(out)?.count(), 1);
    }
    Ok(())
}

#[test]
fn primary_and_implicit_pdf_outputs_protect_inputs() -> Result<()> {
    for name in [
        "paper.semantic.json",
        "paper.docx",
        "paper.tex",
        "paper.pdf",
    ] {
        let dir = tempdir()?;
        let mut a = args(&dir);
        a.formats = vec!["pdf".into()];
        a.pdf_engine = if name.ends_with("docx") {
            "soffice"
        } else {
            "xelatex"
        }
        .into();
        let out = a.output_dir.clone();
        fs::create_dir(&out)?;
        let input = out.join(name);
        fs::write(&input, "keep")?;
        fs::write(&a.source, "Draft")?;
        fs::write(&a.pandoc, "must not run")?;
        a.metadata_file = Some(input.clone());
        assert!(run(a).unwrap_err().to_string().contains("overwrite input"));
        assert_eq!(fs::read(input)?, b"keep");
        assert_eq!(fs::read_dir(out)?.count(), 1);
    }
    Ok(())
}

#[test]
fn existing_image_input_cannot_be_reused_as_an_output() -> Result<()> {
    for name in [asset(&png(1)), surface::REPORT.into(), "paper.tex".into()] {
        let dir = tempdir()?;
        let a = args(&dir);
        let out = a.output_dir.clone();
        fs::create_dir_all(out.join("assets"))?;
        let image = out.join(&name);
        fs::write(&image, png(1))?;
        fs::write(&a.source, format!("# Draft\n\n![Plot](out/{name})"))?;
        assert!(run(a).unwrap_err().to_string().contains("overwrite input"));
        assert_eq!(fs::read(image)?, png(1));
        assert!(!out.join("paper.semantic.json").exists());
        assert!(!out.join("paper.docx").exists());
        assert_eq!(
            fs::read_dir(out.join("assets"))?.count(),
            usize::from(name.starts_with("assets/"))
        );
    }
    Ok(())
}

#[test]
fn conflicting_later_asset_does_not_publish_an_earlier_one() -> Result<()> {
    let dir = tempdir()?;
    let a = args(&dir);
    let out = a.output_dir.clone();
    fs::create_dir_all(out.join("assets"))?;
    fs::write(dir.path().join("one.png"), png(1))?;
    fs::write(dir.path().join("two.png"), png(2))?;
    fs::write(&a.source, "# Test\n\n![One](one.png)\n\n![Two](two.png)")?;
    let mut assets = [asset(&png(1)), asset(&png(2))];
    assets.sort();
    fs::write(out.join(&assets[1]), b"keep")?;
    assert!(run(a).unwrap_err().to_string().contains("asset conflicts"));
    assert_eq!(fs::read(out.join(&assets[1]))?, b"keep");
    assert!(!out.join(&assets[0]).exists());
    assert_eq!(fs::read_dir(out)?.count(), 1);
    Ok(())
}

#[test]
fn late_report_failure_rolls_back_replacements_creations_and_assets() -> Result<()> {
    let dir = tempdir()?;
    let a = args(&dir);
    let out = a.output_dir.clone();
    fs::create_dir(&out)?;
    fs::write(dir.path().join("plot.png"), png(1))?;
    fs::write(&a.source, "# Draft\n\n![Plot](plot.png)")?;
    let old = ["paper.semantic.json", "paper.tex", surface::REPORT];
    for name in old {
        fs::write(out.join(name), name)?;
    }
    publication::fail_commit_at(&dir, "out/publication_surface_check.md");
    let err = run(a).unwrap_err();
    assert!(
        err.to_string().contains("injected commit failure after 4 "),
        "{err}"
    );
    for name in old {
        assert_eq!(fs::read_to_string(out.join(name))?, name);
    }
    assert!(!out.join("paper.docx").exists());
    assert!(!out.join("assets").exists());
    assert_eq!(fs::read_dir(&out)?.count(), old.len());
    assert_eq!(fs::read(dir.path().join("plot.png"))?, png(1));
    Ok(())
}

#[test]
fn late_failure_removes_new_documents_and_keeps_reused_assets() -> Result<()> {
    let dir = tempdir()?;
    let a = args(&dir);
    let out = a.output_dir.clone();
    fs::create_dir_all(out.join("assets"))?;
    fs::write(dir.path().join("plot.png"), png(1))?;
    fs::write(out.join(asset(&png(1))), png(1))?;
    fs::write(&a.source, "# Draft\n\n![Plot](plot.png)")?;
    publication::fail_commit_at(&dir, "out/paper.tex");
    let err = run(a).unwrap_err();
    assert!(
        err.to_string().contains("injected commit failure after 2 "),
        "{err}"
    );
    assert_eq!(fs::read_dir(&out)?.count(), 1);
    assert_eq!(fs::read(out.join(asset(&png(1))))?, png(1));
    Ok(())
}

#[test]
fn successful_reexport_reuses_asset_and_reports_published_paths_and_findings() -> Result<()> {
    let dir = tempdir()?;
    let a = args(&dir);
    let out = a.output_dir.clone();
    fs::write(dir.path().join("plot.png"), png(1))?;
    fs::write(&a.source, "# Test\n\n![Plot](plot.png)")?;
    assert!(run(a)?);
    let out = out.canonicalize()?;
    fs::write(
        args(&dir).source,
        "# Updated\n\n[claim: C42]\n\n![Plot](plot.png)",
    )?;
    assert!(!run(args(&dir))?);
    let report = fs::read_to_string(out.join(surface::REPORT))?;
    assert!(report.contains("Status: FAIL"));
    for name in ["paper.docx", "paper.tex"] {
        let path = out.join(name);
        assert!(report.contains(&format!("- {}\n", path.display())));
        assert!(report.contains(&format!("{}: ", path.display())));
        assert!(text(&path)?.contains("Updated"));
    }
    assert_eq!(fs::read(out.join(asset(&png(1))))?, png(1));
    assert_eq!(fs::read_dir(out.join("assets"))?.count(), 1);
    assert_eq!(fs::read_dir(out)?.count(), 5);
    Ok(())
}
