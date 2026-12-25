//! Treatment of text before it is shown, logged or put into an address.

use std::fmt::Write as _;

/// Replaces characters that are invisible, or that change the direction of the
/// text around them, by their code, such as "[U+202E]".
///
/// Such characters can make a name look like another one, and a line break can
/// make a text look like a line of the log of its own. The joiners U+200C and
/// U+200D are kept, since several scripts and emoji need them.
pub fn visible(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for c in text.chars() {
        if is_hidden(c) {
            // Writing to a string cannot fail.
            let _ = write!(result, "[U+{:04X}]", u32::from(c));
        } else {
            result.push(c);
        }
    }
    result
}

/// Whether a character is one that [`visible`] replaces.
pub(crate) fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061C}' | '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{FEFF}'
        )
        || matches!(c, '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}')
}

/// Encodes text for use as one path segment or query value: everything except
/// the unreserved characters of RFC 3986.
pub(crate) fn percent_encode(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            // Writing to a string cannot fail.
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn special_characters_are_encoded() {
        assert_eq!(percent_encode("@a/..?#%:é"), "%40a%2F..%3F%23%25%3A%C3%A9");
        assert_eq!(percent_encode("aZ09-._~"), "aZ09-._~");
    }
}
