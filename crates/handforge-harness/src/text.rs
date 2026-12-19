//! Text helpers for reports: escaping, truncation, hex and diffs.

use std::fmt::Write as _;
use std::time::Duration;

use similar::TextDiff;

/// The most characters of an expected or actual value kept in a report.
pub(crate) const MAX_VALUE_CHARS: usize = 2_000;
/// The most lines of a diff kept in a report.
pub(crate) const MAX_DIFF_LINES: usize = 60;
/// The most bytes of each side fed to the diff algorithm.
const MAX_DIFF_INPUT: usize = 64 * 1024;

/// Lossy UTF-8, truncated to `max` characters with a note about what was cut.
pub(crate) fn lossy(bytes: &[u8], max: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    truncate(&text, max)
}

/// Truncates to `max` characters, noting how much was cut.
pub(crate) fn truncate(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    let kept: String = text.chars().take(max).collect();
    format!("{kept}… ({} more characters)", count - max)
}

/// A one-line, double-quoted rendering with escapes for control characters
/// and invalid UTF-8, truncated to about `max` characters.
pub(crate) fn quoted(bytes: &[u8], max: usize) -> String {
    let mut out = String::from("\"");
    let text = String::from_utf8_lossy(bytes);
    let total = text.chars().count();
    for (shown, ch) in text.chars().enumerate() {
        if shown >= max {
            let _ = write!(out, "\"… ({} more characters)", total - shown);
            return out;
        }
        match ch {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                let _ = write!(out, "\\x{:02x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Parses hex such as `"1f 8b 08"` or `"1f8b08"`. Whitespace and `_` are ignored.
pub(crate) fn parse_hex(text: &str) -> Result<Vec<u8>, String> {
    let digits: Vec<u8> = text
        .bytes()
        .filter(|b| !b.is_ascii_whitespace() && *b != b'_')
        .collect();
    if !digits.len().is_multiple_of(2) {
        return Err(format!(
            "hex string has an odd number of digits ({})",
            digits.len()
        ));
    }
    let nibble = |d: u8| -> Result<u8, String> {
        match d {
            b'0'..=b'9' => Ok(d - b'0'),
            b'a'..=b'f' => Ok(d - b'a' + 10),
            b'A'..=b'F' => Ok(d - b'A' + 10),
            other => Err(format!("invalid hex digit {:?}", other as char)),
        }
    };
    digits
        .chunks(2)
        .map(|pair| Ok(nibble(pair[0])? << 4 | nibble(pair[1])?))
        .collect()
}

/// Lowercase hex with a space between bytes, truncated to `max_bytes`.
pub(crate) fn hex(bytes: &[u8], max_bytes: usize) -> String {
    let mut out = String::new();
    for (i, b) in bytes.iter().take(max_bytes).enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let _ = write!(out, "{b:02x}");
    }
    if bytes.len() > max_bytes {
        let _ = write!(out, " … ({} more bytes)", bytes.len() - max_bytes);
    }
    out
}

/// A classic hex dump (offset, 16 bytes, ASCII), one line per 16 bytes.
pub(crate) fn hex_dump(bytes: &[u8]) -> String {
    let mut out = String::new();
    for (row, chunk) in bytes.chunks(16).enumerate() {
        let _ = write!(out, "{:08x} ", row * 16);
        for i in 0..16 {
            match chunk.get(i) {
                Some(b) => {
                    let _ = write!(out, " {b:02x}");
                }
                None => out.push_str("   "),
            }
        }
        out.push_str("  |");
        for &b in chunk {
            out.push(if b.is_ascii_graphic() || b == b' ' {
                b as char
            } else {
                '.'
            });
        }
        out.push_str("|\n");
    }
    out
}

/// A unified diff of `expected` against `actual`, truncated to
/// [`MAX_DIFF_LINES`]. `None` when the texts are equal.
pub(crate) fn unified_diff(expected: &str, actual: &str) -> Option<String> {
    if expected == actual {
        return None;
    }
    let cut = |s: &str| -> String {
        if s.len() <= MAX_DIFF_INPUT {
            return s.to_string();
        }
        let mut end = MAX_DIFF_INPUT;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s[..end].to_string()
    };
    let (e, a) = (cut(expected), cut(actual));
    let diff = TextDiff::configure()
        .timeout(Duration::from_millis(200))
        .diff_lines(e.as_str(), a.as_str());
    let mut udiff = diff.unified_diff();
    udiff.context_radius(2).header("expected", "actual");
    let full = udiff.to_string();
    let lines: Vec<&str> = full.lines().collect();
    let mut out = String::new();
    for line in lines.iter().take(MAX_DIFF_LINES) {
        out.push_str(&truncate(line, 300));
        out.push('\n');
    }
    if lines.len() > MAX_DIFF_LINES {
        let _ = writeln!(out, "… ({} more diff lines)", lines.len() - MAX_DIFF_LINES);
    }
    if expected.len() > MAX_DIFF_INPUT || actual.len() > MAX_DIFF_INPUT {
        let _ = writeln!(
            out,
            "… (diff covers only the first {} KiB of each side)",
            MAX_DIFF_INPUT / 1024
        );
    }
    Some(out)
}

/// Formats milliseconds for people: `850 ms`, `1.2 s`.
pub(crate) fn human_ms(ms: u64) -> String {
    if ms < 1_000 {
        format!("{ms} ms")
    } else {
        format!("{:.1} s", ms as f64 / 1000.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_roundtrip_and_errors() {
        assert_eq!(parse_hex("1f 8b_08").unwrap(), vec![0x1f, 0x8b, 0x08]);
        assert_eq!(parse_hex("").unwrap(), Vec::<u8>::new());
        assert!(parse_hex("abc").unwrap_err().contains("odd"));
        assert!(parse_hex("zz").unwrap_err().contains("invalid hex digit"));
        assert_eq!(hex(&[1, 2, 255], 2), "01 02 … (1 more bytes)");
    }

    #[test]
    fn quoting_escapes_and_truncates() {
        assert_eq!(quoted(b"a\r\n\"b\"\x01", 100), r#""a\r\n\"b\"\x01""#);
        assert_eq!(quoted(b"abcdef", 3), "\"abc\"… (3 more characters)");
    }

    #[test]
    fn diff_is_truncated() {
        let e: String = (0..200).map(|i| format!("line {i}\n")).collect();
        let a: String = (0..200).map(|i| format!("other {i}\n")).collect();
        let d = unified_diff(&e, &a).unwrap();
        assert!(d.lines().count() <= MAX_DIFF_LINES + 2);
        assert!(d.contains("more diff lines"));
        assert!(unified_diff("same", "same").is_none());
    }

    #[test]
    fn hex_dump_shape() {
        let d = hex_dump(b"hello\x00");
        assert_eq!(
            d,
            "00000000  68 65 6c 6c 6f 00                                |hello.|\n"
        );
    }
}
