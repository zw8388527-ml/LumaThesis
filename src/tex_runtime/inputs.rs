//! The same child file can be used on different pages. Give subsequent
//! literal \input calls independent copies without reading any new files.
use super::*;

struct Inputs<'a> {
    original: &'a BTreeMap<String, String>,
    total: usize,
    remaining: usize,
    used: BTreeSet<String>,
    copies: BTreeMap<String, String>,
    output: BTreeMap<String, String>,
}

impl Inputs<'_> {
    fn visit(&mut self, name: &str, parents: &mut Vec<String>) -> Result<String> {
        ensure!(
            parents.len() < 32 && !parents.iter().any(|s| s == name),
            "cyclic or deeply nested runtime input"
        );
        let src = &self.original[name];
        let target = if self.used.insert(name.to_owned()) {
            name.to_owned()
        } else {
            self.total += src.len();
            ensure!(
                self.total <= 128 << 20 && self.copies.len() < self.remaining,
                "too many repeated runtime inputs"
            );
            let copy = format!("qt-repeat-{}.tex", self.copies.len() + 1);
            ensure!(
                !self.original.keys().any(|n| n.eq_ignore_ascii_case(&copy)),
                "reserved repeated runtime filename"
            );
            self.copies.insert(copy.clone(), name.to_owned());
            copy
        };
        parents.push(name.into());
        let clean = tex_syntax::visible(src)?;
        let mut out = String::new();
        let mut at = 0;
        for link in tex_syntax::runtime_inputs(&clean)? {
            if link.kind != tex_syntax::Kind::Input {
                continue;
            }
            let file = link.names[0].strip_prefix("./").unwrap_or(&link.names[0]);
            let child = if file.ends_with(".tex") {
                file.to_owned()
            } else {
                format!("{file}.tex")
            };
            if !self.original.contains_key(&child) {
                continue;
            }
            let called = self.visit(&child, parents)?;
            if called != child {
                ensure!(at <= link.span.start, "overlapping input calls");
                out.push_str(&src[at..link.span.start]);
                out.push_str(&format!("\\input{{{called}}}"));
                at = link.span.end;
            }
        }
        parents.pop();
        out.push_str(&src[at..]);
        ensure!(out.len() <= 8 << 20, "prepared TeX file too large");
        self.output.insert(target.clone(), out);
        Ok(target)
    }
}

pub(super) fn specialize(
    main: &str,
    sources: &mut BTreeMap<String, String>,
    files: usize,
) -> Result<BTreeMap<String, String>> {
    let mut inputs = Inputs {
        original: sources,
        total: sources.values().map(String::len).sum(),
        remaining: 128 - files,
        used: BTreeSet::new(),
        copies: BTreeMap::new(),
        output: BTreeMap::new(),
    };
    inputs.visit(main, &mut Vec::new())?;
    let Inputs { copies, output, .. } = inputs;
    sources.extend(output);
    Ok(copies)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn child_instances_get_distinct_nested_names_and_stay_bounded() -> Result<()> {
        let mut src = BTreeMap::from([
            ("main.tex".into(), r"\input{part}\input{part.tex}".into()),
            ("part.tex".into(), r"\input{leaf}".into()),
            ("leaf.tex".into(), r"\iftrue A\fi".into()),
        ]);
        assert!(specialize("main.tex", &mut src, 127).is_err());
        let copies = specialize("main.tex", &mut src, 3)?;
        assert_eq!(copies.len(), 2);
        assert_eq!(src["qt-repeat-1.tex"], r"\input{qt-repeat-2.tex}");
        assert_eq!(copies["qt-repeat-2.tex"], "leaf.tex");
        src.insert("leaf.tex".into(), r"\input{main}".into());
        assert!(specialize("main.tex", &mut src, 3).is_err());
        Ok(())
    }
}
