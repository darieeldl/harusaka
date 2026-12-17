//! Lector JSON mínimo (RFC 8259) para `widget.json`.
//!
//! Se usa en lugar de `serde_json` porque el motor solo lee un documento
//! pequeño al cargar cada widget: un árbol de valores genérico basta y evita
//! dependencias. Ver la comparación de tamaño en `docs/hwidget-v0.md`.

/// Profundidad máxima de anidamiento; protege la pila ante archivos hostiles.
const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Value>),
    /// Conserva el orden del archivo; las claves repetidas son un error.
    Obj(Vec<(String, Value)>),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Obj(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Num(n) => Some(*n),
            _ => None,
        }
    }
    pub fn as_arr(&self) -> Option<&[Value]> {
        match self {
            Value::Arr(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_obj(&self) -> Option<&[(String, Value)]> {
        match self {
            Value::Obj(m) => Some(m),
            _ => None,
        }
    }
}

pub fn parse(src: &str) -> Result<Value, String> {
    let mut p = Parser {
        s: src.as_bytes(),
        i: 0,
    };
    // Tolerar BOM UTF-8 (lo escriben algunos editores de Windows).
    if p.s.starts_with(&[0xEF, 0xBB, 0xBF]) {
        p.i = 3;
    }
    let v = p.value(0)?;
    p.ws();
    if p.i != p.s.len() {
        return Err(p.err("contenido sobrante tras el valor"));
    }
    Ok(v)
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn err(&self, msg: &str) -> String {
        let line = 1 + self.s[..self.i.min(self.s.len())]
            .iter()
            .filter(|&&b| b == b'\n')
            .count();
        format!("JSON no válido (línea {line}): {msg}")
    }

    fn ws(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.s.get(self.i) {
            self.i += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn expect(&mut self, b: u8) -> Result<(), String> {
        if self.peek() == Some(b) {
            self.i += 1;
            Ok(())
        } else {
            Err(self.err(&format!("se esperaba '{}'", b as char)))
        }
    }

    fn lit(&mut self, word: &str, v: Value) -> Result<Value, String> {
        if self.s[self.i..].starts_with(word.as_bytes()) {
            self.i += word.len();
            Ok(v)
        } else {
            Err(self.err("valor desconocido"))
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value, String> {
        if depth > MAX_DEPTH {
            return Err(self.err("anidamiento demasiado profundo"));
        }
        self.ws();
        match self.peek() {
            Some(b'{') => {
                self.i += 1;
                let mut m: Vec<(String, Value)> = Vec::new();
                self.ws();
                if self.peek() == Some(b'}') {
                    self.i += 1;
                    return Ok(Value::Obj(m));
                }
                loop {
                    self.ws();
                    let k = self.string()?;
                    if m.iter().any(|(e, _)| *e == k) {
                        return Err(self.err(&format!("clave repetida \"{k}\"")));
                    }
                    self.ws();
                    self.expect(b':')?;
                    let v = self.value(depth + 1)?;
                    m.push((k, v));
                    self.ws();
                    match self.peek() {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(Value::Obj(m));
                        }
                        _ => return Err(self.err("se esperaba ',' o '}'")),
                    }
                }
            }
            Some(b'[') => {
                self.i += 1;
                let mut a = Vec::new();
                self.ws();
                if self.peek() == Some(b']') {
                    self.i += 1;
                    return Ok(Value::Arr(a));
                }
                loop {
                    a.push(self.value(depth + 1)?);
                    self.ws();
                    match self.peek() {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(Value::Arr(a));
                        }
                        _ => return Err(self.err("se esperaba ',' o ']'")),
                    }
                }
            }
            Some(b'"') => Ok(Value::Str(self.string()?)),
            Some(b't') => self.lit("true", Value::Bool(true)),
            Some(b'f') => self.lit("false", Value::Bool(false)),
            Some(b'n') => self.lit("null", Value::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => Err(self.err("se esperaba un valor")),
        }
    }

    /// Conversión decimal propia en lugar de `str::parse::<f64>` (que añade
    /// ~17 KB al binario). Es exacta (redondeo correcto) cuando la mantisa
    /// cabe en 2^53 y el exponente decimal está en ±22, lo que cubre cualquier
    /// valor razonable de un widget; fuera de eso puede errar en el último bit.
    fn number(&mut self) -> Result<Value, String> {
        let bad = |p: &Self| p.err("número mal formado");
        let neg = self.peek() == Some(b'-');
        if neg {
            self.i += 1;
        }
        // Hasta 18 cifras significativas en la mantisa; el resto solo mueve el exponente.
        let mut mant: u64 = 0;
        let mut exp10: i32 = 0;
        let mut digits = |p: &mut Self, frac: bool| {
            let s = p.i;
            while let Some(c @ b'0'..=b'9') = p.peek() {
                p.i += 1;
                if mant < 100_000_000_000_000_000 {
                    mant = mant * 10 + u64::from(c - b'0');
                    exp10 -= i32::from(frac);
                } else {
                    exp10 += i32::from(!frac);
                }
            }
            p.i - s
        };
        let int_start = self.i;
        let n = digits(self, false);
        if n == 0 || (n > 1 && self.s[int_start] == b'0') {
            return Err(bad(self));
        }
        if self.peek() == Some(b'.') {
            self.i += 1;
            if digits(self, true) == 0 {
                return Err(bad(self));
            }
        }
        if let Some(b'e' | b'E') = self.peek() {
            self.i += 1;
            let eneg = match self.peek() {
                Some(b'-') => {
                    self.i += 1;
                    true
                }
                Some(b'+') => {
                    self.i += 1;
                    false
                }
                _ => false,
            };
            let s = self.i;
            let mut e: i32 = 0;
            while let Some(c @ b'0'..=b'9') = self.peek() {
                self.i += 1;
                e = (e * 10 + i32::from(c - b'0')).min(10_000);
            }
            if self.i == s {
                return Err(bad(self));
            }
            exp10 += if eneg { -e } else { e };
        }
        let m = mant as f64;
        let v = if exp10 >= 0 {
            m * 10f64.powi(exp10.min(400))
        } else {
            m / 10f64.powi((-exp10).min(400))
        };
        if !v.is_finite() {
            return Err(self.err("número fuera de rango"));
        }
        Ok(Value::Num(if neg { -v } else { v }))
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let h = self
            .s
            .get(self.i..self.i + 4)
            .and_then(|b| std::str::from_utf8(b).ok())
            .and_then(|t| u32::from_str_radix(t, 16).ok())
            .ok_or_else(|| self.err("escape \\u mal formado"))?;
        self.i += 4;
        Ok(h)
    }

    fn string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out = String::new();
        loop {
            // Copiar de golpe el tramo sin escapes.
            let start = self.i;
            while let Some(&b) = self.s.get(self.i) {
                if b == b'"' || b == b'\\' || b < 0x20 {
                    break;
                }
                self.i += 1;
            }
            // El origen es &str, y el tramo corta en bytes ASCII: UTF-8 válido.
            out.push_str(std::str::from_utf8(&self.s[start..self.i]).unwrap_or(""));
            match self.peek() {
                Some(b'"') => {
                    self.i += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.i += 1;
                    let c = self.peek().ok_or_else(|| self.err("escape incompleto"))?;
                    self.i += 1;
                    match c {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let mut cp = self.hex4()?;
                            if (0xD800..0xDC00).contains(&cp) {
                                if !self.s[self.i..].starts_with(b"\\u") {
                                    return Err(self.err("sustituto UTF-16 sin pareja"));
                                }
                                self.i += 2;
                                let lo = self.hex4()?;
                                if !(0xDC00..0xE000).contains(&lo) {
                                    return Err(self.err("sustituto UTF-16 sin pareja"));
                                }
                                cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                            }
                            out.push(
                                char::from_u32(cp)
                                    .ok_or_else(|| self.err("sustituto UTF-16 sin pareja"))?,
                            );
                        }
                        _ => return Err(self.err("escape desconocido")),
                    }
                }
                Some(_) => return Err(self.err("carácter de control en una cadena")),
                None => return Err(self.err("cadena sin cerrar")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basics() {
        let v = parse(r#" {"a": [1, -2.5e1, true, null], "b": "x\u00e9\ud83d\ude00\n"} "#).unwrap();
        assert_eq!(
            v.get("a").unwrap().as_arr().unwrap(),
            &[
                Value::Num(1.0),
                Value::Num(-25.0),
                Value::Bool(true),
                Value::Null
            ]
        );
        assert_eq!(v.get("b").unwrap().as_str(), Some("xé😀\n"));
    }

    #[test]
    fn numbers() {
        for (src, want) in [
            ("0", 0.0),
            ("-0", -0.0),
            ("260", 260.0),
            ("0.62", 0.62),
            ("-12.5e-1", -1.25),
            ("1E3", 1000.0),
            ("98.6025", 98.6025),
            ("123456789012345678901234", 1.2345678901234568e23),
            ("0.000001", 1e-6),
        ] {
            assert_eq!(parse(src).unwrap(), Value::Num(want), "{src}");
        }
        assert!(parse("1e999").is_err());
        assert!(parse("1e").is_err());
        assert!(parse("-").is_err());
    }

    #[test]
    fn errors() {
        for bad in [
            "",
            "{",
            "[1,]",
            "{\"a\":1,}",
            "01",
            "1.",
            "\"\\x\"",
            "{\"a\":1,\"a\":2}",
            "[1] 2",
            "\"\\ud800\"",
            "\"a\nb\"",
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
        let deep = "[".repeat(100) + &"]".repeat(100);
        assert!(parse(&deep).is_err());
    }

    #[test]
    fn example_parses() {
        let src = include_str!("../examples/clock/widget.json");
        let v = parse(src).unwrap();
        assert_eq!(v.get("id").unwrap().as_str(), Some("dev.harusaka.clock"));
    }
}
