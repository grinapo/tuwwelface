//! Uploaded files: use of space, details of one file and thumbnails. The files
//! of a user or a room are with those.

use std::mem;

use reqwest::{Method, StatusCode};
use serde::Deserialize;

use super::id::{MediaId, encode};
use super::{Answer, ApiError, Client, NO_LIMIT, Secret};

/// Largest accepted thumbnail. For files that it cannot decode, tuwunel returns
/// the original, which can have any size.
const MAX_THUMBNAIL: usize = 4 * 1024 * 1024;

/// Number and size of the files uploaded by one user.
#[derive(Debug, Deserialize)]
pub struct MediaUse {
    /// Full user ID.
    pub user_id: String,
    /// Display name.
    pub displayname: Option<String>,
    /// Number of files.
    pub media_count: u64,
    /// Size of all files in bytes.
    pub media_length: u64,
}

/// Everything known about a file.
#[derive(Debug, Deserialize)]
pub struct MediaDetails {
    /// User who uploaded it. Only known for files of this homeserver.
    pub user_id: Option<String>,
    /// Content type given at the upload. Empty if unknown.
    #[serde(default)]
    pub media_type: String,
    /// Size in bytes.
    pub media_length: Option<u64>,
    /// File name given at the upload.
    pub upload_name: Option<String>,
    /// When it was stored, in milliseconds since 1970.
    pub created_ts: Option<u64>,
}

/// How large a thumbnail should be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThumbnailSize {
    /// Cropped to a small square, for lists.
    Small,
    /// The complete picture, for the page of a file.
    Large,
}

/// A picture that browsers can show.
#[derive(Debug)]
pub struct Thumbnail {
    /// Content type found by looking at the content.
    pub content_type: &'static str,
    /// The content.
    pub content: Vec<u8>,
}

#[derive(Deserialize)]
struct Statistics {
    users: Vec<MediaUse>,
}

#[derive(Deserialize)]
struct Details {
    media_info: MediaDetails,
}

/// Recognises the pictures that are passed on. What uploader and homeserver say
/// about the type is not trusted. SVG is missing on purpose: it can contain
/// scripts.
fn picture_type(content: &[u8]) -> Option<&'static str> {
    if content.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if content.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if content.starts_with(b"GIF87a") || content.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if content.starts_with(b"RIFF") && content.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

fn path_of(file: &MediaId) -> String {
    format!("{}/{}", encode(file.server.as_str()), encode(file.id()))
}

impl Client {
    /// Lists all users who uploaded files, and the space these need.
    pub async fn media_use(&self, token: &Secret) -> Result<Answer<Vec<MediaUse>>, ApiError> {
        let path = format!("/_synapse/admin/v1/statistics/users/media?limit={NO_LIMIT}");
        let answer: Answer<Statistics> = self.get(token, &path).await?;
        Ok(answer.map(|answer| answer.users))
    }

    /// Like [`Client::media_use`], but only of files stored before `before`,
    /// in milliseconds since 1970.
    pub async fn media_use_before(
        &self,
        token: &Secret,
        before: u64,
    ) -> Result<Answer<Vec<MediaUse>>, ApiError> {
        // The homeserver includes the given time itself.
        let path = format!(
            "/_synapse/admin/v1/statistics/users/media?limit={NO_LIMIT}&until_ts={}",
            before.saturating_sub(1)
        );
        let answer: Answer<Statistics> = self.get(token, &path).await?;
        Ok(answer.map(|answer| answer.users))
    }

    /// Returns the details of a file. A file of another server is only known if
    /// a copy is stored here; the other server is not asked.
    pub async fn media(
        &self,
        token: &Secret,
        file: &MediaId,
    ) -> Result<Answer<MediaDetails>, ApiError> {
        let path = format!("/_synapse/admin/v1/media/{}", path_of(file));
        let answer: Answer<Details> = self.get(token, &path).await?;
        Ok(answer.map(|answer| answer.media_info))
    }

    /// Returns a thumbnail that is not animated.
    ///
    /// If the file belongs to another server, the homeserver may fetch it from
    /// there and store a copy.
    pub async fn thumbnail(
        &self,
        token: &Secret,
        file: &MediaId,
        size: ThumbnailSize,
    ) -> Result<Thumbnail, ApiError> {
        let size = match size {
            ThumbnailSize::Small => "width=96&height=96&method=crop",
            ThumbnailSize::Large => "width=640&height=480&method=scale",
        };
        let path = format!(
            "/_matrix/client/v1/media/thumbnail/{}?{size}&animated=false",
            path_of(file)
        );
        let request = self.request(Method::GET, &path, Some(token));
        let (status, mut content) = self.receive(request, self.timeout, MAX_THUMBNAIL).await?;
        match picture_type(&content) {
            Some(content_type) => Ok(Thumbnail {
                content_type,
                content: mem::take(&mut *content),
            }),
            None => Err(not_a_picture(status)),
        }
    }
}

fn not_a_picture(status: StatusCode) -> ApiError {
    ApiError::Unexpected {
        status,
        detail: "neither PNG, JPEG, GIF nor WebP".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_harmless_pictures_are_recognised() {
        for (content, expected) in [
            (&b"\x89PNG\r\n\x1a\nrest"[..], Some("image/png")),
            (b"\xff\xd8\xff\xe0", Some("image/jpeg")),
            (b"GIF89a", Some("image/gif")),
            (b"RIFF\x01\x02\x03\x04WEBPVP8 ", Some("image/webp")),
            (b"", None),
            (b"RIFF", None),
            (b"RIFF\x01\x02\x03\x04WAVE", None),
            (b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>", None),
            (b"<!DOCTYPE html>", None),
            (b" GIF89a", None),
        ] {
            assert_eq!(picture_type(content), expected, "{content:?}");
        }
    }
}
