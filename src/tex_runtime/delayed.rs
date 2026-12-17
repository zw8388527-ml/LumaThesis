//! Schedule document hooks and token delays before specializing macro calls.
//! The untouched document is still compiled. A scheduling assumption that
//! changes the PDF cannot be committed as a verified result.
use super::*;
use branches::{group, skip};
use ordered::{Scope, TOKENS};
use regex::Regex;
use std::sync::LazyLock;

static DOCUMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*\{document\}").unwrap());
static HOOK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\\(?:AtBeginDocument|AtEndDocument|AddToHook(?:Next)?|NewHook|UseHook)\b").unwrap()
});
static ASSIGN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"^\\(?:advance\s*\\)?(?:count\d+|dimen\d+|[A-Za-z@]+)\s*(?:=|by)\s*[+-]?\d+(?:\.\d+)?(?:pt|cm|mm|in|sp)?\s*(\\relax\b)"
).unwrap()
});

#[derive(Default)]
struct Hook {
    regular: Vec<String>,
    once: Vec<String>,
    pending: bool,
}
impl Hook {
    fn register(&mut self, body: &str, once: bool) {
        self.pending = true;
        if once {
            self.once.push(body.into());
        } else {
            self.regular.push(body.into());
        }
    }
    fn emit(&mut self, out: &mut String) -> Result<()> {
        for body in self.regular.iter().chain(&self.once) {
            ensure!(
                out.len() + body.len() < 8 << 20,
                "document hook expansion too large"
            );
            push_token(out, body);
        }
        self.once.clear();
        self.pending = false;
        Ok(())
    }
    fn consume(self) -> impl Iterator<Item = String> {
        self.regular.into_iter().chain(self.once)
    }
}

#[derive(Default)]
struct Schedule {
    begin: [Hook; 3],
    end: Hook,
    named: BTreeMap<String, Hook>,
    began: bool,
    ended: bool,
    events: BTreeMap<String, usize>,
    total: usize,
}

fn control_tail(text: &str) -> bool {
    text.rsplit_once('\\').is_some_and(|(_, s)| {
        !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphabetic() || c == b'@')
    })
}

// Keep a final control word separate from letters at the destination.
fn push_token(out: &mut String, token: &str) {
    out.push_str(token);
    if control_tail(token) {
        out.push(' ');
    }
}

impl Schedule {
    fn record(&mut self, kind: &str) -> Result<()> {
        self.total += 1;
        ensure!(self.total <= 4096, "too many delayed TeX actions");
        *self.events.entry(kind.into()).or_default() += 1;
        Ok(())
    }

    fn hooks(&mut self, src: &str, inside: bool) -> Result<String> {
        let clean = tex_syntax::visible(src)?;
        let mut at = 0;
        let mut scope = Scope::default();
        let mut out = String::new();
        for t in TOKENS.find_iter(&clean) {
            if t.start() < at {
                continue;
            }
            let cmd = t.as_str();
            let mut pos = t.end();
            let top = scope.top();
            let tail = &clean[pos..];
            scope.visit(cmd, tail);
            if matches!(cmd, "\\NewHook" | "\\UseHook") {
                ensure!(top, "named hook requires a top-level location");
                let key = clean[group(&clean, &mut pos)?].trim();
                ensure!(
                    (1..=96).contains(&key.len())
                        && key
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"/.-_".contains(&c))
                        && !key.starts_with("begindocument")
                        && !key.starts_with("enddocument"),
                    "invalid custom hook name"
                );
                out.push_str(&src[at..t.start()]);
                self.record(&cmd[1..])?;
                if cmd == "\\NewHook" {
                    ensure!(
                        self.named
                            .insert(key.to_string(), Hook::default())
                            .is_none(),
                        "duplicate named hook"
                    );
                } else {
                    self.named
                        .get_mut(key)
                        .context("undeclared named hook")?
                        .emit(&mut out)?;
                }
                at = pos;
            } else if matches!(
                cmd,
                "\\AtBeginDocument" | "\\AtEndDocument" | "\\AddToHook" | "\\AddToHookNext"
            ) {
                ensure!(
                    top,
                    "document hook requires an unconditional top-level declaration"
                );
                let phase = match cmd {
                    "\\AtBeginDocument" => "begindocument",
                    "\\AtEndDocument" => "enddocument",
                    _ => clean[group(&clean, &mut pos)?].trim(),
                };
                let body = group(&clean, &mut pos)?;
                ensure!(phase.len() <= 96, "oversized hook name");
                let once = cmd == "\\AddToHookNext";
                self.record(phase)?;
                match phase {
                    "begindocument/before" | "begindocument" | "begindocument/end" => {
                        ensure!(!self.began && !inside, "late begin-document hook");
                        let index = match phase {
                            "begindocument/before" => 0,
                            "begindocument" => 1,
                            _ => 2,
                        };
                        self.begin[index].register(&src[body], once);
                    }
                    "enddocument" => {
                        ensure!(!self.ended, "late end-document hook");
                        self.end.register(&src[body], once);
                    }
                    _ => {
                        ensure!(
                            !HOOK.is_match(&clean[body.clone()]),
                            "nested named hook expansion"
                        );
                        self.named
                            .get_mut(phase)
                            .context("unsupported or undeclared document hook")?
                            .register(&src[body], once);
                    }
                }
                out.push_str(&src[at..t.start()]);
                at = pos;
            } else if top
                && matches!(cmd, "\\begin" | "\\end")
                && let Some(m) = DOCUMENT.find(tail)
            {
                ensure!(!inside, "a document hook cannot start or end the document");
                pos += m.end();
                if cmd == "\\begin" {
                    ensure!(!self.began, "duplicate document start");
                    out.push_str(&src[at..pos]);
                    self.began = true;
                    for body in std::mem::take(&mut self.begin)
                        .into_iter()
                        .flat_map(Hook::consume)
                    {
                        let body = self.hooks(&body, true)?;
                        push_token(&mut out, &body);
                    }
                } else {
                    ensure!(
                        self.began && !self.ended,
                        "missing or ambiguous document start"
                    );
                    self.ended = true;
                    out.push_str(&src[at..t.start()]);
                    for body in std::mem::take(&mut self.end).consume() {
                        ensure!(
                            !HOOK.is_match(&tex_syntax::visible(&body)?),
                            "late hook registration at document end"
                        );
                        push_token(&mut out, &body);
                    }
                    out.push_str(&src[t.start()..pos]);
                }
                at = pos;
            }
        }
        out.push_str(&src[at..]);
        ensure!(out.len() <= 8 << 20, "document hook expansion too large");
        Ok(out)
    }

    fn tokens(&mut self, src: &str) -> Result<String> {
        if !src.contains("\\aftergroup") && !src.contains("\\afterassignment") {
            return Ok(src.into());
        }
        let clean = tex_syntax::visible(src)?;
        let mut groups: Vec<(&str, Vec<String>)> = Vec::new();
        let mut at = 0;
        let mut out = String::new();
        for t in TOKENS.find_iter(&clean) {
            if t.start() < at {
                continue;
            }
            match t.as_str() {
                "{" | "\\begingroup" | "\\bgroup" => {
                    ensure!(groups.len() < 128, "too many nested delayed groups");
                    let target = match t.as_str() {
                        "\\begingroup" => "\\endgroup",
                        "\\bgroup" => "\\egroup",
                        _ => "}",
                    };
                    groups.push((target, vec![]));
                }
                "}" | "\\endgroup" | "\\egroup" => {
                    let (target, queue) = groups.pop().context("unmatched delayed group")?;
                    ensure!(target == t.as_str(), "mismatched delayed group");
                    if !queue.is_empty() {
                        let stop = if target == "}" {
                            t.end()
                        } else {
                            skip(&clean, t.end())
                        };
                        out.push_str(&src[at..stop]);
                        for token in queue {
                            push_token(&mut out, &token);
                        }
                        at = stop;
                    }
                }
                "\\aftergroup" | "\\afterassignment" => {
                    self.record(&t.as_str()[1..])?;
                    let start = skip(&clean, t.end());
                    let (token, after) = if let Some(c) =
                        TOKENS.find_at(&clean, start).filter(|c| c.start() == start)
                    {
                        ensure!(
                            c.as_str().starts_with('\\')
                                && !matches!(
                                    c.as_str(),
                                    "\\aftergroup" | "\\afterassignment" | "\\csname"
                                ),
                            "unsupported delayed control"
                        );
                        let end = if control_tail(c.as_str()) {
                            skip(&clean, c.end())
                        } else {
                            c.end()
                        };
                        (c.as_str(), end)
                    } else {
                        let ch = clean[start..]
                            .chars()
                            .next()
                            .context("missing delayed token")?;
                        ensure!(
                            ch.is_alphanumeric() || ",.;:!?-".contains(ch),
                            "expected a literal delayed token"
                        );
                        (&clean[start..start + ch.len_utf8()], start + ch.len_utf8())
                    };
                    out.push_str(&src[at..t.start()]);
                    at = after;
                    if t.as_str() == "\\aftergroup" {
                        groups
                            .last_mut()
                            .context("aftergroup outside a local group")?
                            .1
                            .push(token.into());
                    } else {
                        let next = TOKENS
                            .captures_at(&clean, after)
                            .filter(|m| m.get(0).unwrap().start() == after)
                            .context("afterassignment requires an immediate explicit assignment")?;
                        let cmd = next.get(1).context("expected an assignment")?.as_str();
                        let mut end = next.get(0).unwrap().end();
                        if matches!(cmd, "def" | "gdef" | "edef" | "xdef") {
                            tex_syntax::Definition::read(&clean, cmd, &mut end)?;
                        } else {
                            let m=ASSIGN.captures(&clean[after..]).context("unsupported delayed assignment; terminate a literal register assignment with \\relax")?;
                            end = after + m.get(1).unwrap().start();
                        }
                        out.push_str(&src[after..end]);
                        push_token(&mut out, token);
                        at = end;
                    }
                }
                _ => (),
            }
        }
        ensure!(groups.is_empty(), "unclosed delayed TeX group");
        out.push_str(&src[at..]);
        ensure!(out.len() <= 8 << 20, "delayed source too large");
        Ok(out)
    }
}

pub(super) fn prepare(
    main: &str,
    sources: &mut BTreeMap<String, String>,
) -> Result<BTreeMap<String, usize>> {
    let mut schedule = Schedule::default();
    if sources.values().any(|src| HOOK.is_match(src)) {
        let reached = ordered::transform(main, sources, |_, s| schedule.hooks(s, false))?;
        for (name, src) in sources.iter() {
            ensure!(
                reached.contains(name) || !HOOK.is_match(&tex_syntax::visible(src)?),
                "hook in a conditionally reachable source: {name}"
            );
        }
        ensure!(
            schedule.begin.iter().all(|h| !h.pending)
                && !schedule.end.pending
                && schedule.named.values().all(|h| !h.pending),
            "document hook never reached its execution phase"
        );
    }
    for src in sources.values_mut() {
        *src = schedule.tokens(src)?;
    }
    Ok(schedule.events)
}

// If the replacement text of an \edef consists solely of literal tokens and
// explicitly protected material, the definition is equivalent to a \def
// with the protection removed. Refuse a mixture of captured and delayed
// controls rather than expanding the captured ones at the wrong time.
pub(super) fn protected(
    sources: &mut BTreeMap<String, String>,
    events: &mut BTreeMap<String, usize>,
) -> Result<()> {
    for src in sources.values_mut() {
        if !src.contains("\\noexpand") && !src.contains("\\unexpanded") {
            continue;
        }
        let clean = tex_syntax::visible(src)?;
        let mut out = String::new();
        let mut at = 0;
        for t in TOKENS.find_iter(&clean) {
            if t.start() < at || !matches!(t.as_str(), "\\edef" | "\\xdef") {
                continue;
            }
            let mut end = t.end();
            let (_, def) = tex_syntax::Definition::read(&clean, &t.as_str()[1..], &mut end)?;
            if !def.body.contains("\\noexpand") && !def.body.contains("\\unexpanded") {
                continue;
            }
            let start = end - 1 - def.body.len();
            let raw = &src[start..end - 1];
            ensure!(!raw.contains('#'), "parameters in a protected definition");
            let mut next = 0;
            out.push_str(&src[at..t.start()]);
            out.push_str(if t.as_str() == "\\edef" {
                "\\def"
            } else {
                "\\gdef"
            });
            out.push_str(&src[t.end()..start]);
            for op in TOKENS.find_iter(&def.body) {
                if op.start() < next || !op.as_str().starts_with('\\') {
                    continue;
                }
                out.push_str(&raw[next..op.start()]);
                next = op.end();
                match op.as_str() {
                    "\\noexpand" => {
                        next = skip(&def.body, next);
                        let token = TOKENS
                            .find_at(&def.body, next)
                            .filter(|m| m.start() == next && m.as_str().starts_with('\\'))
                            .context("expected a protected control")?;
                        out.push_str(token.as_str());
                        next = token.end();
                    }
                    "\\unexpanded" => {
                        let group = group(&def.body, &mut next)?;
                        push_token(&mut out, &raw[group]);
                    }
                    _ => bail!("mixed captured and protected TeX controls"),
                }
                *events.entry(op.as_str()[1..].into()).or_default() += 1;
            }
            out.push_str(&raw[next..]);
            at = end - 1;
        }
        out.push_str(&src[at..]);
        *src = out;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deferred_tokens_follow_group_order_and_assignments() -> Result<()> {
        let mut q = Schedule::default();
        let text = q.tokens(r"\begingroup\aftergroup\A\aftergroup\B{\aftergroup\C}\endgroup.")?;
        assert_eq!(text, r"\begingroup{}\C \endgroup\A \B .");
        let text = q.tokens(r"\afterassignment\ready\count17=42\relax")?;
        assert_eq!(text, r"\count17=42\ready \relax");
        Ok(())
    }
    #[test]
    fn delayed_hooks_must_be_reachable_with_unambiguous_order() {
        for source in [
            r"\NewHook{custom}\AddToHook{custom}{never}",
            r"\NewHook{custom}\AddToHook{custom}{\UseHook{custom}}\UseHook{custom}",
            r"\NewHook{a}\NewHook{a}",
            r"\UseHook{missing}",
            r"\iftrue\AtBeginDocument{uncertain}\fi\begin{document}",
            r"\begin{document}\AtBeginDocument{late}\end{document}",
        ] {
            let mut src = BTreeMap::from([("a.tex".into(), source.into())]);
            assert!(prepare("a.tex", &mut src).is_err(), "{source}");
        }
        let mut src =
            BTreeMap::from([("a.tex".into(), r"\edef\later{\noexpand\A\thepage}".into())]);
        assert!(protected(&mut src, &mut BTreeMap::new()).is_err());
    }
}
