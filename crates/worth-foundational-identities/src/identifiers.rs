//! Portable schema and naming identifier grammar.

/// One nonempty segment without dots, whitespace, or control characters.
pub fn is_valid_simple_identifier(value: &str) -> bool {
    !value.contains('.') && is_valid_identifier_text(value)
}

/// Two or more valid segments separated by dots.
pub fn is_valid_dotted_identifier(value: &str) -> bool {
    value.contains('.') && is_valid_role_identifier(value)
}

/// One or more valid segments separated by dots.
pub fn is_valid_role_identifier(value: &str) -> bool {
    value.split('.').all(is_valid_simple_identifier)
}

/// Nonempty identifier text without whitespace or control characters.
pub fn is_valid_identifier_text(value: &str) -> bool {
    !value.is_empty() && !value.chars().any(char::is_whitespace) && !has_control_characters(value)
}

/// Whether text contains C0, DEL, or C1 control characters.
pub fn has_control_characters(value: &str) -> bool {
    value.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifier_grammar_distinguishes_simple_dotted_and_role_names() {
        for invalid in [
            "", "a b", "a\tb", "a\u{a0}b", "a\0b", "a\u{85}b", ".", ".a", "a.", "a..b",
        ] {
            assert!(!is_valid_simple_identifier(invalid), "{invalid:?}");
            assert!(!is_valid_dotted_identifier(invalid), "{invalid:?}");
            assert!(!is_valid_role_identifier(invalid), "{invalid:?}");
        }
        assert!(is_valid_simple_identifier("面"));
        assert!(is_valid_role_identifier("面"));
        assert!(!is_valid_dotted_identifier("面"));
        assert!(!is_valid_simple_identifier("面.境界"));
        assert!(is_valid_dotted_identifier("面.境界"));
        assert!(is_valid_role_identifier("面.境界"));
    }
}
