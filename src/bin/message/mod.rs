//! Writes values into CLI failure messages (ADR 0017).

/// Rewrites only the control characters of `text` with `char::escape_debug`,
/// so that quotes and backslashes already placed by the library stay as they are.
pub fn escape_control(text: &str) -> String {
    text.chars()
        .map(|character| {
            if character.is_control() {
                character.escape_debug().to_string()
            } else {
                character.to_string()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::escape_control;

    #[test]
    fn adr0017_i2_i4_escape_only_control_characters() {
        for (input, expected) in [
            ("", ""),
            ("\"", "\""),
            ("\\", "\\"),
            ("見出し", "見出し"),
            ("a\"b\\c 見出し", "a\"b\\c 見出し"),
            ("a\nb", "a\\nb"),
            ("a\tb", "a\\tb"),
            ("a\u{1b}b", "a\\u{1b}b"),
        ] {
            let escaped = escape_control(input);
            assert_eq!(escaped, expected, "{input:?}");
            assert!(!escaped.chars().any(char::is_control), "{input:?}");
        }
    }
}
