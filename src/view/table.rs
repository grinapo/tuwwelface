//! Tables that are sorted by clicking the header of a column.
//!
//! Each click leads to the next of three states: ascending, descending, and the
//! original order. The state is part of the address, so it needs no script and
//! survives going back.

use std::net::IpAddr;

use super::pager::Pager;

/// A column that can be sorted.
#[derive(Debug)]
pub struct Column<K: 'static> {
    /// Name in addresses.
    pub name: &'static str,
    /// Text of the header.
    pub label: &'static str,
    /// Aligned like numbers.
    pub is_number: bool,
    /// How to sort: a [`KeyOf`] for rows sorted here, or whatever the
    /// homeserver needs to know.
    pub by: K,
}

impl<K> Column<K> {
    /// A column with text or times.
    pub const fn text(name: &'static str, label: &'static str, by: K) -> Self {
        Self {
            name,
            label,
            is_number: false,
            by,
        }
    }

    /// A column aligned like numbers.
    pub const fn number(name: &'static str, label: &'static str, by: K) -> Self {
        Self {
            name,
            label,
            is_number: true,
            by,
        }
    }
}

/// Returns the value of a row by which a column is sorted.
pub type KeyOf<R> = fn(&R) -> Key;

/// A value to sort by.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    /// Any number, also a time or an IP address.
    Number(u128),
    /// Text in lower case.
    Text(String),
    /// Nothing is known. Such rows come last in both directions.
    Missing,
}

impl Key {
    /// Text, without regard to case.
    pub fn text(text: &str) -> Self {
        if text.is_empty() {
            Self::Missing
        } else {
            Self::Text(text.to_lowercase())
        }
    }

    /// Text that may be unknown.
    pub fn maybe_text(text: &Option<String>) -> Self {
        text.as_deref().map_or(Self::Missing, Self::text)
    }

    /// A number that may be unknown.
    pub fn count(count: Option<u64>) -> Self {
        count.map_or(Self::Missing, |count| Self::Number(count.into()))
    }

    /// A time. The homeserver uses 0 for unknown ones.
    pub fn time(time: Option<u64>) -> Self {
        match time {
            None | Some(0) => Self::Missing,
            Some(time) => Self::Number(time.into()),
        }
    }

    /// An IP address, sorted by its value.
    pub fn address(address: &Option<String>) -> Self {
        let parsed = address.as_deref().and_then(|text| text.parse().ok());
        match parsed {
            Some(IpAddr::V4(address)) => Self::Number(u32::from(address).into()),
            Some(IpAddr::V6(address)) => Self::Number(address.into()),
            None => Self::maybe_text(address),
        }
    }
}

/// The column by which a table is sorted.
#[derive(Clone, Copy, Debug)]
pub struct Sort<K: 'static> {
    /// The column.
    pub column: &'static Column<K>,
    /// From the largest value to the smallest.
    pub descending: bool,
}

/// The header of a column with a link to its next state.
#[derive(Debug)]
pub struct Header {
    /// Text of the header.
    pub label: &'static str,
    /// Aligned like numbers.
    pub is_number: bool,
    /// Address of the table in the next state.
    pub address: String,
    /// What the next state is.
    pub next: &'static str,
    /// Current state, as in the attribute `aria-sort`.
    pub state: Option<&'static str>,
}

/// Chosen order and headers of a table.
#[derive(Debug)]
pub struct Table<K: 'static> {
    /// The chosen order; none is the original one.
    pub sort: Option<Sort<K>>,
    /// Headers of all columns.
    pub headers: Vec<Header>,
}

/// The part of a table that is shown on one page, with everything around it.
#[derive(Debug)]
pub struct Rows<'a, R> {
    /// The search text.
    pub search: &'a str,
    /// The chosen order as in the address, to be kept by a form.
    pub sort: &'a str,
    /// Headers of all columns.
    pub headers: &'a [Header],
    /// The rows of this page.
    pub shown: Vec<&'a R>,
    /// Links to the other pages.
    pub pager: Pager,
}

impl<K> Table<K> {
    /// `sort` is the name of a column, with "-" in front for descending order,
    /// or empty. `address` returns the address of the table for such a value.
    /// Returns nothing if there is no such column.
    pub fn new(
        columns: &'static [Column<K>],
        sort: &str,
        address: impl Fn(&str) -> String,
    ) -> Option<Self> {
        let (name, descending) = match sort.strip_prefix('-') {
            Some(name) => (name, true),
            None => (sort, false),
        };
        let column = columns.iter().find(|column| column.name == name);
        if column.is_none() && !sort.is_empty() {
            return None;
        }
        let headers = columns.iter().map(|column| {
            let (state, next, value) = match (column.name == name, descending) {
                (false, _) => (None, "Sort ascending", column.name.to_owned()),
                (true, false) => (
                    Some("ascending"),
                    "Sort descending",
                    format!("-{}", column.name),
                ),
                (true, true) => (Some("descending"), "Do not sort", String::new()),
            };
            Header {
                label: column.label,
                is_number: column.is_number,
                address: address(&value),
                next,
                state,
            }
        });
        Some(Self {
            headers: headers.collect(),
            sort: column.map(|column| Sort { column, descending }),
        })
    }

    /// Addition to the title of the page, such as ", by size, descending".
    pub fn title(&self) -> String {
        self.sort.as_ref().map_or_else(String::new, |sort| {
            let direction = if sort.descending { ", descending" } else { "" };
            format!(", by {}{direction}", sort.column.label)
        })
    }
}

impl<R> Table<KeyOf<R>> {
    /// The rows in the chosen order.
    pub fn sorted<'a>(&self, rows: impl IntoIterator<Item = &'a R>) -> Vec<&'a R> {
        match &self.sort {
            Some(sort) => sorted(rows, sort.column.by, sort.descending),
            None => rows.into_iter().collect(),
        }
    }
}

/// Sorts rows. Equal ones keep their order, and unknown values come last.
pub fn sorted<'a, R>(
    rows: impl IntoIterator<Item = &'a R>,
    key: KeyOf<R>,
    descending: bool,
) -> Vec<&'a R> {
    let mut rows: Vec<_> = rows.into_iter().map(|row| (key(row), row)).collect();
    rows.sort_by(|(a, _), (b, _)| match (a, b) {
        (Key::Missing, _) | (_, Key::Missing) => a.cmp(b),
        _ if descending => b.cmp(a),
        _ => a.cmp(b),
    });
    rows.into_iter().map(|(_, row)| row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLUMNS: &[Column<KeyOf<(&str, u64)>>] = &[
        Column {
            name: "name",
            label: "Name",
            is_number: false,
            by: |row| Key::text(row.0),
        },
        Column {
            name: "time",
            label: "Time",
            is_number: true,
            by: |row| Key::time(Some(row.1)),
        },
    ];

    fn table(sort: &str) -> Option<Table<KeyOf<(&'static str, u64)>>> {
        Table::new(COLUMNS, sort, |sort| format!("/?{sort}"))
    }

    #[test]
    fn clicks_go_through_three_states() {
        let mut sort = String::new();
        for (state, next) in [
            (None, "name"),
            (Some("ascending"), "-name"),
            (Some("descending"), ""),
        ] {
            let table = table(&sort).unwrap();
            assert_eq!(table.headers[0].state, state);
            assert_eq!(table.headers[0].address, format!("/?{next}"));
            // The other column always starts with ascending order.
            assert_eq!(
                (table.headers[1].state, table.headers[1].address.as_str()),
                (None, "/?time")
            );
            sort = next.to_owned();
        }
        assert_eq!(sort, "");
    }

    #[test]
    fn unknown_columns_are_refused() {
        for bad in ["-", "x", "--name", "Name", "name ", "-name,time"] {
            assert!(table(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn unknown_values_are_last_in_both_directions() {
        let rows = [("b", 0), ("", 10), ("A", 9), ("c", 10)];
        let names = |sort| {
            let rows = table(sort).unwrap().sorted(&rows);
            rows.into_iter().map(|row| row.0).collect::<Vec<_>>()
        };
        assert_eq!(names(""), ["b", "", "A", "c"]);
        assert_eq!(names("name"), ["A", "b", "c", ""]);
        assert_eq!(names("-name"), ["c", "b", "A", ""]);
        assert_eq!(names("time"), ["A", "", "c", "b"]);
        assert_eq!(names("-time"), ["", "c", "A", "b"]);
    }

    #[test]
    fn addresses_are_sorted_by_value() {
        let key = |text: &str| Key::address(&Some(text.to_owned()));
        assert!(key("192.0.2.9") < key("192.0.2.10"));
        assert!(key("192.0.2.9") < key("2001:db8::1"));
        assert!(key("2001:db8::1") < key("not an address"));
        assert_eq!(Key::address(&None), Key::Missing);
    }
}
