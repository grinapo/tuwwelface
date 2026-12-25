//! Finds things in pages.

/// A text that would do harm in several ways if it was not treated.
pub const HOSTILE: &str = "\"'><script>alert(1)</script>\u{202E}\n{{ 7*7 }}";

/// Checks that a page shows [`HOSTILE`] without being changed by it.
pub fn assert_harmless(path: &str, html: &str) {
    assert!(html.contains("&#60;script&#62;"), "{path}: not shown");
    // No script but the shipped ones of the frame.
    let scripts = html.matches("<script").count();
    let shipped = html.matches("<script src=\"/assets/").count();
    assert_eq!(scripts, shipped, "{path}");
    assert!(!html.contains('\u{202E}') && html.contains("[U+202E]"));
    for tag in html.split('<').filter_map(|tag| tag.split('>').next()) {
        for forbidden in ["style=", " on", "hx-on", "javascript:", "alert(1)"] {
            assert!(!tag.contains(forbidden), "{path}: <{tag}>");
        }
    }
}

pub fn title(html: &str) -> &str {
    let (_, rest) = html.split_once("<title>").expect("title");
    rest.split_once("</title>").expect("title end").0
}

/// The first column of a table.
pub fn first_cells(html: &str) -> Vec<&str> {
    let (_, body) = html.split_once("<tbody>").expect("table");
    let rows = body.split("<tr>").skip(1);
    rows.map(|row| {
        let cell = row.split("</td>").next().unwrap();
        let text = cell.trim_end_matches("</a>").trim_end_matches("</span>");
        text.rsplit('>').next().unwrap()
    })
    .collect()
}

/// Address, next step and state of a column header.
pub fn header(html: &str, label: &str) -> (String, String, Option<String>) {
    let (_, head) = html.split_once("<thead>").expect("table");
    let end = format!(">{label}</a></th>");
    let cell = head.split_once(&end).expect("header").0;
    let cell = cell.rsplit("<th").next().unwrap();
    let value = |name: &str| {
        let (_, rest) = cell.split_once(&format!("{name}=\""))?;
        Some(rest.split_once('"').unwrap().0.replace("&#38;", "&"))
    };
    let address = value("href").unwrap();
    (address, value("title").unwrap(), value("aria-sort"))
}
