//! Run Biber explicitly. Its only inputs are a checked control file and the
//! bibliography bytes already bound to this revision. Never forward run.xml.
use super::*;

const NS: &str = "https://sourceforge.net/projects/biblatex";

fn mapped_control(project: &Project, text: &str, dir: &Path) -> Result<(String, Value)> {
    ensure!(
        !text.contains("<!DOCTYPE") && !text.contains("<!ENTITY"),
        "invalid Biber control XML"
    );
    let doc = roxmltree::Document::parse(text)?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name((NS, "controlfile")),
        "invalid Biber control file"
    );
    let mut files = Vec::new();
    let mut aliases = std::collections::BTreeMap::new();
    let mut output = String::new();
    let mut start = 0;
    for node in doc.descendants() {
        ensure!(
            !node.is_pi(),
            "Biber processing instructions are not allowed"
        );
        if !node.is_element() {
            continue;
        }
        ensure!(
            node.tag_name().namespace() == Some(NS),
            "foreign Biber element"
        );
        match node.tag_name().name() {
            "maps" => ensure!(
                node.attribute("level") == Some("driver"),
                "custom Biber data maps are not supported"
            ),
            "datasource" => {
                ensure!(
                    node.attribute("type") == Some("file")
                        && node.attribute("datatype") == Some("bibtex")
                        && matches!(node.attribute("glob"), None | Some("false" | "0"))
                        && node.children().count() == 1
                        && node.first_child().is_some_and(|n| n.is_text()),
                    "Biber requires an explicit, local BibTeX file"
                );
                let name = node.text().context("missing bibliography name")?;
                ensure!(
                    files.len() < 512
                        && !name.contains([':', '\\', '*', '?', '\n', '\r'])
                        && !name.starts_with(['/', '~', '-']),
                    "unsafe Biber data source"
                );
                let mut path = PathBuf::from(&project.main);
                path.pop();
                for part in name.split('/') {
                    match part {
                        "." => (),
                        ".." => ensure!(path.pop(), "Biber data outside project"),
                        _ => {
                            ensure!(
                                !part.is_empty() && !part.starts_with('.'),
                                "unsafe bibliography path"
                            );
                            path.push(part);
                        }
                    }
                }
                let path = path
                    .to_str()
                    .context("invalid bibliography path")?
                    .replace(std::path::MAIN_SEPARATOR, "/");
                let entry = project
                    .files
                    .get(&path)
                    .filter(|e| e.kind == "bibliography")
                    .context("BCF requests an undeclared bibliography")?;
                let target = if let Some(name) = aliases.get(&path) {
                    name
                } else {
                    let name = format!("source-{}.bib", files.len());
                    build::staged(dir, Path::new(&name), &entry.bytes)?;
                    files.push(json!({"path":path,"file":name,"sha256":entry.digest}));
                    aliases.entry(path).or_insert(name)
                };
                let span = node.range();
                output.push_str(&text[start..span.start]);
                output.push_str(&format!(r#"<bcf:datasource type="file" datatype="bibtex" glob="false">{target}</bcf:datasource>"#));
                start = span.end;
            }
            _ => {}
        }
    }
    ensure!(!files.is_empty(), "Biber received no bibliography");
    output.push_str(&text[start..]);
    Ok((
        output,
        json!({"control_version":root.attribute("version"),"biblatex_version":root.attribute("bltxversion"),"sources":files}),
    ))
}

impl Project {
    // Disable logreq's automatic external request in the staged document only.
    // Otherwise Tectonic can invoke Biber directly, even in untrusted mode.
    pub fn biber_source(&self) -> Result<String> {
        let src = std::str::from_utf8(self.source())?;
        let clean = syntax::visible(src)?;
        let begin = Regex::new(r"\\begin\s*\{document\}")?
            .find(&clean)
            .context("missing document")?
            .start();
        Ok(format!(
            "{}\n\\renewcommand*{{\\logrequest}}[2][]{{}}\n{}",
            &src[..begin],
            &src[begin..]
        ))
    }

    pub fn bibliography(&self, j: &Job, root: &Path, source: &Path, dest: &Path) -> Result<Value> {
        self.bibliography_at(j, root, source, dest, None)
    }

    pub(super) fn bibliography_at(
        &self,
        j: &Job,
        root: &Path,
        source: &Path,
        dest: &Path,
        epoch: Option<u64>,
    ) -> Result<Value> {
        let dir = source.parent().context("missing TeX directory")?;
        let name = source
            .file_name()
            .and_then(|s| s.to_str())
            .context("invalid TeX source")?;
        build::tool_at(
            dir,
            "tectonic",
            &[
                "--untrusted",
                "--only-cached",
                "--keep-intermediates",
                "--keep-logs",
                "--pass",
                "tex",
                name,
            ],
            epoch,
        )?;
        let original = read(root, &source.with_extension("bcf"), MAX_TEX)
            .context("biblatex did not generate a BCF")?;
        let tmp = tempfile::tempdir()?;
        let isolated = tmp.path().canonicalize()?;
        let (control, mut receipt) =
            mapped_control(self, std::str::from_utf8(&original)?, &isolated)?;
        build::staged(&isolated, Path::new("control.bcf"), control.as_bytes())?;
        build::tool(&isolated, "biber", &["--noconf", "control"])?;
        let bbl = read(&isolated, &isolated.join("control.bbl"), MAX_TEX)?;
        let body = std::str::from_utf8(&bbl)?;
        ensure!(
            body.contains("biblatex auxiliary file") && body.contains("\\endinput"),
            "invalid Biber output"
        );
        let log = read(&isolated, &isolated.join("control.blg"), MAX_TEX)?;
        let log = String::from_utf8_lossy(&log);
        ensure!(
            !log.contains("ERROR -") && !log.contains("I didn't find a database entry"),
            "Biber failed to resolve all citations"
        );
        let bbl_target = source.with_extension("bbl");
        build::staged(root, bbl_target.strip_prefix(root)?, &bbl)?;
        for file in receipt["sources"]
            .as_array()
            .context("invalid Biber receipt")?
        {
            let name = field(file, "file")?;
            let path = field(file, "path")?;
            j.write(&dest.join("biber").join(name), &self.files[path].bytes)?;
        }
        j.write(&dest.join("biber/control.bcf"), control.as_bytes())?;
        j.write(&dest.join("biber/control.bbl"), &bbl)?;
        receipt["engine"] = json!("biber");
        receipt["version"] = json!(
            log.lines()
                .find_map(|s| s.split_once("This is Biber ").map(|(_, v)| v.trim()))
        );
        receipt["generated_bcf_sha256"] = json!(hash(&original));
        receipt["bcf_sha256"] = json!(hash(control.as_bytes()));
        receipt["bbl_sha256"] = json!(hash(&bbl));
        Ok(receipt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_control_sources_never_reach_biber() {
        let project = Project {
            main: "paper.tex".to_owned(),
            digest: String::new(),
            files: Default::default(),
            biber: true,
        };
        let temp = tempfile::tempdir().unwrap();
        for (kind, glob, name) in [
            ("remote", "false", "https://invalid.example/refs.bib"),
            ("file", "true", "*.bib"),
            ("file", "false", "../outside.bib"),
            ("file", "false", "undeclared.bib"),
            ("file", "false", "C:/private.bib"),
            ("file", "false", "&#x2f;etc/refs.bib"),
        ] {
            let text = format!(
                r#"<bcf:controlfile xmlns:bcf="{NS}"><bcf:datasource type="{kind}" datatype="bibtex" glob="{glob}">{name}</bcf:datasource></bcf:controlfile>"#
            );
            assert!(mapped_control(&project, &text, temp.path()).is_err());
        }
        assert!(temp.path().read_dir().unwrap().next().is_none());
    }
}
