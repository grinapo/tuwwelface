//! Use of space by uploaded files, and the page of one file.

use askama::Template;

use super::table::{Column, Key, KeyOf, Rows};
use super::{filters, format, link};
use crate::tuwunel::id::MediaId;
use crate::tuwunel::media::{MediaDetails, MediaUse};

/// Columns of the users who uploaded files.
pub(crate) const USE: &[Column<KeyOf<MediaUse>>] = &[
    Column::text("id", "User ID", |u| Key::text(&u.user_id)),
    Column::text("name", "Display name", |u| Key::maybe_text(&u.displayname)),
    Column::number("files", "Files", |u| Key::count(Some(u.media_count))),
    Column::number("size", "Size", |u| Key::count(Some(u.media_length))),
];

/// Whether the homeserver can make a thumbnail of files of this type.
pub(crate) fn is_picture(content_type: &str) -> bool {
    let content_type = content_type.to_ascii_lowercase();
    content_type.starts_with("image/") && !content_type.starts_with("image/svg")
}

/// All users who uploaded files.
#[derive(Template)]
#[template(path = "media/list.html")]
pub(crate) struct List<'a> {
    pub list: Rows<'a, MediaUse>,
}

/// Path to a file.
#[derive(Template)]
#[template(path = "media/intro.html")]
pub(crate) struct Intro<'a> {
    pub file: &'a MediaId,
    /// It was uploaded to this homeserver.
    pub is_local: bool,
}

/// What the page of a file shows of its content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Preview {
    /// The picture.
    Shown,
    /// A link that shows the picture, because other servers would notice it.
    Offered,
    /// Nothing, since it is no picture.
    None,
}

/// The details of a file.
#[derive(Template)]
#[template(path = "media/file.html")]
pub(crate) struct File<'a> {
    pub file: &'a MediaId,
    /// Address of this page.
    pub address: &'a str,
    pub details: &'a MediaDetails,
    /// Name of the homeserver.
    pub server: &'a str,
    pub preview: Preview,
}

impl File<'_> {
    /// Encrypted files are stored without a useful type.
    fn may_be_encrypted(&self) -> bool {
        ["", "application/octet-stream"].contains(&self.details.media_type.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pictures_have_a_preview() {
        for good in ["image/png", "IMAGE/JPEG", "image/webp"] {
            assert!(is_picture(good), "{good}");
        }
        for bad in ["", "image", "image/svg+xml", "Image/SVG", "text/image/png"] {
            assert!(!is_picture(bad), "{bad}");
        }
    }
}
