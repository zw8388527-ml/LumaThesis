use super::*;
use std::sync::LazyLock;

fn uncomment(raw: &str) -> String {
    raw.lines()
        .map(|line| {
            line.match_indices('%')
                .find(|(i, _)| !line[..*i].ends_with('\\'))
                .map_or(line, |(i, _)| &line[..i])
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn economy(target: PathBuf, max: usize, enforce: bool, format: Format) -> Result<bool> {
    let path = if target.is_file() {
        target
    } else {
        [target.join("final_paper/main.tex"), target.join("main.tex")]
            .into_iter()
            .find(|p| p.is_file())
            .context("main.tex not found")?
    };
    let raw = uncomment(&text(&path)?);
    let raw = raw
        .split_once(r"\begin{document}")
        .map_or(&raw[..], |(_, s)| s);
    let cut = re(r"\\begin\{thebibliography\}|\\bibliography\b|\\end\{document\}");
    let body = cut.split(raw).next().unwrap_or("");
    let heading = re(r"\\section(\*)?\s*\{([^{}]*)\}");
    let sections: Vec<_> = heading.captures_iter(body).collect();
    let command = re(r"\\[a-zA-Z@]+\*?");
    let unit = re(r"[一-鿿]|[A-Za-z]+");
    let mut named = vec![];
    for (i, c) in sections.iter().enumerate() {
        if c.get(1).is_some() {
            continue;
        }
        let span = &body[c.get(0).unwrap().end()
            ..sections
                .get(i + 1)
                .map_or(body.len(), |m| m.get(0).unwrap().start())];
        named.push((
            c[2].trim(),
            unit.find_iter(&command.replace_all(span, " ")).count(),
        ));
    }
    let n = named.len();
    let pass = !enforce || n <= max;
    let mut issues = vec![];
    if n > max {
        issues.push(json!({"severity":if enforce{"error"}else{"advisory"},"message":format!("{n} top-level sections exceeds the orientation value of {max}. Check for fragmentation.")}));
    }
    for (title, size) in named.iter().take(n.saturating_sub(1)) {
        if *size < 120 {
            issues.push(json!({"severity":"warning","message":format!("Section '{title}' has only ~{size} content units. Consider merging it into an adjacent section.")}));
        }
    }
    let status = if !pass {
        "FAIL"
    } else if issues.is_empty() {
        "PASS"
    } else {
        "PASS_WITH_ADVISORIES"
    };
    let mut md = format!(
        "# Section Economy Check\n\n- Manuscript: {}\n- Top-level sections: {n}\n- Orientation value (max): {max}\n- Status: {status}\n\n",
        path.display()
    );
    for v in &issues {
        md += &format!(
            "- **{}** {}\n",
            string(&v["severity"]),
            string(&v["message"])
        );
    }
    format.report(&json!({"manuscript":path,"section_count":n,"max_sections":max,"ok":pass,"findings":issues}),&md,None,pass)
}

pub(super) fn split<'a>(ext: &str, raw: &'a str) -> Vec<(&'a str, &'a str)> {
    let mut titles = vec![];
    if ext == "tex" {
        for c in re(r"\\(?:section|subsection|subsubsection)\*?\{([^{}]+)\}").captures_iter(raw) {
            let m = c.get(0).unwrap();
            titles.push((m.start(), m.end(), c.get(1).unwrap().as_str().trim()));
        }
    } else if ext == "md" {
        let mut fence = false;
        let mut pos = 0;
        let head = re(r"^#{1,3}\s+(.+)");
        for line in raw.split_inclusive('\n') {
            if line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~") {
                fence = !fence;
            }
            if !fence && let Some(c) = head.captures(line) {
                titles.push((pos, pos + line.len(), c.get(1).unwrap().as_str().trim()));
            }
            pos += line.len();
        }
    }
    if titles.is_empty() {
        return vec![("Full text", raw)];
    }
    let mut parts = vec![];
    let intro = raw[..titles[0].0].trim();
    if !intro.is_empty() {
        parts.push(("Front matter", intro));
    }
    for (i, &(_, start, title)) in titles.iter().enumerate() {
        parts.push((
            title,
            raw[start..titles.get(i + 1).map_or(raw.len(), |m| m.0)].trim(),
        ));
    }
    parts
}

fn normalize(ext: &str, raw: &str) -> String {
    static TEX: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
        vec![
            (
                re(r"\\(?:section|subsection|subsubsection)\*?\{([^{}]*)\}"),
                "\n# $1\n",
            ),
            (
                re(r"\\(?:cite\w*|ref|autoref|cref|Cref)\*?(?:\[[^\]]*\])?\{[^{}]*\}"),
                " [CITE] ",
            ),
            (
                re(r"\\(?:begin|end)\{[^{}]*\}|\\[a-zA-Z]+\*?(?:\[[^\]]*\])?|[{}]"),
                " ",
            ),
        ]
    });
    static MD: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
        vec![
            (re(r"(?s)```.*?```|`[^`]*`|!\[[^\]]*\]\([^)]+\)"), " "),
            (re(r"\[([^\]]+)\]\([^)]+\)"), "$1"),
        ]
    });
    let rules = match ext {
        "tex" => &TEX,
        "md" => &MD,
        _ => return raw.to_owned(),
    };
    rules.iter().fold(raw.to_owned(), |s, (r, to)| {
        r.replace_all(&s, *to).into_owned()
    })
}
fn average(n: usize, d: usize) -> f64 {
    if d == 0 {
        0.
    } else {
        (100. * n as f64 / d as f64).round_ties_even() / 100.
    }
}

fn analyze(ext: &str, raw: &str, doc: bool) -> Value {
    static WORD: LazyLock<Regex> =
        LazyLock::new(|| re(r"[A-Za-z]+(?:[-'][A-Za-z]+)?|\d+(?:\.\d+)?"));
    static PARA: LazyLock<Regex> = LazyLock::new(|| re(r"\n\s*\n+"));
    static TEX: LazyLock<Regex> = LazyLock::new(|| re(r"\\cite\w*\*?(?:\[[^\]]*\])?\{[^{}]+\}"));
    static MD: LazyLock<Regex> = LazyLock::new(|| re(r"\[[^\]]+\]\([^)]+\)|\[[0-9,\-\s]+\]"));
    let clean = normalize(ext, raw);
    let n = WORD.find_iter(&clean).count();
    let np = PARA
        .split(&clean)
        .filter(|p| WORD.find_iter(p).nth(3).is_some())
        .count();
    let merged = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut sentences = vec![];
    let mut start = 0;
    let mut push = |s: &str| {
        if WORD.find_iter(s).nth(2).is_some() {
            sentences.push(s.to_owned());
        }
    };
    for (i, _) in merged.match_indices(' ') {
        if merged[..i].ends_with(['.', '!', '?'])
            && matches!(
                merged.as_bytes().get(i + 1),
                Some(b'A'..=b'Z' | b'0'..=b'9')
            )
        {
            push(&merged[start..i]);
            start = i + 1;
        }
    }
    push(&merged[start..]);
    let ns = sentences.len();
    let cites = match ext {
        "tex" => TEX.find_iter(raw).count(),
        "md" => MD.find_iter(raw).count(),
        _ => 0,
    };
    let mut v = json!({"word_count":n,"sentence_count":ns,"paragraph_count":np,"avg_sentence_words":average(n,ns),"avg_paragraph_words":average(n,np),"citation_count":cites});
    if doc {
        let lower = clean.to_lowercase();
        let mut terms = BTreeMap::new();
        for (i, m) in WORD.find_iter(&lower).enumerate() {
            let w = m.as_str();
            if w.len() > 3
                && !w.chars().all(char::is_numeric)
                && !matches!(
                    w,
                    "been"
                        | "from"
                        | "have"
                        | "into"
                        | "that"
                        | "their"
                        | "these"
                        | "this"
                        | "were"
                        | "with"
                )
            {
                terms.entry(w).or_insert((0, i)).0 += 1;
            }
        }
        let mut ranked = terms.into_iter().collect::<Vec<_>>();
        ranked.sort_by_key(|(_, (n, i))| (std::cmp::Reverse(*n), *i));
        v["frequent_terms"] = json!(
            ranked
                .iter()
                .take(15)
                .map(|(w, (n, _))| (w, n))
                .collect::<Vec<_>>()
        );
        v["connectors"] = json!({});
        for term in [
            "however",
            "therefore",
            "thus",
            "moreover",
            "furthermore",
            "nevertheless",
            "whereas",
            "although",
            "because",
            "consequently",
            "in contrast",
            "in addition",
            "taken together",
        ] {
            let count = lower.matches(term).count();
            if count > 0 {
                v["connectors"][term] = json!(count);
            }
        }
    } else {
        v["first_sentence"] = json!(sentences.first().cloned().unwrap_or_default());
        v["last_sentence"] = json!(sentences.last().cloned().unwrap_or_default());
    }
    v
}

pub(super) fn metrics(paths: Vec<PathBuf>, format: Format) -> Result<bool> {
    let mut files = BTreeSet::new();
    for p in paths {
        for entry in walkdir::WalkDir::new(p) {
            let entry = entry?;
            if entry.file_type().is_file()
                && entry.path().extension().is_some_and(|e| {
                    matches!(
                        e.to_string_lossy().to_ascii_lowercase().as_str(),
                        "txt" | "tex" | "md"
                    )
                })
            {
                files.insert(entry.into_path());
            }
        }
    }
    ensure!(
        !files.is_empty(),
        "No supported files found (.txt, .md, .tex)"
    );
    let mut docs = vec![];
    let mut sections = vec![];
    for path in files {
        let ext = path
            .extension()
            .unwrap()
            .to_string_lossy()
            .to_ascii_lowercase();
        let source = text(&path)?;
        let raw = if ext == "tex" {
            uncomment(&source)
        } else {
            source
        };
        let mut d = analyze(&ext, &raw, true);
        let parts = split(&ext, &raw);
        d["path"] = json!(path);
        d["section_count"] = json!(parts.len());
        docs.push(d);
        for (title, body) in parts {
            let mut s = analyze(&ext, body, false);
            s["section"] = json!(title);
            s["document"] = json!(path.file_name().unwrap().to_string_lossy());
            sections.push(s);
        }
    }
    let mut md = String::from("# Style Metrics\n");
    for (title, items, cols) in [
        (
            "Documents",
            &docs,
            ["path", "section_count", "frequent_terms", "connectors"],
        ),
        (
            "Sections",
            &sections,
            ["document", "section", "first_sentence", "last_sentence"],
        ),
    ] {
        let mut cols = cols.to_vec();
        cols.extend([
            "word_count",
            "sentence_count",
            "paragraph_count",
            "avg_sentence_words",
            "avg_paragraph_words",
            "citation_count",
        ]);
        md += &format!(
            "\n## {title}\n\n|{}|\n|{}\n",
            cols.join("|"),
            "---|".repeat(cols.len())
        );
        for item in items {
            md += &format!(
                "|{}|\n",
                cols.iter()
                    .map(|&k| item[k]
                        .as_str()
                        .map_or_else(|| item[k].to_string(), String::from)
                        .replace('|', r"\|"))
                    .collect::<Vec<_>>()
                    .join("|")
            );
        }
    }
    format.report(
        &json!({"documents":docs,"sections":sections}),
        &md,
        None,
        true,
    )
}
