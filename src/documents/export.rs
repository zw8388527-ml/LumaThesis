use super::{latex, native, surface, text, word};
use crate::publication;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[cfg(test)]
mod tests;

#[derive(clap::Args)]
pub struct Args {
    source: PathBuf,
    #[arg(long,default_value="markdown",value_parser=["markdown","latex","json"])]
    source_format: String,
    #[arg(long)]
    output_dir: PathBuf,
    /// Native handles common Markdown. Pandoc 3+ handles CSL, templates and alternate input formats.
    #[arg(long,default_value="auto",value_parser=["auto","native","pandoc"])]
    engine: String,
    #[arg(long)]
    bibliography: Option<PathBuf>,
    #[arg(long)]
    csl: Option<PathBuf>,
    #[arg(long)]
    reference_doc: Option<PathBuf>,
    #[arg(long)]
    metadata_file: Option<PathBuf>,
    #[arg(long)]
    template: Option<PathBuf>,
    /// Trusted local Pandoc layout filters. These execute code.
    #[arg(long)]
    lua_filter: Vec<PathBuf>,
    #[arg(long, default_value = "pandoc")]
    pandoc: PathBuf,
    /// Use LibreOffice for a Word reading copy, or compile TeX with a local engine.
    #[arg(long,default_value="auto",value_parser=["auto","soffice","tectonic","xelatex","lualatex","pdflatex"])]
    pdf_engine: String,
    #[arg(long,num_args=1..,value_delimiter=',',value_parser=["tex","docx","pdf"],default_values=["docx","tex"])]
    formats: Vec<String>,
}
fn call(cmd: &mut Command) -> Result<Vec<u8>> {
    let name = cmd.get_program().to_string_lossy().into_owned();
    let fontconfig = crate::fontconfig::prepare(&name, cmd)?;
    let output = cmd.output().with_context(|| {
        format!("Could not run {name}. Check that the requested tool is installed.")
    })?;
    let err = String::from_utf8_lossy(&output.stderr);
    ensure!(
        output.status.success(),
        "{name} failed: {err}\n{}",
        String::from_utf8_lossy(&output.stdout)
            .chars()
            .rev()
            .take(2000)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<String>()
    );
    ensure!(
        !(err.to_lowercase().contains("citation") && err.to_lowercase().contains("not found")),
        "Unresolved bibliography citation: {err}"
    );
    if fontconfig.is_some() {
        crate::fontconfig::verify(&err)?;
    }
    if !err.is_empty() {
        eprint!("{err}");
    }
    Ok(output.stdout)
}
fn local_assets(
    node: &mut Value,
    base: &Path,
    out: &Path,
    inputs: &mut Vec<PathBuf>,
) -> Result<()> {
    if node.get("t").and_then(Value::as_str) == Some("Image") {
        let location = node
            .pointer("/c/2/0")
            .and_then(Value::as_str)
            .context("Missing Pandoc image path")?;
        let path = base
            .join(location.replace("%20", " "))
            .canonicalize()
            .with_context(|| format!("Use a local image: {location}"))?;
        ensure!(
            path.starts_with(base) && path.is_file(),
            "Images must stay inside source directory"
        );
        let ext = path
            .extension()
            .and_then(|x| x.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        ensure!(
            matches!(
                ext.as_str(),
                "jpeg" | "jpg" | "png" | "svg" | "pdf" | "eps" | "tiff" | "tif" | "webp" | "gif"
            ),
            "Unknown image extension {ext}"
        );
        let data = fs::read(&path)?;
        inputs.push(path);
        let rel = format!("assets/{:x}.{ext}", Sha256::digest(&data));
        fs::create_dir_all(out.join("assets"))?;
        fs::write(out.join(&rel), data)?;
        node["c"][2][0] = json!(rel);
    }
    match node {
        Value::Object(o) => {
            for v in o.values_mut() {
                local_assets(v, base, out, inputs)?;
            }
        }
        Value::Array(a) => {
            for v in a {
                local_assets(v, base, out, inputs)?;
            }
        }
        _ => (),
    }
    Ok(())
}
struct Build<'a> {
    source: &'a Path,
    base: &'a Path,
    stage: &'a Path,
    stem: &'a str,
    docx: bool,
    tex: bool,
}
impl Build<'_> {
    fn path(&self, ext: &str) -> PathBuf {
        self.stage.join(format!("{}.{ext}", self.stem))
    }
    fn pandoc(&self, a: &Args, inputs: &mut Vec<PathBuf>) -> Result<()> {
        let filter = self.stage.join("refs.lua");
        fs::write(&filter, include_str!("manuscript_refs.lua"))?;
        let engine = if a.pandoc.components().count() > 1 {
            a.pandoc.canonicalize()?
        } else {
            a.pandoc.clone()
        };
        let mut cmd = Command::new(&engine);
        cmd.current_dir(self.base)
            .arg(self.source)
            .args(["--from", &a.source_format, "--to", "json", "--lua-filter"])
            .arg(&filter);
        if a.bibliography.is_some() || a.csl.is_some() {
            cmd.args(["--citeproc", "--metadata", "link-citations=true"]);
        }
        for (key, path) in [
            ("--bibliography", &a.bibliography),
            ("--csl", &a.csl),
            ("--metadata-file", &a.metadata_file),
        ] {
            if let Some(p) = path {
                cmd.arg(key).arg(p.canonicalize()?);
            }
        }
        let mut ast: Value = serde_json::from_slice(&call(&mut cmd)?)?;
        local_assets(&mut ast, self.base, self.stage, inputs)?;
        let semantic = self.path("semantic.json");
        fs::write(&semantic, serde_json::to_vec(&ast)?)?;
        if self.tex
            && let Some(path) = &a.template
        {
            let mut probe = ast.clone();
            let tag = format!("LumaThesisProbe{}", uuid::Uuid::new_v4().simple());
            probe["blocks"] = json!([{"t":"Plain","c":[{"t":"Str","c":tag}]}]);
            let input = self.stage.join("probe.json");
            fs::write(&input, serde_json::to_vec(&probe)?)?;
            let bytes = call(
                Command::new(&engine)
                    .arg(input)
                    .args(["--from=json", "--to=latex", "--standalone", "--template"])
                    .arg(path),
            )?;
            ensure!(
                String::from_utf8_lossy(&bytes).contains(&tag),
                "Template does not render manuscript body"
            );
        }
        for (enabled, ext, writer, layout, option) in [
            (
                self.docx,
                "docx",
                "docx",
                &a.reference_doc,
                "--reference-doc",
            ),
            (self.tex, "tex", "latex", &a.template, "--template"),
        ] {
            if !enabled {
                continue;
            }
            let mut write = Command::new(&engine);
            write.current_dir(self.stage);
            if ext == "docx" {
                let mut word = ast.clone();
                if let Some(meta) = word["meta"].as_object_mut() {
                    meta.remove("bibliography");
                    meta.remove("csl");
                }
                let path = self.stage.join("word.json");
                fs::write(&path, serde_json::to_vec(&word)?)?;
                write.arg(path);
            } else {
                write.arg(&semantic);
            }
            write
                .args([
                    "--from",
                    "json",
                    "--to",
                    writer,
                    "--standalone",
                    "--lua-filter",
                ])
                .arg(&filter);
            for f in &a.lua_filter {
                write.arg("--lua-filter").arg(f.canonicalize()?);
            }
            if let Some(p) = layout {
                write.arg(option).arg(p.canonicalize()?);
            }
            call(write.arg("-o").arg(self.path(ext)))?;
        }
        Ok(())
    }
    fn pdf(&self, engine: &str) -> Result<Vec<String>> {
        let mut warnings = Vec::new();
        match engine {
            "soffice" => {
                let profile = self.stage.join("office-profile");
                let folder = profile
                    .to_string_lossy()
                    .replace('\\', "/")
                    .replace('%', "%25")
                    .replace(' ', "%20")
                    .replace('#', "%23");
                let prefix = if cfg!(windows) { "file:///" } else { "file://" };
                call(
                    Command::new("soffice")
                        .arg(format!("-env:UserInstallation={prefix}{folder}"))
                        .args(["--headless", "--convert-to", "pdf", "--outdir"])
                        .arg(self.stage)
                        .arg(self.path("docx")),
                )?;
            }
            "tectonic" => {
                call(
                    Command::new(engine)
                        .current_dir(self.stage)
                        .args(["--untrusted", "--only-cached", "--keep-logs"])
                        .arg(self.path("tex")),
                )?;
            }
            _ => {
                for _ in 0..2 {
                    call(
                        Command::new(engine)
                            .current_dir(self.stage)
                            .args([
                                "-no-shell-escape",
                                "-interaction=nonstopmode",
                                "-halt-on-error",
                                "-file-line-error",
                            ])
                            .arg(self.path("tex")),
                    )?;
                }
            }
        }
        ensure!(
            self.path("pdf").is_file(),
            "PDF engine did not produce a reading copy"
        );
        if self.path("log").is_file() {
            let log = text(&self.path("log"))?;
            ensure!(
                !log.contains("There were undefined references"),
                "Unresolved PDF references"
            );
            warnings.extend(
                log.lines()
                    .filter(|l| l.contains("Missing character:"))
                    .map(str::to_owned),
            );
        }
        Ok(warnings)
    }
}
pub(super) fn run(a: Args) -> Result<bool> {
    let source = a.source.canonicalize()?;
    let base = source.parent().context("No source directory")?;
    let stem = source
        .file_stem()
        .and_then(|s| s.to_str())
        .context("Invalid source filename")?;
    ensure!(
        source.is_file() && !stem.starts_with('-'),
        "Use an ordinary manuscript filename"
    );
    let has = |ext: &str| a.formats.iter().any(|x| x == ext);
    let native = a.engine != "pandoc"
        && a.source_format == "markdown"
        && a.csl.is_none()
        && a.bibliography.is_none()
        && a.reference_doc.is_none()
        && a.template.is_none()
        && a.metadata_file.is_none()
        && a.lua_filter.is_empty();
    ensure!(
        a.engine != "native" || native,
        "Pandoc is required for this source format or layout"
    );
    let pdf_engine = match a.pdf_engine.as_str() {
        "auto" if native => "soffice",
        "auto" => "xelatex",
        s => s,
    };
    let docx = has("docx") || has("pdf") && pdf_engine == "soffice";
    let tex = has("tex") || has("pdf") && pdf_engine != "soffice";
    let mut outputs = vec![("semantic", "semantic.json")];
    if docx {
        outputs.push(("docx", "docx"));
    }
    if tex {
        outputs.push(("tex", "tex"));
    }
    if has("pdf") {
        outputs.push(("pdf", "pdf"));
    }
    let mut inputs = vec![source.clone()];
    for p in [
        &a.reference_doc,
        &a.metadata_file,
        &a.csl,
        &a.bibliography,
        &a.template,
    ]
    .into_iter()
    .flatten()
    .chain(&a.lua_filter)
    {
        inputs.push(p.canonicalize()?);
    }
    if !native && a.pandoc.components().count() > 1 {
        inputs.push(a.pandoc.canonicalize()?);
    }
    let mut names: Vec<PathBuf> = outputs
        .iter()
        .map(|(_, ext)| PathBuf::from(format!("{stem}.{ext}")))
        .collect();
    names.push(surface::REPORT.into());
    publication::preflight(&a.output_dir, &names, &inputs)?;

    fs::create_dir_all(&a.output_dir)?;
    let out = a.output_dir.canonicalize()?;
    let stage = tempfile::tempdir_in(&out)?;
    let build = Build {
        source: &source,
        base,
        stage: stage.path(),
        stem,
        docx,
        tex,
    };
    let mut paths = json!({
        "engine": if native { "native" } else { "pandoc" },
        "source_sha256": crate::sha(&source)?,
    });
    if native {
        native::write(
            &text(&source)?,
            base,
            stage.path(),
            stem,
            docx,
            tex,
            &mut inputs,
        )?;
    } else {
        build.pandoc(&a, &mut inputs)?;
    }
    let mut findings = Vec::new();
    if docx {
        let file = build.path("docx");
        ensure!(
            !word::extract(&file)?.trim().is_empty(),
            "Generated DOCX has no visible text"
        );
    }
    if tex {
        let file = build.path("tex");
        let diagnostics = latex::check(&file, &text(&file)?, None, false);
        findings.extend(
            diagnostics
                .iter()
                .filter(|d| {
                    matches!(
                        d.check,
                        "serialized-command"
                            | "label"
                            | "reference"
                            | "link-destination"
                            | "citation-linkage"
                    ) && d.severity == "error"
                })
                .map(|d| d.message.clone()),
        );
        paths["tex_diagnostics"] = json!(diagnostics);
    }
    if has("pdf") {
        paths["pdf_engine"] = json!(pdf_engine);
        findings.extend(build.pdf(pdf_engine)?);
    }
    // Image inputs and content-addressed outputs are known only after conversion.
    // Even an identical, reusable asset must not alias an input.
    let assets = stage.path().join("assets");
    let mut products = Vec::new();
    if publication::directory_exists(&assets)? {
        for entry in fs::read_dir(&assets)? {
            let entry = entry?;
            ensure!(entry.file_type()?.is_file(), "Invalid staged asset");
            products.push(Path::new("assets").join(entry.file_name()));
        }
        products.sort();
    }
    products.extend(names);
    publication::preflight(&out, &products, &inputs)?;
    let mut publish = Vec::new();
    for name in products {
        let dest = out.join(&name);
        if name.starts_with("assets") && dest.try_exists()? {
            ensure!(
                fs::read(&dest)? == fs::read(stage.path().join(&name))?,
                "Existing asset conflicts with export"
            );
        } else {
            publish.push(name);
        }
    }

    let mut generated = Vec::new();
    for (key, ext) in outputs {
        let file = build.path(ext);
        let dest = out.join(format!("{stem}.{ext}"));
        paths[key] = json!(dest);
        paths["sha256"][key] = json!(crate::sha(&file)?);
        if key != "semantic" {
            generated.push((file, dest));
        }
    }
    let sources = if a.source_format == "json" {
        &[][..]
    } else {
        std::slice::from_ref(&source)
    };
    let surface = surface::validate(sources, &generated);
    crate::save(&stage.path().join(surface::REPORT), surface.markdown())?;
    paths["conversion_succeeded"] = json!(true);
    paths["publication_surface_check"] = json!(out.join(surface::REPORT));
    paths["publication_surface"] = json!(surface);
    paths["render_findings"] = json!(findings);
    let summary = serde_json::to_string_pretty(&paths)?;
    publication::commit(&out, stage.path(), &publish)?;
    println!("{summary}");
    Ok(surface.ok && findings.is_empty())
}
