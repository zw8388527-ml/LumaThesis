//! Resolve path expressions without opening files or running the engine.
//! Only unconditional, unambiguous definitions from earlier in the approved
//! source order contribute tokens. The resulting filename must be a grant.
use super::*;
use ordered::{Scope, TOKENS};
use tex_syntax::{Definition, Kind};

// Keep an argument such as \input{#1} distinguishable from a source
// literal after substitution. The second pass must authorize both.
const DYNAMIC: &str = "\\QtRuntimeDynamicPath ";

#[derive(Default)]
struct Bindings {
    defs: BTreeMap<String, Option<Definition>>,
    expansions: usize,
    bytes: usize,
    graphics: Vec<String>,
    counters: BTreeMap<String, Option<i32>>,
}

impl Bindings {
    fn expand(&mut self, s: &str, stack: &mut Vec<String>, out: &mut String) -> Result<()> {
        let mut at = 0;
        for t in TOKENS.find_iter(s) {
            if t.start() < at {
                continue;
            }
            let name = t
                .as_str()
                .strip_prefix('\\')
                .context("unexpected brace in path")?;
            out.push_str(&s[at..t.start()]);
            if name == "arabic" || name == "number" {
                let mut end = branches::skip(s, t.end());
                if name == "number" {
                    ensure!(s[end..].starts_with("\\value"), "expected a named counter");
                    end += "\\value".len();
                }
                let key = &s[branches::group(s, &mut end)?];
                let value = self
                    .counters
                    .get(key)
                    .copied()
                    .flatten()
                    .context("unresolved counter in path")?;
                out.push_str(&value.to_string());
                at = end;
                continue;
            }
            let def = self
                .defs
                .get(name)
                .and_then(Option::as_ref)
                .with_context(|| format!("unknown or ambiguous path component \\{name}"))?;
            ensure!(
                stack.len() < 32 && !stack.iter().any(|n| n == name),
                "cyclic or deep path expression"
            );
            let mut end = t.end();
            let expanded = def.apply_runtime(s, &mut end)?;
            self.expansions += 1;
            self.bytes += expanded.len();
            ensure!(
                self.expansions <= 16384 && self.bytes <= 8 << 20 && expanded.len() <= 4096,
                "path expansion limit"
            );
            stack.push(name.into());
            self.expand(&expanded, stack, out)?;
            stack.pop();
            at = if end == t.end() {
                branches::skip(s, end)
            } else {
                end
            };
            ensure!(out.len() <= 512, "expanded path too long");
        }
        out.push_str(&s[at..]);
        Ok(())
    }

    fn granted(
        &self,
        target: &str,
        kind: Option<Kind>,
        grants: &BTreeMap<String, Vec<u8>>,
    ) -> Result<()> {
        let path = target.strip_prefix("./").unwrap_or(target);
        safe_name(path)?;
        let extensions: &[&str] = match kind {
            Some(Kind::Input | Kind::Include | Kind::Subfile) => &["tex"],
            Some(Kind::Graphic) => &["png", "jpg", "jpeg", "pdf"],
            Some(Kind::Bib) => &["bib"],
            None => &[],
            _ => bail!("unsupported dynamic file operation"),
        };
        let matches = |p: &str| {
            if extensions.is_empty() {
                return grants.contains_key(p);
            }
            extensions.iter().any(|ext| {
                let suffix = format!(".{ext}");
                if p.ends_with(&suffix) {
                    grants.contains_key(p)
                } else {
                    grants.contains_key(&format!("{p}{suffix}"))
                }
            })
        };
        ensure!(
            matches(path)
                || kind == Some(Kind::Graphic)
                    && self
                        .graphics
                        .iter()
                        .any(|dir| matches(&format!("{dir}/{path}"))),
            "dynamic input is not explicitly authorized with --include: {path}"
        );
        Ok(())
    }

    fn counter(&mut self, s: &str, cmd: &str, mut at: usize, top: bool) -> Result<()> {
        let key = &s[branches::group(s, &mut at)?];
        ensure!(
            key.len() <= 128 && self.counters.len() < 4096,
            "excessive path counters"
        );
        let value = self.counters.get(key).copied().flatten();
        let next = match cmd {
            "newcounter" if !self.counters.contains_key(key) => Some(0),
            "setcounter" | "addtocounter" => {
                let n = s[branches::group(s, &mut at)?].trim().parse::<i32>().ok();
                if cmd == "setcounter" {
                    n
                } else {
                    value.zip(n).and_then(|(a, b)| a.checked_add(b))
                }
            }
            "stepcounter" | "refstepcounter" => value.and_then(|v| v.checked_add(1)),
            _ => None,
        };
        self.counters.insert(key.into(), next.filter(|_| top));
        Ok(())
    }

    fn record(&mut self, clean: &str, cmd: &str, mut at: usize, top: bool) -> Result<usize> {
        // A generated control is handled by names, never available as a path component.
        if clean[at..].trim_start().starts_with("\\QtName")
            || clean[at..].trim_start().starts_with("\\expandafter")
        {
            return Ok(at);
        }
        let (name, def) = Definition::read(clean, cmd, &mut at)?;
        ensure!(self.defs.len() < 4096, "too many path definitions");
        self.defs
            .entry(name)
            .and_modify(|d| *d = None)
            .or_insert_with(|| top.then_some(def));
        Ok(at)
    }

    fn map(
        &mut self,
        file: &str,
        src: &str,
        grants: &BTreeMap<String, Vec<u8>>,
        paths: &mut BTreeMap<String, Vec<String>>,
        early: bool,
    ) -> Result<String> {
        let clean = tex_syntax::visible(src)?.replace("\\csname", "\\QtName");
        ensure!(
            !early || !clean.contains("\\QtRuntimeDynamicPath"),
            "reserved path marker"
        );
        let mut scope = Scope::default();
        let mut at = 0;
        let mut out = String::new();
        let mut inside_def = 0;
        for t in TOKENS.find_iter(&clean) {
            let token = t.as_str();
            let top = scope.top();
            scope.visit(token, &clean[t.end()..]);
            let Some(cmd) = token.strip_prefix('\\') else {
                continue;
            };
            if matches!(cmd, "let" | "futurelet" | "chardef" | "mathchardef") {
                // Even a conditional reassignment invalidates our compile-time
                // knowledge. Never use the preceding spelling after an alias.
                let pos = branches::skip(&clean, t.end());
                let target = TOKENS
                    .find_at(&clean, pos)
                    .filter(|m| m.start() == pos)
                    .and_then(|m| m.as_str().strip_prefix('\\'))
                    .context("ambiguous path alias")?;
                ensure!(self.defs.len() < 4096, "too many path definitions");
                self.defs.insert(target.into(), None);
            }
            if calls::declaration(cmd) && t.start() >= inside_def {
                inside_def = self.record(&clean, cmd, t.end(), top)?;
                continue;
            }
            if t.start() >= inside_def
                && matches!(
                    cmd,
                    "newcounter" | "setcounter" | "addtocounter" | "stepcounter" | "refstepcounter"
                )
            {
                self.counter(&clean, cmd, t.end(), top)?;
                continue;
            }
            let mut pos = t.end();
            let kind = tex_syntax::kind(cmd)?;
            let span = if let Some(k) = kind {
                tex_syntax::arg_range(clean.as_bytes(), cmd, k, &mut pos)?
            } else if cmd == "IfFileExists" {
                branches::group(&clean, &mut pos)?
            } else {
                continue;
            };
            let mut parts = Vec::new();
            if kind == Some(Kind::GraphicPath) {
                let mut p = span.start;
                while branches::skip(&clean, p) < span.end {
                    let part = branches::group(&clean, &mut p)?;
                    ensure!(
                        p <= span.end && parts.len() < 16,
                        "bad graphics directory list"
                    );
                    parts.push(part);
                }
                if top {
                    self.graphics.clear();
                }
            } else {
                parts.push(span);
            }
            for part in parts {
                let s = clean[part.clone()].trim();
                let directory = kind == Some(Kind::GraphicPath);
                if !s.contains(['\\', '#']) {
                    if directory && top {
                        self.graphics.push(s.trim_end_matches('/').into());
                    }
                    continue;
                }
                ensure!(
                    at <= part.start && src[part.clone()] == clean[part.clone()],
                    "ambiguous dynamic path"
                );
                if early && t.start() < inside_def {
                    out.push_str(&src[at..part.start]);
                    out.push_str(DYNAMIC);
                    at = part.start;
                    continue;
                }
                let s = s.strip_prefix(DYNAMIC).unwrap_or(s);
                let mut target = String::new();
                self.expand(s, &mut Vec::new(), &mut target)?;
                if directory {
                    let dir = target
                        .strip_suffix('/')
                        .context("expected trailing slash in graphics directory")?;
                    safe_name(dir)?;
                    ensure!(
                        top && grants.keys().any(|n| n.starts_with(&target)),
                        "unapproved graphics directory"
                    );
                    self.graphics.push(dir.to_owned());
                } else {
                    self.granted(&target, kind, grants)?;
                }
                paths.entry(file.into()).or_default().push(target.clone());
                out.push_str(&src[at..part.start]);
                out.push_str(&target);
                ensure!(out.len() <= 8 << 20, "expanded path source too large");
                at = part.end;
            }
        }
        out.push_str(&src[at..]);
        Ok(out)
    }
}

pub(super) fn resolve(
    main: &str,
    sources: &mut BTreeMap<String, String>,
    grants: &BTreeMap<String, Vec<u8>>,
    paths: &mut BTreeMap<String, Vec<String>>,
    early: bool,
) -> Result<()> {
    let mut bindings = Bindings::default();
    let seen = ordered::transform(main, sources, |file, src| {
        bindings.map(file, src, grants, paths, early)
    })?;
    for (file, src) in sources {
        if !seen.contains(file) {
            *src = Bindings::default().map(file, src, grants, paths, early)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolved(s: &str) -> Result<String> {
        let mut sources = BTreeMap::from([("main.tex".into(), s.into())]);
        let grants = BTreeMap::from([
            ("figures/data.png".into(), vec![]),
            ("readings.tex".into(), vec![]),
            ("lit.bib".into(), vec![]),
        ]);
        let mut paths = BTreeMap::new();
        resolve("main.tex", &mut sources, &grants, &mut paths, true)?;
        calls::expand(&mut sources)?;
        resolve("main.tex", &mut sources, &grants, &mut paths, false)?;
        Ok(sources.remove("main.tex").unwrap())
    }

    #[test]
    fn graphics_and_bibliographies_must_resolve_to_approved_media() -> Result<()> {
        let src = r"\def\folder{figures}\def\plot{data}\def\library{lit}\graphicspath{{\folder/}}\includegraphics[width=1cm]{\plot}\addbibresource{\library.bib}";
        let out = resolved(src)?;
        assert!(out.ends_with(
            r"\graphicspath{{figures/}}\includegraphics[width=1cm]{data}\addbibresource{lit.bib}"
        ));
        assert!(resolved(&src.replace("{data}", "{other}")).is_err());
        assert!(resolved(&src.replace("{lit}", "{data}")).is_err());
        assert!(resolved(r"\def\name{lit.bib}\input{\name}").is_err());
        Ok(())
    }

    #[test]
    fn path_argument_boundaries_are_not_new_control_names() -> Result<()> {
        let src =
            r"\def\prefix{read}\def\prefixings{other}\def\load#1{\input{\prefix#1}}\load{ings}";
        assert!(resolved(src)?.ends_with(r"\input{readings}"));
        let src =
            r"\def\prefix{read}\def\prefixings{other}\def\load#1{\input{#1ings}}\load{\prefix}";
        assert!(resolved(src)?.ends_with(r"\input{readings}"));
        assert!(resolved(r"\def\part#1{\input{#1}}\part{extra}").is_err());
        Ok(())
    }
}
