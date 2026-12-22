//! Simple arithmetic typed into the quick search: `+ - * /`, parentheses, decimals with a dot or a comma. Pure: nothing leaves the
//! machine.

/// A query longer than this is not a sum (it also bounds how deep the parentheses can go).
const MAX_CHARS: usize = 100;

/// The answer to `query` when it is a calculation, unit conversion (`10 km to mi`, `100 f to c`, `256 mb to gb`),
/// hex/binary literal (`0xff`, `0b1010`), or `#RRGGBB` color code. `None` for everything else.
pub fn answer(query: &str) -> Option<String> {
    let query = query.trim();
    if let Some(conv) = convert_query(query) {
        return Some(conv);
    }
    if query.len() > MAX_CHARS || !query.bytes().all(|b| b.is_ascii_digit() || b" .,+-*/()".contains(&b)) {
        return None;
    }
    let mut p = Parser { rest: query.as_bytes(), operations: 0 };
    let v = p.sum()?;
    if p.peek().is_some() || p.operations == 0 {
        return None;
    }
    write(v, query.contains(','))
}

fn convert_query(q: &str) -> Option<String> {
    // Hex color: `#RRGGBB` -> `rgb(R, G, B)`
    if let Some(hex) = q.strip_prefix('#')
        && hex.len() == 6
        && hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        return Some(format!("rgb({r}, {g}, {b})"));
    }
    // `rgb(r,g,b)` -> `#RRGGBB`
    if let Some(inner) = q.to_ascii_lowercase().strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        let parts: Vec<u8> = inner.split(',').filter_map(|p| p.trim().parse::<u8>().ok()).collect();
        if parts.len() == 3 {
            return Some(format!("#{:02X}{:02X}{:02X}", parts[0], parts[1], parts[2]));
        }
    }
    // `0xFF` or `0b1010` integer radix conversion
    let lower = q.to_ascii_lowercase();
    if let Some(h) = lower.strip_prefix("0x")
        && !h.is_empty()
        && h.len() <= 16
        && let Ok(n) = u64::from_str_radix(h, 16)
    {
        return Some(format!("{n}"));
    }
    if let Some(b) = lower.strip_prefix("0b")
        && !b.is_empty()
        && b.len() <= 64
        && let Ok(n) = u64::from_str_radix(b, 2)
    {
        return Some(format!("{n}"));
    }
    // Unit conversion: `<num> <from> to|in <to>`
    let tokens: Vec<&str> = lower.split_whitespace().collect();
    if tokens.len() == 4 && matches!(tokens[2], "to" | "in") {
        let val: f64 = tokens[0].replace(',', ".").parse().ok()?;
        let out = convert_units(val, tokens[1], tokens[3])?;
        return Some(format!("{} {}", write(out, false)?, tokens[3]));
    }
    None
}

fn convert_units(v: f64, from: &str, to: &str) -> Option<f64> {
    let f = from.trim_end_matches('s');
    let t = to.trim_end_matches('s');
    match (f, t) {
        ("c", "f") | ("celsius", "fahrenheit") => return Some(v * 9.0 / 5.0 + 32.0),
        ("f", "c") | ("fahrenheit", "celsius") => return Some((v - 32.0) * 5.0 / 9.0),
        _ => {}
    }
    // Length in meters
    let len_m = |u: &str| -> Option<f64> {
        match u {
            "mm" => Some(0.001),
            "cm" => Some(0.01),
            "m" | "meter" => Some(1.0),
            "km" | "kilometer" => Some(1000.0),
            "in" | "inch" | "inche" => Some(0.0254),
            "ft" | "foot" | "feet" => Some(0.3048),
            "yd" | "yard" => Some(0.9144),
            "mi" | "mile" => Some(1609.344),
            _ => None,
        }
    };
    if let (Some(a), Some(b)) = (len_m(f), len_m(t)) {
        return Some(v * a / b);
    }
    // Mass in grams
    let mass_g = |u: &str| -> Option<f64> {
        match u {
            "mg" => Some(0.001),
            "g" | "gram" => Some(1.0),
            "kg" | "kilogram" => Some(1000.0),
            "oz" | "ounce" => Some(28.349523125),
            "lb" | "pound" => Some(453.59237),
            _ => None,
        }
    };
    if let (Some(a), Some(b)) = (mass_g(f), mass_g(t)) {
        return Some(v * a / b);
    }
    // Digital storage in KiB/MB/GB/TB (decimal SI MB=1e6, GB=1e9, or MiB/GiB)
    let data_bytes = |u: &str| -> Option<f64> {
        match u {
            "b" | "byte" => Some(1.0),
            "kb" => Some(1_000.0),
            "mb" => Some(1_000_000.0),
            "gb" => Some(1_000_000_000.0),
            "tb" => Some(1_000_000_000_000.0),
            "kib" => Some(1024.0),
            "mib" => Some(1048576.0),
            "gib" => Some(1073741824.0),
            _ => None,
        }
    };
    if let (Some(a), Some(b)) = (data_bytes(f), data_bytes(t)) {
        return Some(v * a / b);
    }
    None
}

struct Parser<'a> {
    rest: &'a [u8],
    /// Operators between two values (a sign is not one): without any there is nothing to calculate.
    operations: u32,
}

impl Parser<'_> {
    /// The next character that is not a space.
    fn peek(&mut self) -> Option<u8> {
        while let [b' ', rest @ ..] = self.rest {
            self.rest = rest;
        }
        self.rest.first().copied()
    }

    fn take(&mut self) {
        self.rest = &self.rest[1..];
    }

    fn sum(&mut self) -> Option<f64> {
        let mut v = self.product()?;
        while let Some(op @ (b'+' | b'-')) = self.peek() {
            self.take();
            self.operations += 1;
            let mut w = self.product()?;
            if op == b'-' {
                w = -w;
            }
            let r = v + w;
            // what is left of two numbers that cancel out is rounding ("0.1+0.2-0.3" is 0)
            v = if r.abs() < 1e-12 * v.abs().max(w.abs()) { 0.0 } else { r };
        }
        Some(v)
    }

    fn product(&mut self) -> Option<f64> {
        let mut v = self.value()?;
        while let Some(op @ (b'*' | b'/')) = self.peek() {
            self.take();
            self.operations += 1;
            let w = self.value()?;
            if op == b'*' {
                v *= w;
            } else if w == 0.0 {
                return None;
            } else {
                v /= w;
            }
        }
        Some(v)
    }

    /// A number or a sum in parentheses, with any signs before it.
    fn value(&mut self) -> Option<f64> {
        match self.peek()? {
            b'+' => {
                self.take();
                self.value()
            }
            b'-' => {
                self.take();
                self.value().map(|v| -v)
            }
            b'(' => {
                self.take();
                let v = self.sum()?;
                if self.peek() != Some(b')') {
                    return None;
                }
                self.take();
                Some(v)
            }
            _ => {
                let len = self.rest.iter().take_while(|b| b.is_ascii_digit() || matches!(b, b'.' | b',')).count();
                let (number, rest) = self.rest.split_at(len);
                self.rest = rest;
                // a second separator ("1.000,5") does not parse: what was meant is not guessed
                std::str::from_utf8(number).ok()?.replace(',', ".").parse().ok()
            }
        }
    }
}

/// Twelve significant digits without trailing zeros (whole numbers in full).
fn write(v: f64, comma: bool) -> Option<String> {
    if !v.is_finite() || v.abs() >= 1e15 {
        return None;
    }
    if v == 0.0 {
        return Some("0".to_string());
    }
    let decimals = (11 - v.abs().log10().floor() as i32).clamp(0, 30) as usize;
    let mut s = format!("{v:.decimals$}");
    if s.contains('.') {
        s.truncate(s.trim_end_matches('0').trim_end_matches('.').len());
    }
    Some(if comma { s.replace('.', ",") } else { s })
}

#[cfg(test)]
mod tests {
    use super::answer;

    #[test]
    fn calculations() {
        for (query, expected) in [
            ("2+2*3", "8"),
            ("(2+2)*3", "12"),
            (" 10 / 4 ", "2.5"),
            ("10-2-3", "5"),
            ("100/10/5", "2"),
            ("-3+5", "2"),
            ("2*-3", "-6"),
            ("2--3", "5"),
            ("((1+2))*(3+4)", "21"),
            ("1,5+1", "2,5"),
            (".5+1", "1.5"),
            ("0.1+0.2", "0.3"),
            ("0.1+0.2-0.3", "0"),
            ("5-5", "0"),
            ("1/3", "0.333333333333"),
            ("100000*100000", "10000000000"),
            ("1/10000000", "0.0000001"),
        ] {
            assert_eq!(answer(query).as_deref(), Some(expected), "{query}");
        }
    }

    #[test]
    fn what_is_not_a_calculation_has_no_answer() {
        for query in ["", "42", "-5", "(5)", "3,5", "2+", "*2", "(2+3", "2+3)", "()", "2 3", "2(3)", "2**3", "1.000,5+1", "1/0", "1/(1-1)", "10000000000*10000000", "notepad", "7-zip", "*.psd"] {
            assert_eq!(answer(query), None, "{query}");
        }
        assert_eq!(answer(&"(".repeat(10_000)), None);
    }

    #[test]
    fn offline_unit_color_and_radix_conversions() {
        assert_eq!(answer("#38BDF8").as_deref(), Some("rgb(56, 189, 248)"));
        assert_eq!(answer("rgb(56, 189, 248)").as_deref(), Some("#38BDF8"));
        assert_eq!(answer("0xff").as_deref(), Some("255"));
        assert_eq!(answer("100 c to f").as_deref(), Some("212 f"));
        assert_eq!(answer("2 gb to mb").as_deref(), Some("2000 mb"));
    }
}
