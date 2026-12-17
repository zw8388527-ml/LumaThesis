//! Restricted operands for TeX primitives and the LaTeX ifthen package.
//! No expression is sent to a shell, external program or scripting engine.
use super::*;

pub(super) struct Cursor<'s, 'm> {
    text: &'s str,
    pub pos: usize,
    macros: &'m Macros,
}

impl<'s, 'm> Cursor<'s, 'm> {
    pub fn new(text: &'s str, pos: usize, macros: &'m Macros) -> Self {
        Self { text, pos, macros }
    }
    fn space(&mut self) {
        space(self.text.as_bytes(), &mut self.pos);
    }
    pub fn finish(&mut self) -> Result<()> {
        self.space();
        ensure!(self.pos == self.text.len(), "unresolved TeX expression");
        Ok(())
    }
    fn eat(&mut self, s: &str) -> bool {
        self.space();
        if let Some(rest) = self.text[self.pos..].strip_prefix(s) {
            if s.starts_with('\\')
                && s.ends_with(|c: char| c.is_ascii_alphabetic())
                && rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '@')
            {
                return false;
            }
            self.pos += s.len();
            true
        } else {
            false
        }
    }
    pub fn token(&mut self) -> Result<&'s str> {
        self.space();
        let start = self.pos;
        let tail = &self.text[start..];
        if tail.starts_with('\\') {
            let matched = COMMAND
                .find(tail)
                .filter(|m| m.start() == 0)
                .context("invalid control sequence")?;
            self.pos += matched.len();
            if matched
                .as_str()
                .ends_with(|c: char| c.is_ascii_alphabetic() || c == '@')
            {
                self.space();
            }
            return Ok(matched.as_str());
        }
        self.pos += tail
            .chars()
            .next()
            .context("missing TeX conditional operand")?
            .len_utf8();
        Ok(&self.text[start..self.pos])
    }
    pub fn control(&mut self) -> Result<&'s str> {
        self.token()?
            .strip_prefix('\\')
            .context("conditional requires a control sequence")
    }
    pub fn character(&mut self) -> Result<char> {
        let t = self.token()?;
        let value = if let Some(name) = t.strip_prefix('\\') {
            let def = self
                .macros
                .definition(name)
                .context("unknown \\if operand")?;
            ensure!(def.parameters == 0, "unsupported \\if operand");
            self.expanded(&def.body)?
        } else {
            t.to_owned()
        };
        ensure!(value.chars().count() == 1, "expected a single character");
        Ok(value.chars().next().unwrap())
    }
    pub fn until_endcsname(&mut self) -> Result<&'s str> {
        self.space();
        let end = self.text[self.pos..]
            .find("\\endcsname")
            .context("missing \\endcsname")?
            + self.pos;
        let name = &self.text[self.pos..end];
        self.pos = end;
        ensure!(self.eat("\\endcsname"), "missing \\endcsname");
        Ok(name)
    }
    pub fn group_range(&mut self) -> Result<Range<usize>> {
        self.space();
        block(self.text.as_bytes(), &mut self.pos, b'{', b'}')
    }
    pub fn group(&mut self) -> Result<&'s str> {
        Ok(&self.text[self.group_range()?])
    }
    pub fn macro_name(&mut self) -> Result<&'s str> {
        self.space();
        if self.text[self.pos..].starts_with('{') {
            let mut c = Self::new(self.group()?, 0, self.macros);
            let name = c.control()?;
            c.finish()?;
            Ok(name)
        } else {
            self.control()
        }
    }

    // Only explicit project macros are expanded in predicates. In particular,
    // do not call the normal input visitor when evaluating \equal or integers.
    fn expand_into(&mut self, out: &mut String, depth: usize) -> Result<()> {
        ensure!(depth < 24, "recursive TeX conditional operand");
        self.macros.charge(self.text.len())?;
        while let Some(i) = self.text[self.pos..].find('\\') {
            out.push_str(&self.text[self.pos..self.pos + i]);
            self.pos += i;
            let name = self.control()?;
            if matches!(name, "value" | "arabic") {
                let key = self.group()?;
                let value = self
                    .macros
                    .counters
                    .get(key)
                    .context("unresolved TeX counter")?;
                out.push_str(&value.to_string());
                continue;
            }
            let d = self
                .macros
                .definition(name)
                .with_context(|| format!("unresolved conditional macro: \\{name}"))?;
            let expanded = d.apply(self.text, &mut self.pos)?;
            Cursor::new(&expanded, 0, self.macros).expand_into(out, depth + 1)?;
        }
        out.push_str(&self.text[self.pos..]);
        ensure!(out.len() <= 65536, "oversized conditional argument");
        Ok(())
    }
    pub fn expanded(&self, text: &str) -> Result<String> {
        let mut out = String::new();
        Cursor::new(text, 0, self.macros).expand_into(&mut out, 0)?;
        Ok(out)
    }
    fn operand(&mut self) -> Result<String> {
        self.space();
        if self.text[self.pos..].starts_with('\\') {
            let name = self.control()?;
            if matches!(name, "value" | "arabic") {
                let key = self.group()?;
                let value = self
                    .macros
                    .counters
                    .get(key)
                    .context("unresolved TeX counter")?;
                return Ok(value.to_string());
            }
            let d = self
                .macros
                .definition(name)
                .context("unknown numeric TeX macro")?;
            let value = d.apply(self.text, &mut self.pos)?;
            return self.expanded(&value);
        }
        let start = self.pos;
        while self
            .text
            .as_bytes()
            .get(self.pos)
            .is_some_and(u8::is_ascii_digit)
        {
            self.pos += 1;
        }
        ensure!(
            self.pos != start && self.pos - start <= 10,
            "expected a decimal TeX number"
        );
        Ok(self.text[start..self.pos].to_owned())
    }
    fn sign(&mut self) -> i32 {
        let mut sign = 1;
        loop {
            if self.eat("-") {
                sign = -sign;
            } else if !self.eat("+") {
                return sign;
            }
        }
    }
    fn atom(&mut self, depth: usize, in_expr: bool) -> Result<i32> {
        ensure!(depth <= 24, "too many nested TeX arithmetic expressions");
        let sign = self.sign();
        let n = if self.eat("\\numexpr") {
            let n = self.sum(depth + 1)?;
            self.eat("\\relax");
            n
        } else if in_expr && self.eat("(") {
            let n = self.sum(depth + 1)?;
            ensure!(self.eat(")"), "missing closing parenthesis in \\numexpr");
            n
        } else {
            self.operand()?
                .trim()
                .parse()
                .context("unsupported TeX integer operand")?
        };
        sign.checked_mul(n)
            .filter(|v| *v != i32::MIN)
            .context("TeX integer overflow")
    }
    fn sum(&mut self, depth: usize) -> Result<i32> {
        let mut value = 0i32;
        let mut sign = 1i32;
        loop {
            let mut term = self.atom(depth, true)?;
            loop {
                if self.eat("*") {
                    term = term
                        .checked_mul(self.atom(depth, true)?)
                        .filter(|v| *v != i32::MIN)
                        .context("TeX product overflow")?;
                } else if self.eat("/") {
                    let n = self.atom(depth, true)?;
                    ensure!(n != 0, "division by zero in \\numexpr");
                    // TeX rounds to nearest, ties away from zero.
                    term = (f64::from(term) / f64::from(n)).round() as i32;
                } else {
                    break;
                }
            }
            value = value
                .checked_add(sign * term)
                .filter(|v| *v != i32::MIN)
                .context("TeX sum overflow")?;
            if self.eat("+") {
                sign = 1;
            } else if self.eat("-") {
                sign = -1;
            } else {
                return Ok(value);
            }
        }
    }
    pub fn integer(&mut self) -> Result<i32> {
        let value = self.atom(0, false)?;
        self.eat("\\relax");
        Ok(value)
    }
    fn operator(&mut self) -> Result<&'s str> {
        let op = self.token()?;
        ensure!(
            matches!(op, "<" | "=" | ">"),
            "expected <, = or > in TeX comparison"
        );
        Ok(op)
    }
    pub fn comparison(&mut self) -> Result<bool> {
        let a = self.integer()?;
        let op = self.operator()?;
        let b = self.integer()?;
        Ok(compare(a, op, b))
    }
    fn scaled(&mut self) -> Result<i32> {
        let sign = self.sign();
        let start = self.pos;
        if self.text[self.pos..].starts_with('\\') {
            let literal = self.operand()?;
            let mut c = Cursor::new(&literal, 0, self.macros);
            let value = c.scaled()?;
            c.finish()?;
            return Ok(sign * value);
        }
        while self
            .text
            .as_bytes()
            .get(self.pos)
            .is_some_and(|b| b.is_ascii_digit() || *b == b'.')
        {
            self.pos += 1;
        }
        let n = self.text[start..self.pos].parse::<f64>()?;
        let units = [
            ("pt", 1.),
            ("pc", 12.),
            ("in", 72.27),
            ("cm", 72.27 / 2.54),
            ("mm", 72.27 / 25.4),
            ("bp", 72.27 / 72.),
            ("sp", 1. / 65536.),
        ];
        let scale = units
            .into_iter()
            .find(|(k, _)| self.eat(k))
            .context("expected an absolute TeX dimension")?
            .1;
        let value = (n * scale * 65536.).round();
        ensure!(value < (1 << 30) as f64, "dimension too large");
        self.eat("\\relax");
        Ok(sign * value as i32)
    }
    pub fn dimension(&mut self) -> Result<bool> {
        let a = self.scaled()?;
        let op = self.operator()?;
        let b = self.scaled()?;
        Ok(compare(a, op, b))
    }
    pub fn boolean(&mut self, depth: usize) -> Result<bool> {
        ensure!(depth <= 24, "too many nested ifthen expressions");
        let mut value = false;
        let mut and = false;
        loop {
            let invert = self.eat("\\not") || self.eat("\\NOT");
            let next = if self.eat("\\(") {
                let v = self.boolean(depth + 1)?;
                ensure!(self.eat("\\)"), "unclosed ifthen group");
                v
            } else if self.eat("\\equal") {
                let a = self.group()?;
                let b = self.group()?;
                self.expanded(a)? == self.expanded(b)?
            } else if self.eat("\\boolean") {
                let flag = self.group()?;
                self.macros
                    .flag_value(&format!("if{flag}"))
                    .context("undeclared ifthen boolean")?
            } else if self.eat("\\isundefined") {
                !self.macros.defined(self.macro_name()?)
            } else if self.eat("\\isodd") {
                let mut c = Self::new(self.group()?, 0, self.macros);
                let odd = c.integer()? % 2 != 0;
                c.finish()?;
                odd
            } else if self.eat("\\lengthtest") {
                let mut c = Self::new(self.group()?, 0, self.macros);
                let pass = c.dimension()?;
                c.finish()?;
                pass
            } else {
                self.comparison()?
            };
            let next = next ^ invert;
            value = if and { value && next } else { value || next };
            if self.eat("\\and") || self.eat("\\AND") {
                and = true;
            } else if self.eat("\\or") || self.eat("\\OR") {
                and = false;
            } else {
                return Ok(value);
            }
        }
    }
}

fn compare(a: i32, op: &str, b: i32) -> bool {
    match op {
        "<" => a < b,
        ">" => a > b,
        _ => a == b,
    }
}
