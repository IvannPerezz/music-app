//! Semántica de JS que los ports necesitan tal cual.

use serde_json::{Map, Value};

/// `{...v}` en un objeto literal: las propiedades propias enumerables de `v`.
/// Objeto: sus claves; array: índices; cadena: un índice por unidad UTF-16; el resto: nada.
pub fn spread_entries(v: &Value) -> Vec<(String, Value)> {
    match v {
        Value::Object(m) => m.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        Value::Array(a) => a
            .iter()
            .enumerate()
            .map(|(i, v)| (i.to_string(), v.clone()))
            .collect(),
        Value::String(s) => {
            let units: Vec<u16> = s.encode_utf16().collect();
            units
                .iter()
                .enumerate()
                .map(|(i, u)| {
                    (
                        i.to_string(),
                        Value::String(String::from_utf16_lossy(&[*u])),
                    )
                })
                .collect()
        }
        _ => Vec::new(),
    }
}

/// `{...a, ...b}`: las claves de `a` en su orden con los valores de `b` encima, y luego las
/// nuevas de `b` (con `preserve_order`, `insert` de una clave existente no la mueve).
pub fn spread_into(target: &mut Map<String, Value>, v: &Value) {
    for (k, v) in spread_entries(v) {
        target.insert(k, v);
    }
}

/// `String(v)` para los valores que llegan por JSON (`null`, booleanos, números, cadenas).
/// Objetos y arrays no se usan en mensajes: dan lo mismo que JS solo en los casos simples.
pub fn to_display(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => number_to_string(n),
        Value::String(s) => s.clone(),
        Value::Array(a) => a
            .iter()
            .map(|x| {
                if x.is_null() {
                    String::new()
                } else {
                    to_display(x)
                }
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".into(),
    }
}

/// `String(n)` de JS para un número de JSON: enteros sin decimales y la notación científica
/// de JS fuera de [1e-6, 1e21).
pub fn number_to_string(n: &serde_json::Number) -> String {
    if let Some(i) = n.as_i64() {
        return i.to_string();
    }
    if let Some(u) = n.as_u64() {
        return u.to_string();
    }
    let f = n.as_f64().unwrap_or(f64::NAN);
    if f == 0.0 {
        return "0".into();
    }
    let abs = f.abs();
    if (1e-6..1e21).contains(&abs) {
        // `{}` de Rust da el decimal más corto que vuelve al mismo f64, como JS en este rango.
        let s = format!("{f}");
        return s.strip_suffix(".0").map(str::to_owned).unwrap_or(s);
    }
    // Notación científica: «1e+21», «1.5e-8».
    let s = format!("{f:e}");
    match s.split_once('e') {
        Some((m, e)) if !e.starts_with('-') => format!("{m}e+{e}"),
        _ => s,
    }
}

/// Espacios que quitan `trim()` y `parseInt`/`parseFloat` en JS (WhiteSpace + LineTerminator).
pub fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\u{9}' | '\u{a}' | '\u{b}' | '\u{c}' | '\u{d}' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

/// `s.trim()`.
pub fn trim(s: &str) -> &str {
    s.trim_matches(is_js_space)
}

/// `Number.parseInt(s, 10)`: `None` = `NaN`.
pub fn parse_int(s: &str) -> Option<f64> {
    let s = s.trim_start_matches(is_js_space);
    let (neg, rest) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let digits: &str = &rest[..rest.bytes().take_while(u8::is_ascii_digit).count()];
    if digits.is_empty() {
        return None;
    }
    let v = digits
        .bytes()
        .fold(0f64, |a, d| a * 10.0 + (d - b'0') as f64);
    Some(if neg { -v } else { v })
}

/// `Number.parseFloat(s)`: el prefijo más largo que es un número decimal; `NaN` si no hay.
pub fn parse_float(s: &str) -> f64 {
    let s = s.trim_start_matches(is_js_space);
    let b = s.as_bytes();
    let mut i = 0;
    if matches!(b.first(), Some(b'+' | b'-')) {
        i = 1;
    }
    if s[i..].starts_with("Infinity") {
        return if b.first() == Some(&b'-') {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    let int_start = i;
    while b.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    let mut digits = i > int_start;
    if b.get(i) == Some(&b'.') {
        let frac = i + 1;
        let mut j = frac;
        while b.get(j).is_some_and(u8::is_ascii_digit) {
            j += 1;
        }
        if j > frac || digits {
            digits |= j > frac;
            i = j;
        }
    }
    if !digits {
        return f64::NAN;
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        if matches!(b.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        let exp_start = j;
        while b.get(j).is_some_and(u8::is_ascii_digit) {
            j += 1;
        }
        if j > exp_start {
            i = j;
        }
    }
    s[..i].parse().unwrap_or(f64::NAN)
}

/// `Math.round(x)`: la mitad hacia +∞.
pub fn math_round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let f = x.floor();
    if x - f >= 0.5 {
        f + 1.0
    } else {
        f
    }
}

/// Un número de JS como valor JSON: `NaN` e infinitos son `null` (`JSON.stringify`), los enteros
/// van sin decimales.
pub fn num(x: f64) -> Value {
    if !x.is_finite() {
        return Value::Null;
    }
    if x.fract() == 0.0 && x.abs() < 9_007_199_254_740_992.0 {
        return Value::from(x as i64);
    }
    serde_json::Number::from_f64(x)
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

/// `s.slice(0, n)` en unidades UTF-16 (sin partir un par suplente a la mitad: Rust no puede
/// guardar la mitad suelta; queda fuera entera).
pub fn slice_utf16(s: &str, n: usize) -> String {
    let mut used = 0;
    let mut out = String::new();
    for c in s.chars() {
        used += c.len_utf16();
        if used > n {
            break;
        }
        out.push(c);
    }
    out
}

/// `Date.now()`.
pub fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as f64)
        .unwrap_or(0.0)
}

/// `x || fallback` con la veracidad de JS.
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// La cadena si `v` es una cadena no vacía (`v || otra`, cuando `v` solo puede ser cadena).
pub fn truthy_str(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| !s.is_empty())
}

/// `(x || []).length`: `Some(n)` para arrays y cadenas (unidades UTF-16), `Some(0)` si `x` es
/// falso, y `None` cuando el resultado es `undefined` (la clave no aparece en `JSON.stringify`).
pub fn or_empty_length(v: Option<&Value>) -> Option<usize> {
    match v {
        None => Some(0),
        Some(v) if !truthy(v) => Some(0),
        Some(Value::Array(a)) => Some(a.len()),
        Some(Value::String(s)) => Some(s.encode_utf16().count()),
        Some(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn spread_matches_js() {
        let mut m = Map::new();
        m.insert("a".into(), json!(1));
        m.insert("b".into(), json!(2));
        spread_into(&mut m, &json!({ "b": 3, "c": 4 }));
        assert_eq!(Value::Object(m.clone()), json!({ "a": 1, "b": 3, "c": 4 }));
        assert_eq!(m.keys().cloned().collect::<Vec<_>>(), ["a", "b", "c"]);
        assert_eq!(
            spread_entries(&json!("ab")),
            vec![("0".into(), json!("a")), ("1".into(), json!("b"))]
        );
        assert!(spread_entries(&json!(5)).is_empty());
        assert!(spread_entries(&Value::Null).is_empty());
    }

    #[test]
    fn number_to_string_matches_js() {
        let n = |v: Value| match v {
            Value::Number(n) => number_to_string(&n),
            _ => String::new(),
        };
        assert_eq!(n(json!(5)), "5");
        assert_eq!(n(json!(-2.5e-7)), "-2.5e-7");
        assert_eq!(n(json!(0.1)), "0.1");
        assert_eq!(n(json!(1e21)), "1e+21");
        assert_eq!(n(json!(1.5e-8)), "1.5e-8");
        assert_eq!(n(json!(123456.789)), "123456.789");
        assert_eq!(n(json!(2.0)), "2");
        assert_eq!(n(json!(0.000001)), "0.000001");
        assert_eq!(n(json!(0.0000001)), "1e-7");
        assert_eq!(to_display(&json!("ab")), "ab");
        assert_eq!(to_display(&Value::Null), "null");
        assert_eq!(to_display(&json!(true)), "true");
    }

    #[test]
    fn or_empty_length_matches_js() {
        assert_eq!(or_empty_length(None), Some(0));
        assert_eq!(or_empty_length(Some(&json!([1, 2]))), Some(2));
        assert_eq!(or_empty_length(Some(&json!(""))), Some(0));
        assert_eq!(or_empty_length(Some(&json!("ñé"))), Some(2));
        assert_eq!(or_empty_length(Some(&json!({}))), None);
        assert_eq!(or_empty_length(Some(&json!(0))), Some(0));
        assert_eq!(or_empty_length(Some(&json!(3))), None);
    }
}
