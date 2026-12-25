//! Links between the pages of a long list.

/// Position in a list and links to its other pages.
#[derive(Debug, Default)]
pub struct Pager {
    /// Which entries are shown, such as "101 to 200 of 230".
    pub position: String,
    /// Address of the first page, unless it is shown.
    pub first: Option<String>,
    /// Address of the page before.
    pub previous: Option<String>,
    /// Address of the page after.
    pub next: Option<String>,
    /// Address of the last page, unless it is shown.
    pub last: Option<String>,
}

impl Pager {
    /// `page` counts from 1 and shows `shown` of `total` entries. `address`
    /// returns the address of a page.
    pub fn new(
        page: u32,
        per_page: u32,
        shown: usize,
        total: u64,
        address: impl Fn(u32) -> String,
    ) -> Self {
        let last = u32::try_from(total.div_ceil(u64::from(per_page)))
            .unwrap_or(u32::MAX)
            .max(1);
        let start = u64::from(page - 1) * u64::from(per_page);
        let position = match shown {
            0 if total == 0 => "none".to_owned(),
            0 => format!("nothing on page {page}, {total} in total"),
            _ => format!("{} to {} of {total}", start + 1, start + shown as u64),
        };
        let link = |condition: bool, target: u32| condition.then(|| address(target));
        Self {
            position,
            first: link(page > 1, 1),
            // After entries were deleted, the page can be far behind the end.
            previous: link(page > 1, (page - 1).min(last)),
            next: link(page < last, page.saturating_add(1)),
            last: link(page != last, last),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pager(page: u32, shown: usize, total: u64) -> (String, [Option<String>; 4]) {
        let pager = Pager::new(page, 100, shown, total, |page| page.to_string());
        let links = [pager.first, pager.previous, pager.next, pager.last];
        (pager.position, links)
    }

    fn links(targets: [u32; 4]) -> [Option<String>; 4] {
        targets.map(|target| (target > 0).then(|| target.to_string()))
    }

    #[test]
    fn links_lead_to_existing_pages() {
        for (page, shown, total, position, expected) in [
            (1, 0, 0, "none", [0, 0, 0, 0]),
            (1, 100, 100, "1 to 100 of 100", [0, 0, 0, 0]),
            (1, 100, 230, "1 to 100 of 230", [0, 0, 2, 3]),
            (2, 100, 230, "101 to 200 of 230", [1, 1, 3, 3]),
            (3, 30, 230, "201 to 230 of 230", [1, 2, 0, 0]),
            (9, 0, 230, "nothing on page 9, 230 in total", [1, 3, 0, 3]),
            (u32::MAX, 0, 0, "none", [1, 1, 0, 1]),
        ] {
            let expected = (position.to_owned(), links(expected));
            assert_eq!(pager(page, shown, total), expected);
        }
    }
}
