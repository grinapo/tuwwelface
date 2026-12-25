//! Formats values for display.

use std::fmt::Write as _;
use std::time::Duration;

use serde_json::Value;
use time::{OffsetDateTime, UtcOffset};

use crate::text::is_hidden;
pub use crate::text::visible;

/// Time of day in UTC, such as "20:14:03 UTC".
pub fn clock(time: OffsetDateTime) -> String {
    let (hour, minute, second) = time.to_offset(UtcOffset::UTC).to_hms();
    format!("{hour:02}:{minute:02}:{second:02} UTC")
}

/// Duration in full seconds, such as "3 s" or "2 h 5 min 0 s".
pub fn seconds(duration: Duration) -> String {
    let total = duration.as_secs();
    let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
    match (hours, minutes) {
        (0, 0) => format!("{seconds} s"),
        (0, _) => format!("{minutes} min {seconds} s"),
        _ => format!("{hours} h {minutes} min {seconds} s"),
    }
}

/// Date and time in UTC, such as "2026-01-31 20:14:03 UTC", from milliseconds
/// since 1970. The homeserver uses 0 where it does not know the time; for this,
/// and if there is no value, `missing` is returned.
pub fn moment(milliseconds: &Option<u64>, missing: &str) -> String {
    let Some(value) = milliseconds.filter(|value| *value != 0) else {
        return missing.to_owned();
    };
    match OffsetDateTime::from_unix_timestamp_nanos(i128::from(value) * 1_000_000) {
        Ok(time) => date_and_time(&time),
        Err(_) => format!("impossible time ({value})"),
    }
}

/// Date and time in UTC, such as "2026-01-31 20:14:03 UTC".
pub fn date_and_time(time: &OffsetDateTime) -> String {
    let time = time.to_offset(UtcOffset::UTC);
    let (year, month, day) = time.to_calendar_date();
    let month = u8::from(month);
    format!("{year}-{month:02}-{day:02} {}", clock(time))
}

/// Like [`moment`], from seconds since 1970.
pub fn moment_from_seconds(seconds: &Option<u64>, missing: &str) -> String {
    moment(&seconds.map(|value| value.saturating_mul(1000)), missing)
}

/// "yes", "no", or a note that the homeserver did not tell.
pub fn yes_no(value: &Option<bool>) -> &'static str {
    match value {
        Some(true) => "yes",
        Some(false) => "no",
        None => "not provided by the server",
    }
}

/// Size of a file, such as "512 B" or "1.5 MiB".
pub fn size(bytes: &u64) -> String {
    let bytes = *bytes;
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = "B";
    for next in ["KiB", "MiB", "GiB", "TiB"] {
        if value < 1024.0 {
            break;
        }
        value /= 1024.0;
        unit = next;
    }
    format!("{value:.1} {unit}")
}

/// The HTML source of a text that a form sends back unchanged: in the value of
/// an attribute, or in a text area. Characters that could hide something in
/// the source are written as character references.
pub fn form_value(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for c in text.chars() {
        if is_hidden(c) || matches!(c, '&' | '<' | '>' | '"' | '\'') {
            // Writing to a string cannot fail.
            let _ = write!(result, "&#{};", u32::from(c));
        } else {
            result.push(c);
        }
    }
    result
}

/// Like [`visible`], but keeps line breaks.
pub fn visible_lines(text: &str) -> String {
    let lines: Vec<_> = text.lines().map(visible).collect();
    lines.join("\n")
}

/// JSON with line breaks and indentation.
pub fn json(value: &Value) -> String {
    // The alternate form of JSON values is the indented one. Line breaks in
    // the values themselves are escaped, so each line can be treated alone.
    visible_lines(&format!("{value:#}"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn form_values_cannot_leave_their_place() {
        assert_eq!(
            super::form_value("a\"'<b>&\u{202E}\n"),
            "a&#34;&#39;&#60;b&#62;&#38;&#8238;&#10;"
        );
        assert_eq!(super::form_value("Zoë 🎈"), "Zoë 🎈");
    }

    #[test]
    fn moments_and_placeholders() {
        assert_eq!(
            moment(&Some(1_769_890_443_999), "-"),
            "2026-01-31 20:14:03 UTC"
        );
        assert_eq!(
            moment_from_seconds(&Some(1), "-"),
            "1970-01-01 00:00:01 UTC"
        );
        for missing in [None, Some(0)] {
            assert_eq!(moment(&missing, "never"), "never");
            assert_eq!(moment_from_seconds(&missing, "never"), "never");
        }
        assert!(moment(&Some(u64::MAX), "-").starts_with("impossible time"));
        assert!(moment_from_seconds(&Some(u64::MAX), "-").starts_with("impossible time"));
    }

    #[test]
    fn sizes_use_a_suitable_unit() {
        for (bytes, expected) in [
            (0, "0 B"),
            (1023, "1023 B"),
            (1024, "1.0 KiB"),
            (1_572_864, "1.5 MiB"),
            (u64::MAX, "16777216.0 TiB"),
        ] {
            assert_eq!(size(&bytes), expected);
        }
    }

    #[test]
    fn hidden_characters_become_visible() {
        let hostile = "a\u{202E}b\n\u{0}\u{200B}\u{2066}\u{FEFF}\u{85}";
        let expected = "a[U+202E]b[U+000A][U+0000][U+200B][U+2066][U+FEFF][U+0085]";
        assert_eq!(visible(hostile), expected);
        for harmless in ["", "Árvíztűrő", "שלום", "👩\u{200D}💻", "<b>"] {
            assert_eq!(visible(harmless), harmless);
        }
    }

    #[test]
    fn line_breaks_can_be_kept() {
        assert_eq!(
            visible_lines("a\r\nb\n\nc\u{202E}\rd"),
            "a\nb\n\nc[U+202E][U+000D]d"
        );
    }

    #[test]
    fn json_is_indented_and_visible() {
        let value = json!({ "a": ["x\ny", "\u{202E}"] });
        let expected = "{\n  \"a\": [\n    \"x\\ny\",\n    \"[U+202E]\"\n  ]\n}";
        assert_eq!(json(&value), expected);
    }

    #[test]
    fn durations_use_the_needed_units() {
        for (value, expected) in [
            (0, "0 s"),
            (59, "59 s"),
            (60, "1 min 0 s"),
            (3600, "1 h 0 min 0 s"),
            (90_061, "25 h 1 min 1 s"),
        ] {
            assert_eq!(seconds(Duration::from_secs(value)), expected);
        }
    }

    #[test]
    fn clock_uses_utc_and_two_digits() {
        let time = OffsetDateTime::from_unix_timestamp(3_723).unwrap();
        assert_eq!(clock(time), "01:02:03 UTC");
        let east = time.to_offset(UtcOffset::from_hms(2, 0, 0).unwrap());
        assert_eq!(clock(east), "01:02:03 UTC");
    }
}
