//! Local TeX decisions. Only selected branches may update the symbol table,
//! contribute prose, or add entries to the dependency graph.
use super::*;
use std::collections::BTreeMap;

mod expression;
use expression::Cursor;

#[derive(Default)]
pub(super) struct Scope {
    pub defs: BTreeMap<String, Definition>,
    flags: BTreeMap<String, bool>,
}

#[derive(Default)]
pub(super) struct Branches(Vec<Frame>);

struct Frame {
    parent: bool,
    active: bool,
    matched: bool,
    otherwise: bool,
    // In \ifcase, how many more \or tokens until the requested alternative?
    index: Option<i32>,
}

impl Branches {
    pub fn active(&self) -> bool {
        self.0.last().is_none_or(|frame| frame.active)
    }

    pub fn end(&self) -> Result<()> {
        ensure!(self.0.is_empty(), "unterminated TeX conditional");
        Ok(())
    }

    fn enter(&mut self, test: bool, index: Option<i32>) -> Result<()> {
        ensure!(self.0.len() < 48, "too many nested TeX conditionals");
        let parent = self.active();
        self.0.push(Frame {
            parent,
            active: parent && test,
            matched: test,
            otherwise: false,
            index,
        });
        Ok(())
    }

    pub fn delimiter(&mut self, cmd: &str) -> Result<()> {
        let top = self
            .0
            .last_mut()
            .with_context(|| format!("unexpected \\{cmd}"))?;
        if cmd == "fi" {
            self.0.pop();
            return Ok(());
        }
        ensure!(!top.otherwise, "unexpected \\{cmd} after \\else");
        if cmd == "else" {
            top.active = top.parent && !top.matched;
            top.otherwise = true;
        } else {
            let n = top.index.as_mut().context("\\or outside \\ifcase")?;
            *n = n.saturating_sub(1);
            top.active = top.parent && *n == 0;
            top.matched |= top.active;
        }
        Ok(())
    }

    // Do not parse arguments, evaluate numbers, open files or run setters
    // while skipping. TeX only counts primitive conditional tokens here.
    pub fn skip(&mut self, table: &Macros, cmd: &str) -> Result<()> {
        if table.primitive(cmd) {
            self.enter(false, (cmd == "ifcase").then_some(-1))?;
        }
        Ok(())
    }

    pub fn test<'a>(
        &mut self,
        table: &mut Macros,
        mut cmd: &'a str,
        src: &'a str,
        pos: &mut usize,
    ) -> Result<()> {
        let mut c = Cursor::new(src, *pos, table);
        let invert = cmd == "unless";
        if invert {
            cmd = c.control()?;
            ensure!(
                table.primitive(cmd) && cmd != "ifcase",
                "unknown or invalid \\unless predicate"
            );
        }
        let mut index = None;
        let value = match cmd {
            "ifdefined" => table.defined(c.control()?),
            "ifcsname" => {
                let name = c.until_endcsname()?;
                table.defined(&c.expanded(name)?)
            }
            "ifx" => {
                let l = c.token()?;
                let r = c.token()?;
                table.same(l, r)?
            }
            "if" => c.character()? == c.character()?,
            "ifnum" => c.comparison()?,
            "ifdim" => c.dimension()?,
            "ifodd" => c.integer()? % 2 != 0,
            "ifcase" => {
                let n = c.integer()?;
                index = Some(n);
                n == 0
            }
            name => table
                .flag_value(name)
                .context("unsupported TeX predicate")?,
        };
        *pos = c.pos;
        self.enter(value ^ invert, index)
    }
}

fn flag_setter(cmd: &str) -> Option<(&str, bool)> {
    cmd.strip_suffix("true")
        .map(|s| (s, true))
        .or_else(|| cmd.strip_suffix("false").map(|s| (s, false)))
}

pub(super) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && name.bytes().all(|b| b.is_ascii_alphabetic() || b == b'@')
}

impl Macros {
    pub fn check_size(&self) -> Result<()> {
        let n: usize = self
            .groups
            .iter()
            .chain([&self.base])
            .map(|s| s.defs.len() + s.flags.len())
            .sum();
        ensure!(n + self.counters.len() <= 4096, "too many TeX definitions");
        Ok(())
    }
    fn lookup(&self, flag: &str) -> Option<bool> {
        self.groups
            .iter()
            .rev()
            .chain([&self.base])
            .find_map(|s| s.flags.get(flag))
            .copied()
    }

    fn flag_value(&self, cmd: &str) -> Option<bool> {
        match cmd {
            "iftrue" => Some(true),
            "iffalse" => Some(false),
            _ => self.lookup(cmd.strip_prefix("if")?),
        }
    }

    pub fn primitive(&self, cmd: &str) -> bool {
        matches!(
            cmd,
            "if" | "ifnum" | "ifdim" | "ifodd" | "ifcase" | "ifdefined" | "ifx" | "ifcsname"
        ) || self.flag_value(cmd).is_some()
    }

    fn defined(&self, cmd: &str) -> bool {
        self.definition(cmd).is_some()
            || self.primitive(cmd)
            || flag_setter(cmd).is_some_and(|(name, _)| self.lookup(name).is_some())
            || matches!(
                cmd,
                "relax"
                    | "documentclass"
                    | "usepackage"
                    | "input"
                    | "include"
                    | "def"
                    | "newcommand"
                    | "newif"
                    | "begin"
                    | "end"
                    | "XeTeXversion"
                    | "XeTeXrevision"
                    | "numexpr"
                    | "dimexpr"
                    | "section"
                    | "textbf"
                    | "emph"
                    | "empty"
                    | "@empty"
            )
    }

    fn same(&self, l: &str, r: &str) -> Result<bool> {
        if l == r {
            return Ok(true);
        }
        let (Some(l), Some(r)) = (l.strip_prefix('\\'), r.strip_prefix('\\')) else {
            return Ok(false);
        };
        if let (Some(a), Some(b)) = (self.flag_value(l), self.flag_value(r)) {
            return Ok(a == b);
        }
        if let (Some(a), Some(b)) = (self.definition(l), self.definition(r)) {
            return Ok(a == b);
        }
        if matches!(l, "empty" | "@empty") || matches!(r, "empty" | "@empty") {
            let name = if matches!(l, "empty" | "@empty") {
                r
            } else {
                l
            };
            return Ok(matches!(name, "empty" | "@empty")
                || self
                    .definition(name)
                    .is_some_and(|d| d.parameters == 0 && d.body.is_empty() && !d.long));
        }
        Ok(!self.defined(l) && !self.defined(r))
    }

    pub fn setter<'a>(&self, cmd: &'a str) -> Option<(&'a str, bool)> {
        let (flag, value) = flag_setter(cmd)?;
        self.lookup(flag).map(|_| (flag, value))
    }

    pub fn assign(&mut self, cmd: &str, src: &str, pos: &mut usize) -> Result<()> {
        let mut c = Cursor::new(src, *pos, self);
        let (name, value) = match cmd {
            "newif" => (
                c.control()?
                    .strip_prefix("if")
                    .context("\\newif expects \\ifNAME")?,
                false,
            ),
            "newboolean" | "provideboolean" => (c.group()?, false),
            "setboolean" => {
                let name = c.group()?;
                ensure!(self.lookup(name).is_some(), "undeclared TeX boolean {name}");
                let value = c.group()?.trim().to_ascii_lowercase();
                ensure!(
                    matches!(value.as_str(), "true" | "false"),
                    "dynamic boolean value"
                );
                (name, value == "true")
            }
            _ => self.setter(cmd).context("unknown TeX switch")?,
        };
        *pos = c.pos;
        ensure!(valid_name(name), "invalid TeX switch name");
        if matches!(cmd, "newif" | "newboolean" | "provideboolean") {
            if cmd == "provideboolean" && self.lookup(name).is_some() {
                return Ok(());
            }
            ensure!(
                !self.defined(&format!("if{name}"))
                    && !self.defined(&format!("{name}true"))
                    && !self.defined(&format!("{name}false")),
                "duplicate or reserved TeX switch"
            );
        }
        self.scope_mut().flags.insert(name.to_owned(), value);
        self.check_size()
    }

    // Track explicitly declared counters only. A class may update its own
    // counters implicitly, so leave those commands intact and refuse tests
    // which would require guessing their value.
    pub fn counter(
        &mut self,
        cmd: &str,
        src: &str,
        pos: &mut usize,
        argument: bool,
        out: &mut String,
    ) -> Result<()> {
        let mut c = Cursor::new(src, *pos, self);
        let name = c.group()?;
        if cmd != "newcounter" && !self.counters.contains_key(name) {
            out.push('\\');
            out.push_str(cmd);
            return Ok(());
        }
        ensure!(valid_name(name), "invalid TeX counter");
        let old = self.counters.get(name).copied().unwrap_or(0);
        if matches!(cmd, "value" | "arabic") {
            out.push_str(&old.to_string());
            *pos = c.pos;
            return Ok(());
        }
        ensure!(!argument, "counter change in TeX path");
        let value = match cmd {
            "newcounter" => {
                ensure!(!self.counters.contains_key(name), "duplicate TeX counter");
                ensure!(
                    !src[c.pos..].trim_start().starts_with('['),
                    "counter resets require full TeX"
                );
                Some(0)
            }
            "setcounter" | "addtocounter" => {
                let mut number = Cursor::new(c.group()?, 0, self);
                let n = number.integer()?;
                number.finish()?;
                if cmd == "setcounter" {
                    Some(n)
                } else {
                    old.checked_add(n)
                }
            }
            _ => old.checked_add(1),
        }
        .filter(|v| *v != i32::MIN)
        .context("TeX counter overflow")?;
        *pos = c.pos;
        self.counters.insert(name.to_owned(), value);
        self.check_size()
    }

    pub fn choose(&self, cmd: &str, src: &str, pos: &mut usize) -> Result<Range<usize>> {
        let mut c = Cursor::new(src, *pos, self);
        let test = match cmd {
            "ifthenelse" => {
                let mut expr = Cursor::new(c.group()?, 0, self);
                let value = expr.boolean(0)?;
                expr.finish()?;
                value
            }
            "ifstrequal" => c.group()? == c.group()?,
            "ifdef" | "ifundef" | "ifdefempty" | "ifdefstring" => {
                let name = c.macro_name()?;
                match cmd {
                    "ifdef" => self.defined(name),
                    "ifundef" => !self.defined(name) || name == "relax",
                    "ifdefempty" => self
                        .definition(name)
                        .is_some_and(|d| d.parameters == 0 && d.body.is_empty()),
                    _ => {
                        let expected = c.group()?;
                        self.definition(name)
                            .is_some_and(|d| d.parameters == 0 && d.body == expected)
                    }
                }
            }
            "ifcsdef" | "ifcsundef" | "@ifundefined" => {
                let raw = c.group()?;
                let name = c.expanded(raw)?;
                ensure!(valid_name(&name), "unsupported conditional command name");
                self.defined(&name) == (cmd == "ifcsdef")
            }
            _ => bail!("unsupported dynamic TeX conditional: \\{cmd}"),
        };
        let yes = c.group_range()?;
        let no = c.group_range()?;
        *pos = c.pos;
        Ok(if test { yes } else { no })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selected(src: &str) -> Result<String> {
        Macros::default().expand(src, &mut |_, r| {
            bail!("unexpected reference: {:?}", r.names)
        })
    }
    #[test]
    fn primitive_choices_and_operand_boundaries() -> Result<()> {
        for src in [
            r"\iftrue Good\else\input{missing}\fi",
            r"\ifnum\numexpr(2+5)*3/2\relax=11 Good\else bad\fi",
            r"\ifodd-87 Good\else bad\fi",
            r"\ifdim1in>70pt Good\else bad\fi",
            r"\ifcase 2 bad\or worse\or Good\or worst\else bad\fi",
            r"\ifcase -1 bad\or worse\else Good\fi",
            r"\iffalse\ifnum\notEvaluated=42 bad\fi\else Good\fi",
            r"\def\name{A}\if\name A Good\else bad\fi",
            r"\def\name{A}\def\other{A}\ifx\name\other Good\else bad\fi",
            r"\def\name{A}\unless\ifx\name\undefined Good\else bad\fi",
            r"\def\name{A}\ifcsname name\endcsname Good\else bad\fi",
            r"\newcounter{edition}\setcounter{edition}{4}\addtocounter{edition}{-2}\stepcounter{edition}\ifnum\value{edition}=3 Good\else bad\fi",
            r"\newif\ifdraft\drafttrue\ifx\ifdraft\iftrue Good\else bad\fi",
            r"\def\selector{2}\ifcase\selector bad\or worse\or Good\fi",
            r"\def\choice#1{\ifnum#1>0 Good\else bad\fi}\choice{2}",
        ] {
            let value = selected(src)?;
            assert_eq!(value.trim(), "Good", "{src}");
        }
        Ok(())
    }
    #[test]
    fn package_predicates_and_scopes() -> Result<()> {
        assert_eq!(
            selected(
                r"\newif\ifdraft\begingroup\drafttrue\def\private{X}\endgroup\ifdraft bad\else\ifdefined\private bad\else Good\fi\fi"
            )?,
            "{}Good"
        );
        for src in [
            r"\newboolean{draft}\setboolean{draft}{true}\ifthenelse{\boolean{draft}\AND\NOT\isodd{4}}{Good}{\input{bad}}",
            r"\def\N{9}\ifthenelse{\(\isodd{\N}\or\N<1\)\and\lengthtest{4pt<1cm}}{Good}{bad}",
            r"\def\P#1{root/#1}\ifthenelse{\equal{\P{a}}{root/a}}{Good}{bad}",
            r"\def\name{A}\ifdef{\name}{Good}{bad}",
            r"\def\name{A}\ifdefstring{\name}{A}{Good}{bad}",
            r"\def\blank{}\ifdefempty{\blank}{Good}{bad}",
            r"\ifcsundef{unknown}{Good}{bad}",
            r"\@ifundefined{unknown}{Good}{bad}",
            r"\ifstrequal{left}{right}{bad}{Good}",
        ] {
            assert_eq!(selected(src)?.trim(), "Good", "{src}");
        }
        Ok(())
    }
    #[test]
    fn unknown_unbalanced_and_oversized_tests_stop() {
        for src in [
            r"\ifundefinedPredicate A\else B\fi",
            r"\ifnum\unknown=3 A\fi",
            r"\ifnum\numexpr2/0\relax>3 A\fi",
            r"\ifnum\numexpr2147483647+1\relax>3 A\fi",
            r"\ifdim\linewidth>1mm A\fi",
            r"\iftrue A",
            r"\iffalse\else X\else Y\fi",
            r"\ifthenelse{\boolean{undeclared}}{yes}{no}",
            r"\ifthenelse{\equal{\input{outside}}{X}}{A}{B}",
            r"\iftrue A\else\write18{no}\fi",
            r"\iftrue A\or B\fi",
            r"\def\rec{\rec}\ifnum\rec>1 A\fi",
            r"\fi",
        ] {
            assert!(selected(src).is_err(), "{src}");
        }
        assert!(selected(&(r"\iftrue ".repeat(49) + &r"\fi ".repeat(49))).is_err());
    }
}
