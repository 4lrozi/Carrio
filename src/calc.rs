#[derive(Debug, Clone, PartialEq)]
pub struct CalcResult {
    pub value: String,
    pub subtitle: String,
}

pub fn evaluate(input: &str) -> Option<CalcResult> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Some(unit_res) = try_convert_units(trimmed) {
        return Some(unit_res);
    }

    try_eval_math(trimmed)
}

#[derive(Copy, Clone, PartialEq)]
enum UnitKind {
    Length(f64), // factor to meters
    Weight(f64), // factor to grams
    Temp(TempUnit),
    Data(f64), // factor to bytes (1024-based)
}

#[derive(Copy, Clone, PartialEq)]
enum TempUnit {
    C,
    F,
    K,
}

fn parse_unit(raw: &str) -> Option<(UnitKind, &'static str)> {
    match raw.to_ascii_lowercase().as_str() {
        // Length
        "mm" | "millimeter" | "millimeters" => Some((UnitKind::Length(0.001), "mm")),
        "cm" | "centimeter" | "centimeters" => Some((UnitKind::Length(0.01), "cm")),
        "m" | "meter" | "meters" => Some((UnitKind::Length(1.0), "m")),
        "km" | "kilometer" | "kilometers" => Some((UnitKind::Length(1000.0), "km")),
        "in" | "inch" | "inches" => Some((UnitKind::Length(0.0254), "in")),
        "ft" | "foot" | "feet" => Some((UnitKind::Length(0.3048), "ft")),
        "yd" | "yard" | "yards" => Some((UnitKind::Length(0.9144), "yd")),
        "mi" | "mile" | "miles" => Some((UnitKind::Length(1609.344), "mi")),
        // Weight
        "g" | "gram" | "grams" => Some((UnitKind::Weight(1.0), "g")),
        "kg" | "kilogram" | "kilograms" => Some((UnitKind::Weight(1000.0), "kg")),
        "oz" | "ounce" | "ounces" => Some((UnitKind::Weight(28.349523125), "oz")),
        "lb" | "lbs" | "pound" | "pounds" => Some((UnitKind::Weight(453.59237), "lb")),
        // Temperature
        "c" | "celsius" => Some((UnitKind::Temp(TempUnit::C), "°C")),
        "f" | "fahrenheit" => Some((UnitKind::Temp(TempUnit::F), "°F")),
        "k" | "kelvin" => Some((UnitKind::Temp(TempUnit::K), "K")),
        // Data (1024-based)
        "b" | "byte" | "bytes" => Some((UnitKind::Data(1.0), "B")),
        "kb" => Some((UnitKind::Data(1024.0), "KB")),
        "mb" => Some((UnitKind::Data(1024.0 * 1024.0), "MB")),
        "gb" => Some((UnitKind::Data(1024.0 * 1024.0 * 1024.0), "GB")),
        "tb" => Some((UnitKind::Data(1024.0 * 1024.0 * 1024.0 * 1024.0), "TB")),
        _ => None,
    }
}

fn split_num_and_unit(token: &str) -> Option<(f64, &str)> {
    let bytes = token.as_bytes();
    let mut idx = 0usize;
    if idx < bytes.len() && (bytes[idx] == b'+' || bytes[idx] == b'-') {
        idx += 1;
    }
    let mut has_digit = false;
    let mut has_dot = false;
    while idx < bytes.len() {
        let b = bytes[idx];
        if b.is_ascii_digit() {
            has_digit = true;
            idx += 1;
        } else if b == b'.' && !has_dot {
            has_dot = true;
            idx += 1;
        } else {
            break;
        }
    }
    if !has_digit || idx >= bytes.len() {
        return None;
    }
    let num: f64 = token[..idx].parse().ok()?;
    let unit = token[idx..].trim();
    if unit.is_empty() {
        return None;
    }
    Some((num, unit))
}

fn try_convert_units(input: &str) -> Option<CalcResult> {
    let parts: Vec<&str> = input.split_whitespace().collect();
    let (val, from_str, to_str) = match parts.as_slice() {
        [num_str, from, kw, to] if kw.eq_ignore_ascii_case("to") || kw.eq_ignore_ascii_case("in") => {
            let num: f64 = num_str.parse().ok()?;
            (num, *from, *to)
        }
        [num_from, kw, to] if kw.eq_ignore_ascii_case("to") || kw.eq_ignore_ascii_case("in") => {
            let (num, from) = split_num_and_unit(num_from)?;
            (num, from, *to)
        }
        _ => return None,
    };

    if !val.is_finite() {
        return None;
    }

    let (from_kind, _) = parse_unit(from_str)?;
    let (to_kind, to_label) = parse_unit(to_str)?;

    let converted = match (from_kind, to_kind) {
        (UnitKind::Length(f1), UnitKind::Length(f2)) => val * f1 / f2,
        (UnitKind::Weight(f1), UnitKind::Weight(f2)) => val * f1 / f2,
        (UnitKind::Data(f1), UnitKind::Data(f2)) => val * f1 / f2,
        (UnitKind::Temp(t1), UnitKind::Temp(t2)) => {
            let celsius = match t1 {
                TempUnit::C => val,
                TempUnit::F => (val - 32.0) * 5.0 / 9.0,
                TempUnit::K => val - 273.15,
            };
            match t2 {
                TempUnit::C => celsius,
                TempUnit::F => celsius * 9.0 / 5.0 + 32.0,
                TempUnit::K => celsius + 273.15,
            }
        }
        _ => return None,
    };

    if !converted.is_finite() {
        return None;
    }

    Some(CalcResult {
        value: format!("{} {}", format_number(converted), to_label),
        subtitle: "Unit Converter — Press Enter to copy".to_string(),
    })
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Num(f64),
    Plus,
    Minus,
    Mul,
    Div,
    Pow,
    Percent,
    LParen,
    RParen,
    Ident(String),
}

fn tokenize(input: &str) -> Option<Vec<Token>> {
    let bytes = input.as_bytes();
    let mut i = 0usize;
    let mut tokens = Vec::new();

    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b.is_ascii_digit() || b == b'.' {
            let start = i;
            let mut dots = 0;
            let mut digits = 0;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                if bytes[i] == b'.' {
                    dots += 1;
                } else {
                    digits += 1;
                }
                i += 1;
            }
            if dots > 1 || digits == 0 {
                return None;
            }
            let n: f64 = input[start..i].parse().ok()?;
            tokens.push(Token::Num(n));
            continue;
        }
        if b.is_ascii_alphabetic() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                i += 1;
            }
            tokens.push(Token::Ident(input[start..i].to_ascii_lowercase()));
            continue;
        }
        let tok = match b {
            b'+' => Token::Plus,
            b'-' => Token::Minus,
            b'*' => Token::Mul,
            b'/' => Token::Div,
            b'^' => Token::Pow,
            b'%' => Token::Percent,
            b'(' => Token::LParen,
            b')' => Token::RParen,
            _ => return None,
        };
        tokens.push(tok);
        i += 1;
    }

    Some(tokens)
}

fn has_calculation_signal(tokens: &[Token]) -> bool {
    tokens.iter().any(|t| match t {
        Token::Plus
        | Token::Mul
        | Token::Div
        | Token::Pow
        | Token::Percent
        | Token::LParen => true,
        Token::Minus => tokens.len() > 2,
        Token::Ident(_) => true,
        Token::Num(_) | Token::RParen => false,
    })
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn starts_value(tok: Option<&Token>) -> bool {
        matches!(
            tok,
            Some(Token::Num(_))
                | Some(Token::LParen)
                | Some(Token::Ident(_))
                | Some(Token::Plus)
                | Some(Token::Minus)
        )
    }

    fn parse_expr(&mut self) -> Option<(f64, bool)> {
        let (mut lhs, mut lhs_pct) = self.parse_term()?;
        while let Some(op) = self.peek().cloned() {
            match op {
                Token::Plus | Token::Minus => {
                    self.pos += 1;
                    let (rhs, rhs_pct) = self.parse_term()?;
                    if rhs_pct {
                        lhs = match op {
                            Token::Plus => lhs + lhs * rhs,
                            Token::Minus => lhs - lhs * rhs,
                            _ => unreachable!(),
                        };
                    } else {
                        lhs = match op {
                            Token::Plus => lhs + rhs,
                            Token::Minus => lhs - rhs,
                            _ => unreachable!(),
                        };
                    }
                    lhs_pct = false;
                }
                _ => break,
            }
        }
        Some((lhs, lhs_pct))
    }

    fn parse_term(&mut self) -> Option<(f64, bool)> {
        let (mut lhs, mut lhs_pct) = self.parse_power()?;
        while let Some(op) = self.peek().cloned() {
            match op {
                Token::Mul => {
                    self.pos += 1;
                    let (rhs, _) = self.parse_power()?;
                    lhs *= rhs;
                    lhs_pct = false;
                }
                Token::Div => {
                    self.pos += 1;
                    let (rhs, _) = self.parse_power()?;
                    if rhs == 0.0 {
                        return None;
                    }
                    lhs /= rhs;
                    lhs_pct = false;
                }
                Token::Percent if Self::starts_value(self.tokens.get(self.pos + 1)) => {
                    self.pos += 1;
                    let (rhs, _) = self.parse_power()?;
                    if rhs == 0.0 {
                        return None;
                    }
                    lhs %= rhs;
                    lhs_pct = false;
                }
                _ => break,
            }
        }
        Some((lhs, lhs_pct))
    }

    fn parse_power(&mut self) -> Option<(f64, bool)> {
        let (base, is_pct) = self.parse_unary()?;
        if matches!(self.peek(), Some(Token::Pow)) {
            self.pos += 1;
            let (exp, _) = self.parse_power()?;
            return Some((base.powf(exp), false));
        }
        Some((base, is_pct))
    }

    fn parse_unary(&mut self) -> Option<(f64, bool)> {
        match self.peek().cloned() {
            Some(Token::Plus) => {
                self.pos += 1;
                self.parse_unary()
            }
            Some(Token::Minus) => {
                self.pos += 1;
                let (v, is_pct) = self.parse_unary()?;
                Some((-v, is_pct))
            }
            _ => self.parse_postfix(),
        }
    }

    fn parse_postfix(&mut self) -> Option<(f64, bool)> {
        let mut val = self.parse_primary()?;
        let mut is_pct = false;
        while matches!(self.peek(), Some(Token::Percent))
            && !Self::starts_value(self.tokens.get(self.pos + 1))
        {
            self.pos += 1;
            val /= 100.0;
            is_pct = true;
        }
        Some((val, is_pct))
    }

    fn parse_primary(&mut self) -> Option<f64> {
        match self.peek().cloned()? {
            Token::Num(n) => {
                self.pos += 1;
                Some(n)
            }
            Token::LParen => {
                self.pos += 1;
                let (v, _) = self.parse_expr()?;
                if !matches!(self.peek(), Some(Token::RParen)) {
                    return None;
                }
                self.pos += 1;
                Some(v)
            }
            Token::Ident(name) => {
                self.pos += 1;
                match name.as_str() {
                    "pi" => Some(std::f64::consts::PI),
                    "sqrt" => {
                        if !matches!(self.peek(), Some(Token::LParen)) {
                            return None;
                        }
                        self.pos += 1;
                        let (arg, _) = self.parse_expr()?;
                        if !matches!(self.peek(), Some(Token::RParen)) || arg < 0.0 {
                            return None;
                        }
                        self.pos += 1;
                        Some(arg.sqrt())
                    }
                    "abs" => {
                        if !matches!(self.peek(), Some(Token::LParen)) {
                            return None;
                        }
                        self.pos += 1;
                        let (arg, _) = self.parse_expr()?;
                        if !matches!(self.peek(), Some(Token::RParen)) {
                            return None;
                        }
                        self.pos += 1;
                        Some(arg.abs())
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

fn try_eval_math(input: &str) -> Option<CalcResult> {
    let tokens = tokenize(input)?;
    if tokens.is_empty() || !has_calculation_signal(&tokens) {
        return None;
    }

    let mut parser = Parser {
        tokens: &tokens,
        pos: 0,
    };
    let (val, _) = parser.parse_expr()?;
    if parser.pos != tokens.len() || !val.is_finite() {
        return None;
    }

    Some(CalcResult {
        value: format_number(val),
        subtitle: "Calculator — Press Enter to copy".to_string(),
    })
}

fn format_number(val: f64) -> String {
    let rounded = (val * 1_000_000.0).round() / 1_000_000.0;
    let clean = if rounded == 0.0 { 0.0 } else { rounded };
    let mut s = format!("{:.6}", clean);
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::evaluate;

    #[test]
    fn bare_numbers_do_not_trigger_calculator() {
        assert_eq!(evaluate("7"), None);
        assert_eq!(evaluate("42"), None);
        assert_eq!(evaluate("-5"), None);
    }

    #[test]
    fn precedence_parentheses_and_power() {
        assert_eq!(evaluate("2 + 3 * 4").unwrap().value, "14");
        assert_eq!(evaluate("(2 + 3) * 4").unwrap().value, "20");
        assert_eq!(evaluate("2 ^ 3 ^ 2").unwrap().value, "512");
        assert_eq!(evaluate("-3 + 10").unwrap().value, "7");
    }

    #[test]
    fn functions_constants_and_modulo() {
        assert_eq!(evaluate("sqrt(81) + abs(-3)").unwrap().value, "12");
        assert_eq!(evaluate("10 % 3").unwrap().value, "1");
        assert_eq!(evaluate("pi").unwrap().value, "3.141593");
    }

    #[test]
    fn percentages_work_both_ways() {
        assert_eq!(evaluate("25 * 4 + 10%").unwrap().value, "110");
        assert_eq!(evaluate("200 - 15%").unwrap().value, "170");
        assert_eq!(evaluate("50% * 200").unwrap().value, "100");
    }

    #[test]
    fn unit_conversions_all_categories() {
        assert_eq!(evaluate("10 km to mi").unwrap().value, "6.213712 mi");
        assert_eq!(evaluate("100 f to c").unwrap().value, "37.777778 °C");
        assert_eq!(evaluate("-40c in f").unwrap().value, "-40 °F");
        assert_eq!(evaluate("0 c to k").unwrap().value, "273.15 K");
        assert_eq!(evaluate("1 kg to g").unwrap().value, "1000 g");
        assert_eq!(evaluate("2 gb to mb").unwrap().value, "2048 MB");
    }

    #[test]
    fn invalid_and_cross_category_rejected() {
        assert_eq!(evaluate("10 km to kg"), None);
        assert_eq!(evaluate("10 / 0"), None);
        assert_eq!(evaluate("sqrt(-4)"), None);
        assert_eq!(evaluate("2 + * 3"), None);
        assert_eq!(evaluate("hello world"), None);
    }
}
