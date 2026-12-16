/// Evaluate + - * / % ^ ( ) and `x` as multiply. None if `input` is not maths.
pub fn eval(input: &str) -> Option<String> {
    let s: String = input
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ',')
        .collect();
    if !s.starts_with(|c: char| c.is_ascii_digit() || "(-.".contains(c)) {
        return None;
    }
    // keep showing a result while the next number is still being typed
    let s = s.trim_end_matches(['+', '-', '*', 'x', '/', '%', '^', '(']);
    let mut p = Parser {
        s: s.as_bytes(),
        i: 0,
    };
    let v = p.sum()?;
    if p.i < p.s.len() || !v.is_finite() {
        return None;
    }
    Some(format(v))
}

fn format(v: f64) -> String {
    if v != 0.0 && (v.abs() >= 1e15 || v.abs() < 1e-9) {
        return format!("{v:e}");
    }
    let s = format!("{v:.10}");
    match s.trim_end_matches('0').trim_end_matches('.') {
        "-0" => "0".into(),
        t => t.into(),
    }
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn eat(&mut self, ops: &[u8]) -> Option<u8> {
        let c = *self.s.get(self.i)?;
        ops.contains(&c).then(|| {
            self.i += 1;
            c
        })
    }

    fn sum(&mut self) -> Option<f64> {
        let mut v = self.product()?;
        while let Some(op) = self.eat(b"+-") {
            let r = self.product()?;
            v = if op == b'+' { v + r } else { v - r };
        }
        Some(v)
    }

    fn product(&mut self) -> Option<f64> {
        let mut v = self.unary()?;
        loop {
            let op = match self.eat(b"*x/%") {
                Some(op) => op,
                // 2(3) and (2)(3) multiply
                None if self.s.get(self.i) == Some(&b'(') => b'*',
                None => break,
            };
            let r = self.unary()?;
            v = match op {
                b'/' => v / r,
                b'%' => v % r,
                _ => v * r,
            };
        }
        Some(v)
    }

    fn unary(&mut self) -> Option<f64> {
        if self.eat(b"-").is_some() {
            return Some(-self.unary()?);
        }
        let base = self.atom()?;
        if self.eat(b"^").is_some() {
            return Some(base.powf(self.unary()?));
        }
        Some(base)
    }

    fn atom(&mut self) -> Option<f64> {
        if self.eat(b"(").is_some() {
            let v = self.sum()?;
            // a missing ")" at the very end is fine
            return (self.eat(b")").is_some() || self.i == self.s.len()).then_some(v);
        }
        let start = self.i;
        while self.eat(b"0123456789.").is_some() {}
        std::str::from_utf8(&self.s[start..self.i])
            .ok()?
            .parse()
            .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::eval;

    #[test]
    fn maths() {
        for (q, a) in [
            ("2+3*4", "14"),
            ("(2+3)*4", "20"),
            ("-2^2", "-4"),
            ("0.1+0.2", "0.3"),
            ("1,000x3", "3000"),
            ("12+", "12"),
            ("3+32-(3)(3324234)", "-9972667"),
            ("2(3+1)", "8"),
            ("2*(3+1", "8"),
        ] {
            assert_eq!(eval(q).as_deref(), Some(a), "{q}");
        }
        for q in ["firefox", "7zip", "1/0", "", "-"] {
            assert_eq!(eval(q), None, "{q}");
        }
    }
}
