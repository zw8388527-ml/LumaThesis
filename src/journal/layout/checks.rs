use super::*;
fn sequence(required: &[String], actual: &[String]) -> bool {
    let mut it = actual.iter();
    required
        .iter()
        .all(|s| it.any(|value| metrics::heading(value) == metrics::heading(s)))
}
fn env<'a>(s: &'a str, name: &str) -> Result<Vec<&'a str>> {
    let name = regex::escape(name);
    let pattern = format!(r"(?s)\\begin\s*\{{{name}\*?\}}(.*?)\\end\s*\{{{name}\*?\}}");
    Ok(Regex::new(&pattern)?
        .captures_iter(s)
        .map(|c| c.get(1).unwrap().as_str())
        .collect())
}
fn arg(s: &str, key: &str) -> Option<String> {
    let values = metrics::arguments(s, key);
    if let [(value, _)] = values.as_slice() {
        Some(value.trim().to_string())
    } else {
        None
    }
}
pub(super) fn inspect(r: &Rules, s: &str, files: &BTreeMap<String, Vec<u8>>) -> Result<Vec<Value>> {
    let mut result = Vec::new();
    let mut record = |key: &str, expected: Value, observed: Value, passed: bool| {
        result.push(json!({"id":key,"expected":expected,"observed":observed,"passed":passed}));
    };
    let begin = one(s, r"\\begin\s*\{document\}")?;
    let end = one(s, r"\\end\s*\{document\}")?;
    ensure!(
        begin.end < end.start && s[end.end..].trim().is_empty(),
        "invalid document boundaries"
    );
    let preamble = &s[..begin.start];
    let body = &s[begin.end..end.start];
    let captures = Regex::new(r"\\documentclass\s*(?:\[([^\]]*)\]\s*)?\{([^{}]+)\}")?
        .captures(preamble)
        .context("missing literal document class")?;
    let opts = captures
        .get(1)
        .map(|m| m.as_str())
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .collect::<Vec<_>>();
    let class = arg(s, "documentclass");
    record(
        "document_class",
        json!(r.document_class),
        json!(class),
        class.as_deref() == Some(&r.document_class),
    );
    record(
        "class_options",
        json!(r.class_options),
        json!(opts),
        opts.len() == r.class_options.len()
            && r.class_options.iter().all(|k| opts.contains(&k.as_str())),
    );
    if let Some(size) = r.font_size_pt {
        let fonts = opts
            .iter()
            .filter(|o| o.ends_with("pt"))
            .copied()
            .collect::<Vec<_>>();
        record(
            "font_size_pt",
            json!(size),
            json!(fonts),
            fonts == [format!("{size}pt")],
        );
    }
    if let Some(cols) = r.columns {
        let columns = opts
            .iter()
            .filter(|o| matches!(**o, "onecolumn" | "twocolumn"))
            .copied()
            .collect::<Vec<_>>();
        let desired = if cols == 1 { "onecolumn" } else { "twocolumn" };
        record(
            "columns",
            json!(cols),
            json!(columns),
            columns == [desired] && !Regex::new(r"\\(?:one|two)column\b")?.is_match(s),
        );
    }
    if let Some(margin) = r.margin_mm {
        let opts =
            Regex::new(r"\\(?:usepackage\s*\[([^\]]+)\]\s*\{geometry\}|geometry\s*\{([^}]+)\})")?;
        let values = opts
            .captures_iter(preamble)
            .map(|cap| cap.get(1).or_else(|| cap.get(2)).unwrap().as_str())
            .collect::<Vec<_>>();
        let setting = format!("margin={margin}mm");
        let valid=values.len()==1&&values[0].split(',').map(str::trim).any(|v|v==setting)
            && !Regex::new(r"\\(?:newgeometry|restoregeometry)\b|(?:left|right|top|bottom|hmargin|vmargin)\s*=")?.is_match(s);
        record("margin_mm", json!(margin), json!(values), valid);
    }
    if let Some(spread) = r.line_spread {
        let value = arg(preamble, "linespread").and_then(|v| v.parse::<f64>().ok());
        record(
            "line_spread",
            json!(spread),
            json!(value),
            value == Some(spread)
                && !Regex::new(
                    r"\\(?:linespread|setstretch|singlespacing|onehalfspacing|doublespacing)\b",
                )?
                .is_match(body),
        );
    }
    let packages = tex_syntax::references(preamble)?
        .into_iter()
        .filter(|x| x.kind == Kind::Package)
        .flat_map(|x| x.names)
        .collect::<BTreeSet<_>>();
    for (mode, names, expect) in [
        ("required_packages", &r.required_packages, true),
        ("forbidden_packages", &r.forbidden_packages, false),
    ] {
        if !names.is_empty() {
            record(
                mode,
                json!(names),
                json!(packages),
                names.iter().all(|v| packages.contains(v) == expect),
            );
        }
    }
    let title = arg(s, "title");
    record(
        "title",
        json!("nonempty"),
        json!(title),
        title.is_some_and(|t| !t.is_empty()),
    );
    let authors = metrics::arguments(s, "author");
    let valid = if r.anonymous {
        authors.is_empty() && !Regex::new(r"\\(?:affiliation|email|thanks|address)\b")?.is_match(s)
    } else {
        authors.iter().any(|(v, _)| !v.trim().is_empty())
    };
    record(
        "author_fields",
        json!(if r.anonymous { "omitted" } else { "present" }),
        json!(authors.len()),
        valid,
    );
    let summary = env(body, "abstract")?;
    let summary = if let [v] = summary.as_slice() {
        v.trim()
    } else {
        ""
    };
    record(
        "abstract",
        json!("one nonempty abstract"),
        json!(!summary.is_empty()),
        !summary.is_empty(),
    );
    if !r.abstract_labels.is_empty() {
        let mut rest = summary;
        let pass = r.abstract_labels.iter().all(|l| {
            if let Some((_, after)) = rest.split_once(l) {
                rest = after;
                true
            } else {
                false
            }
        });
        record(
            "abstract_labels",
            json!(r.abstract_labels),
            json!(pass),
            pass,
        );
    }
    let keywords = if let Some(name) = &r.keyword_environment {
        let matches = env(body, name)?;
        if let [v] = matches.as_slice() {
            Some((*v).to_string())
        } else {
            None
        }
    } else {
        arg(s, "keywords")
    };
    let n = keywords
        .as_deref()
        .unwrap_or("")
        .split(r.keyword_separator.as_deref().unwrap_or(","))
        .filter(|v| !v.trim().is_empty())
        .count();
    let min = r.keywords_min.unwrap_or(1);
    record(
        "keywords",
        json!({"min":min,"max":r.keywords_max,"environment":r.keyword_environment}),
        json!(n),
        n >= min && r.keywords_max.is_none_or(|max| n <= max),
    );
    let sections = metrics::arguments(body, "section")
        .iter()
        .map(|(v, _)| v.to_string())
        .collect::<Vec<_>>();
    record(
        "section_order",
        json!(r.section_order),
        json!(sections),
        sequence(&r.section_order, &sections),
    );
    if let Some(expected) = &r.bibliography_style {
        let style = arg(s, "bibliographystyle");
        record(
            "bibliography_style",
            json!(expected),
            json!(style),
            style.as_ref() == Some(expected),
        );
    }
    if r.require_citations {
        let cited = Regex::new(r"\\cite[a-zA-Z]*\*?\s*(?:\[[^\]]*\]\s*)*\{([^{}]+)\}")?
            .captures_iter(body)
            .flat_map(|c| c.get(1).unwrap().as_str().split(',').map(str::trim))
            .collect::<BTreeSet<_>>();
        let bib = Regex::new(r"(?im)^\s*@[a-z]+\s*[\{\(]\s*([^,\s]+)\s*,")?;
        let mut entries = BTreeSet::new();
        for (path, bytes) in files {
            if extension(Path::new(path)) == "bib" {
                for c in bib.captures_iter(std::str::from_utf8(bytes)?) {
                    ensure!(
                        entries.insert(c[1].to_string()),
                        "duplicate bibliography key: {}",
                        &c[1]
                    );
                }
            }
        }
        let unknown = cited
            .iter()
            .filter(|key| !entries.contains(**key))
            .collect::<Vec<_>>();
        record(
            "citation_keys",
            json!("all cited keys in bibliography"),
            json!({"count":cited.len(),"unresolved":unknown}),
            !cited.is_empty() && unknown.is_empty(),
        );
    }
    for (kind, position, content) in [
        (
            "figure",
            r.figure_caption.as_ref(),
            r"\\(?:includegraphics|begin\s*\{tikzpicture\})",
        ),
        (
            "table",
            r.table_caption.as_ref(),
            r"\\begin\s*\{(?:tabular\*?|tabularx|array)\}",
        ),
    ] {
        if let Some(placement) = position {
            let pattern = Regex::new(content)?;
            let mut invalid = vec![];
            for (i, float) in env(body, kind)?.iter().enumerate() {
                let caps = metrics::arguments(float, "caption");
                let object = pattern.find(float);
                if caps.len() != 1
                    || caps[0].0.trim().is_empty()
                    || object
                        .is_none_or(|m| (caps[0].1.start < m.start()) != (placement == "before"))
                {
                    invalid.push(i + 1);
                }
            }
            record(
                &format!("{kind}_caption"),
                json!(placement),
                json!({"invalid":invalid}),
                invalid.is_empty(),
            );
        }
    }
    Ok(result)
}
