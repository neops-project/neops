//! Just enough JSON to send readings to the browser.

use super::anon;

/// A string with everything escaped that JSON does not allow in one. All text
/// for the page passes here, which is where anonymous mode takes effect.
pub fn string(text: &str) -> String {
    let text = anon::text(text);
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A number with one decimal place; JSON knows no infinity.
pub fn number(value: f64) -> String {
    if value.is_finite() {
        format!("{value:.1}")
    } else {
        "0".to_string()
    }
}

/// A list of values that are already JSON.
pub fn list(items: impl IntoIterator<Item = String>) -> String {
    let items: Vec<String> = items.into_iter().collect();
    format!("[{}]", items.join(","))
}

/// An object from names and values that are already JSON.
pub fn object(fields: &[(&str, String)]) -> String {
    let fields: Vec<String> = fields
        .iter()
        .map(|(name, value)| format!("\"{name}\":{value}"))
        .collect();
    format!("{{{}}}", fields.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes() {
        assert_eq!(string("a\"b\\c\nd<é"), "\"a\\\"b\\\\c\\u000ad<é\"");
        assert_eq!(number(f64::NAN), "0");
        assert_eq!(
            object(&[("a", list(["1".to_string(), string("x")]))]),
            "{\"a\":[1,\"x\"]}"
        );
    }
}
