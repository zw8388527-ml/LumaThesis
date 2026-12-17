//! Conservative BibTeX record scanner for automatic refresh. A partial
//! download must never look like a complete set of previously imported keys.
use super::*;

/// Whitespace and percent comments outside field values.
fn skip(s: &mut &[u8]) {
    loop {
        *s = s.trim_ascii_start();
        if !s.starts_with(b"%") {
            break;
        }
        *s = s
            .iter()
            .position(|&c| c == b'\n' || c == b'\r')
            .map_or(&[], |i| &s[i..]);
    }
}

fn pop(s: &mut &[u8], expected: u8) -> bool {
    if s.first() == Some(&expected) {
        *s = &s[1..];
        true
    } else {
        false
    }
}

fn token<'a>(s: &mut &'a [u8]) -> Result<&'a str> {
    skip(s);
    let n = s
        .iter()
        .take_while(|&&c| !c.is_ascii_whitespace() && !b"{}()=,#%\"\\@".contains(&c))
        .count();
    ensure!((1..=512).contains(&n), "expected a BibTeX identifier");
    let (key, rest) = s.split_at(n);
    *s = rest;
    skip(s);
    Ok(std::str::from_utf8(key)?)
}

fn group(s: &mut &[u8], close: u8) -> Result<()> {
    let mut depth = 0usize;
    while let Some((&c, rest)) = s.split_first() {
        *s = rest;
        if c == b'\\' {
            *s = s.get(1..).context("incomplete BibTeX escape")?;
        } else if depth == 0 && c == close {
            return Ok(());
        } else if c == b'{' {
            depth += 1;
            ensure!(depth <= 128, "excessive bibliography nesting");
        } else if c == b'}' {
            depth = depth.checked_sub(1).context("unmatched closing brace")?;
        }
    }
    anyhow::bail!("incomplete bibliography group")
}

fn field(s: &mut &[u8]) -> Result<()> {
    ensure!(pop(s, b'='), "missing BibTeX assignment");
    loop {
        skip(s);
        if pop(s, b'{') {
            group(s, b'}')?;
        } else if pop(s, b'"') {
            group(s, b'"')?;
        } else {
            token(s)?;
        }
        skip(s);
        if !pop(s, b'#') {
            return Ok(());
        }
    }
}

pub(super) fn collect(bytes: &[u8], keys: &mut BTreeSet<String>) -> Result<()> {
    let mut s = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let before = keys.len();
    while !s.is_empty() {
        skip(&mut s);
        if s.is_empty() {
            break;
        }
        ensure!(
            pop(&mut s, b'@'),
            "unexpected text outside bibliography entry"
        );
        let kind = token(&mut s)?.to_ascii_lowercase();
        let end = if pop(&mut s, b'{') {
            b'}'
        } else {
            ensure!(pop(&mut s, b'('), "missing BibTeX group");
            b')'
        };
        if kind == "comment" {
            group(&mut s, end)?;
            continue;
        }
        if kind == "string" {
            token(&mut s)?;
            field(&mut s)?;
            pop(&mut s, b',');
            skip(&mut s);
            ensure!(pop(&mut s, end), "malformed string declaration");
            continue;
        }
        ensure!(
            kind.bytes().all(|b| b.is_ascii_alphabetic()) && kind != "preamble",
            "invalid bibliography entry type"
        );
        let key = token(&mut s)?;
        ensure!(
            keys.len() < 100_000 && keys.insert(key.to_owned()),
            "duplicate or excessive bibliography key {key}"
        );
        ensure!(pop(&mut s, b','), "missing separator after key {key}");
        let mut fields = BTreeSet::new();
        loop {
            skip(&mut s);
            if pop(&mut s, end) {
                break;
            }
            let name = token(&mut s)?.to_ascii_lowercase();
            ensure!(
                fields.len() < 512 && fields.insert(name),
                "duplicate or excessive fields in {key}"
            );
            field(&mut s)?;
            if pop(&mut s, end) {
                break;
            }
            ensure!(pop(&mut s, b','), "missing field separator in {key}");
        }
        ensure!(!fields.is_empty(), "empty bibliography entry {key}");
    }
    ensure!(keys.len() > before, "expected bibliography records");
    Ok(())
}
