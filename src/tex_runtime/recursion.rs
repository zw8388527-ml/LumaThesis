//! Recursive calls must be guarded. Unroll a finite prefix and leave an
//! undefined control at every boundary. The instrumented engine runs FIRST,
//! so reaching a boundary aborts before running the original recursion.
use super::*;
use regex::Regex;
use std::sync::LazyLock;

pub(super) const DEPTH: usize = 512;
pub(super) const TRAP: &str = "\\QtRuntimeRecursionBoundary";

// Strip acyclic leaves from the call graph. The remaining macros are
// recursive or wrappers that can reach a cycle, including mutual recursion.
pub(super) fn candidates(
    defs: &BTreeMap<String, tex_syntax::Definition>,
    callers: &BTreeMap<String, Vec<String>>,
) -> BTreeSet<String> {
    let mut degrees: BTreeMap<_, usize> = defs.keys().map(|n| (n.as_str(), 0)).collect();
    for (callee, parents) in callers {
        if defs.contains_key(callee) {
            for parent in parents {
                *degrees.get_mut(parent.as_str()).unwrap() += 1;
            }
        }
    }
    let mut todo: Vec<_> = degrees
        .iter()
        .filter_map(|(&n, &d)| (d == 0).then_some(n))
        .collect();
    while let Some(child) = todo.pop() {
        for p in callers.get(child).into_iter().flatten() {
            let d = degrees.get_mut(p.as_str()).unwrap();
            *d -= 1;
            if *d == 0 {
                todo.push(p.as_str());
            }
        }
    }
    degrees
        .into_iter()
        .filter(|&(_, n)| n > 0)
        .map(|(name, _)| name.to_owned())
        .collect()
}

// Normalize only simple literal integer steps. Keeping \value, \count,
// layout dimensions etc. untouched lets the engine decide their values.
static STEP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\\(?:(?:number|the)\s*\\)?numexpr\s*([+-]?\d{1,10})\s*([+-])\s*(\d{1,10})\s*\\relax\b",
    )
    .unwrap()
});
static EXPAND: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\\expandafter\s*\\([A-Za-z@]+)\s*\\expandafter\s*\{\s*([+-]?\d+)\s*\}").unwrap()
});

pub(super) fn fold(body: &str, recursive: &BTreeSet<String>) -> Result<String> {
    let clean = tex_syntax::visible(body)?;
    let mut last = 0;
    let mut out = String::new();
    for c in STEP.captures_iter(&clean) {
        let m = c.get(0).unwrap();
        if m.start() < last || m.as_str() != &body[m.range()] {
            continue;
        }
        let a: i32 = c[1].parse()?;
        let b: i32 = c[3].parse()?;
        let step = if &c[2] == "+" {
            a.checked_add(b)
        } else {
            a.checked_sub(b)
        }
        .filter(|v| *v != i32::MIN)
        .context("recursive TeX integer overflow")?;
        out.push_str(&body[last..m.start()]);
        out.push_str(&step.to_string());
        last = branches::skip(body, m.end());
    }
    out.push_str(&body[last..]);
    if !out.contains("\\expandafter") {
        return Ok(out);
    }
    let clean = tex_syntax::visible(&out)?;
    let mut replaced = String::new();
    last = 0;
    for c in EXPAND.captures_iter(&clean) {
        if recursive.contains(&c[1]) {
            let m = c.get(0).unwrap();
            replaced.push_str(&out[last..m.start()]);
            replaced.push_str(&format!("\\{}{{{}}}", &c[1], &c[2]));
            last = m.end();
        }
    }
    replaced.push_str(&out[last..]);
    Ok(replaced)
}

static COMPARE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\\ifnum\s*([+-]?\d{1,10})\s*([<>=])\s*([+-]?\d{1,10})\s*$").unwrap()
});

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Guard {
    None,
    Checked,
    Boundary,
}

// A known false numeric arm can stop unrolling early. Never delete a
// possible call silently. A trap in the prepared file witnesses that the
// arm must actually be dormant when evaluated by TeX.
pub(super) fn guard(src: &str, nodes: &[Test], at: usize) -> Result<Guard> {
    let mut guard = Guard::None;
    for node in nodes {
        if !node.span.contains(&at) {
            continue;
        }
        let Some(arm) = node.bodies.iter().position(|b| b.contains(&at)) else {
            continue;
        };
        if matches!(node.command.as_str(), "iftrue" | "iffalse" | "loop") {
            continue;
        }
        guard = Guard::Checked;
        if node.command == "ifnum"
            && let Some(c) = COMPARE.captures(&src[node.span.start..node.bodies[0].start])
        {
            let left: i32 = c[1].parse()?;
            let right: i32 = c[3].parse()?;
            let pick = match &c[2] {
                "<" => left < right,
                ">" => left > right,
                _ => left == right,
            };
            if pick != (arm == 0) {
                return Ok(Guard::Boundary);
            }
        }
    }
    Ok(guard)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folds_checked_steps_without_evaluating_dynamic_counters() -> Result<()> {
        let cycle = BTreeSet::from(["A".to_owned()]);
        assert_eq!(
            fold(
                r"\expandafter\A\expandafter{\number\numexpr4-1\relax}",
                &cycle
            )?,
            r"\A{3}"
        );
        assert_eq!(fold(r"\A{\the\numexpr-3+7\relax}", &cycle)?, r"\A{4}");
        let dynamic = r"\A{\number\numexpr\value{page}-1\relax}";
        assert_eq!(fold(dynamic, &cycle)?, dynamic);
        assert!(fold(r"\A{\number\numexpr2147483647+1\relax}", &cycle).is_err());
        Ok(())
    }
    #[test]
    fn mutual_calls_need_a_guard_on_every_cycle() -> Result<()> {
        let mut text = BTreeMap::from([(
            "a.tex".into(),
            r"\def\A#1{\ifnum#1>0 X\B{\number\numexpr#1-1\relax}\else Y\fi}\def\B#1{\A{#1}}\A{3}"
                .into(),
        )]);
        let (_, names) = calls::expand(&mut text)?;
        assert_eq!(names, BTreeSet::from(["A".into(), "B".into()]));
        assert_eq!(text["a.tex"].matches(TRAP).count(), 1);
        Ok(())
    }
}
