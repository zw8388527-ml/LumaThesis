//! Normalize the subset of user-defined package commands that can be
//! represented exactly by the manuscript reader's positional definitions.
//! The engine still typesets the original class, package and document.
use super::*;
use branches::{group, skip};
use ordered::TOKENS;

pub(super) fn source<'a>(file: &str, src: &'a str) -> Result<&'a str> {
    if file.ends_with(".sty") || file.ends_with(".cls") {
        let clean = tex_syntax::visible(src)?;
        if let Some(prefix) = clean.trim_end().strip_suffix("\\endinput") {
            return Ok(&src[..prefix.len()]);
        }
    }
    Ok(src)
}

// Optional xparse arguments distinguish a missing value from [].
// Preserve that distinction even after lowering to a positional declaration.
const ABSENT: &str = "\\QtRuntimeAbsentValue";

fn signature(spec: &str) -> Result<(String, bool)> {
    let mut pos = skip(spec, 0);
    let mut count = 0;
    let mut default = None;
    let mut star = false;
    while let Some(&ch) = spec.as_bytes().get(pos) {
        pos += 1;
        match ch {
            b'm' => (),
            b'O' if count == 0 => {
                let arg = &spec[group(spec, &mut pos)?];
                ensure!(!arg.contains(['[', ']', '#']), "unsupported xparse default");
                default = Some(arg);
            }
            b'o' if count == 0 => default = Some(ABSENT),
            b's' if count == 0 => {
                star = true;
                default = Some("\\BooleanFalse");
            }
            _ => bail!(
                "unsupported xparse argument specification, expected m, initial s, o or O{{...}}"
            ),
        }
        count += 1;
        ensure!(count <= 9, "too many xparse arguments");
        pos = skip(spec, pos);
    }
    let mut normalized = String::new();
    if count != 0 {
        normalized.push_str(&format!("[{count}]"));
    }
    if let Some(default) = default {
        normalized.push_str(&format!("[{default}]"));
    }
    Ok((normalized, star))
}

fn prepare(
    src: &str,
    commands: &mut BTreeMap<String, String>,
    starred: &mut BTreeSet<String>,
) -> Result<String> {
    let clean = tex_syntax::visible(src)?;
    let mut out = String::new();
    let mut start = 0;
    for t in TOKENS.find_iter(&clean) {
        if t.start() < start {
            continue;
        }
        let token = t.as_str();
        let replacement = match token {
            "\\newrobustcmd" | "\\NewDocumentCommand" => "\\newcommand",
            "\\renewrobustcmd" | "\\RenewDocumentCommand" => "\\renewcommand",
            "\\providerobustcmd" | "\\ProvideDocumentCommand" => "\\providecommand",
            _ => continue,
        };
        out.push_str(&src[start..t.start()]);
        out.push_str(replacement);
        let mut pos = skip(&clean, t.end());
        if token.ends_with("robustcmd") && clean[pos..].starts_with('*') {
            out.push('*');
            pos = skip(&clean, pos + 1);
        }
        let symbol = if clean[pos..].starts_with('{') {
            clean[group(&clean, &mut pos)?].trim()
        } else {
            let name = TOKENS
                .find_at(&clean, pos)
                .filter(|m| m.start() == pos)
                .context("missing package command")?;
            pos = name.end();
            name.as_str()
        };
        let name = symbol
            .strip_prefix('\\')
            .context("expected a package command")?;
        ensure!(
            !name.is_empty() && name.bytes().all(|c| c.is_ascii_alphabetic() || c == b'@'),
            "invalid package command"
        );
        ensure!(
            commands.len() < 4096 && commands.insert(name.into(), token[1..].into()).is_none(),
            "ambiguous package command"
        );
        out.push_str(&format!("{{{symbol}}}"));
        if token.ends_with("DocumentCommand") {
            let spec = group(&clean, &mut pos)?;
            ensure!(
                clean[spec.clone()] == src[spec.clone()],
                "comments in xparse signature"
            );
            let (args, star) = signature(&clean[spec])?;
            if star {
                starred.insert(name.to_owned());
            }
            out.push_str(&args);
        }
        start = pos;
    }
    out.push_str(&src[start..]);
    ensure!(out.len() <= 8 << 20, "expanded package too large");
    Ok(out)
}

pub(super) fn normalize(
    sources: &mut BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>> {
    let mut commands = BTreeMap::new();
    let mut stars = BTreeSet::new();
    for src in sources.values_mut() {
        ensure!(!src.contains(ABSENT), "reserved optional argument marker");
        if src.contains("DocumentCommand") || src.contains("robustcmd") {
            *src = prepare(src, &mut commands, &mut stars)?;
        }
    }
    if !stars.is_empty() {
        for src in sources.values_mut() {
            let clean = tex_syntax::visible(src)?;
            let mut out = String::new();
            let mut start = 0;
            for t in TOKENS.find_iter(&clean) {
                if t.start() < start
                    || !t
                        .as_str()
                        .strip_prefix('\\')
                        .is_some_and(|n| stars.contains(n))
                {
                    continue;
                }
                let pos = skip(&clean, t.end());
                if clean[pos..].starts_with('*') {
                    out.push_str(&src[start..t.end()]);
                    out.push_str("[\\BooleanTrue]");
                    start = pos + 1;
                }
            }
            out.push_str(&src[start..]);
            ensure!(out.len() <= 8 << 20, "expanded xparse source too large");
            *src = out;
        }
    }
    Ok(commands)
}

pub(super) fn optionals(src: &mut String) -> Result<()> {
    if !src.contains(ABSENT) {
        return Ok(());
    }
    let clean = tex_syntax::visible(src)?;
    let mut out = String::new();
    let mut start = 0;
    for t in TOKENS.find_iter(&clean) {
        if t.start() < start || !matches!(t.as_str(), "\\IfNoValueTF" | "\\IfValueTF") {
            continue;
        }
        let mut end = t.end();
        let range = group(&clean, &mut end)?;
        if clean[range.clone()].trim() == ABSENT {
            out.push_str(&src[start..t.start()]);
            out.push_str(if t.as_str() == "\\IfNoValueTF" {
                "\\IfBooleanTF{\\BooleanTrue}"
            } else {
                "\\IfBooleanTF{\\BooleanFalse}"
            });
            start = end;
        }
    }
    out.push_str(&src[start..]);
    // Omitted values can survive in dormant branches. The real engine
    // still chooses the branches and must reproduce the original exactly.
    ensure!(out.len() <= 8 << 20, "expanded optional source too large");
    *src = out;
    Ok(())
}

// Empty declarations still retain their arity for existence tests.
pub(super) fn finish(mut src: String) -> Result<String> {
    if src.contains(ABSENT) {
        src = src.replace(&format!("[{ABSENT}]{{}}"), "[]{}");
        ensure!(
            !src.contains(ABSENT),
            "unsupported use of missing optional xparse value"
        );
    }
    Ok(src)
}
