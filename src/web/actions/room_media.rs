//! Deleting the files of a room.
//!
//! The homeserver has no request for this. It only names the files that the
//! unencrypted events of a room mention, and deletes files of this server one
//! by one. The form shows these files and carries a mark of them, so that
//! nothing is deleted if the set has changed in the meantime.

use std::hash::{DefaultHasher, Hash, Hasher};

use super::media::{delete_each, own_file};
use super::{Done, Failure};
use crate::auth::sessions::Login;
use crate::tuwunel::Client;
use crate::tuwunel::id::{MediaId, RoomId};
use crate::tuwunel::room::RoomMedia;
use crate::view::actions::{Field, Form};

/// The files mentioned in a room, sorted out.
struct Files {
    /// Files of this server, each once. These can be deleted.
    local: Vec<MediaId>,
    /// Number of files of other servers.
    remote: usize,
    /// Number of addresses of this server's files that cannot be used.
    unusable: usize,
}

impl Files {
    fn of(media: &RoomMedia, own_server: &str) -> Self {
        let mut unusable = 0;
        let mut local: Vec<_> = media.local.iter().collect();
        local.sort_unstable();
        local.dedup();
        let local = local
            .into_iter()
            .filter_map(|address| {
                // What the homeserver calls local is checked again, as the
                // address goes into a request that deletes.
                let file = own_file(address, own_server);
                unusable += usize::from(file.is_none());
                file
            })
            .collect();
        let mut remote: Vec<_> = media.remote.iter().collect();
        remote.sort_unstable();
        remote.dedup();
        Self {
            local,
            remote: remote.len(),
            unusable,
        }
    }

    /// Tells one set of files of this server from another.
    fn mark(&self) -> String {
        let mut hasher = DefaultHasher::new();
        for file in &self.local {
            file.to_string().hash(&mut hasher);
        }
        format!("{}-{:x}", self.local.len(), hasher.finish())
    }
}

async fn files(client: &Client, login: &Login, room: &RoomId) -> Result<Files, Failure> {
    let media = client.room_media(login.token(), room).await;
    let media = media.map_err(Failure::Unchanged)?;
    Ok(Files::of(&media.value, login.server()))
}

/// Adds the files and what happens to them to the form.
pub(super) async fn fill(
    form: &mut Form,
    client: &Client,
    login: &Login,
    room: &RoomId,
) -> Result<(), Failure> {
    let files = files(client, login, room).await?;
    if files.local.is_empty() {
        let text = "No files of this server are known in this room.";
        return Err(Failure::Refused(text.to_owned()));
    }
    form.effects.extend([
        format!(
            "Are you sure? The {} files of this server listed below are deleted for good.",
            files.local.len()
        ),
        "A file that is also used elsewhere, such as in another room or a profile, is gone \
         there too."
            .to_owned(),
        "Files of encrypted messages are not known to the server and stay.".to_owned(),
        format!(
            "Files of other servers, {} here, cannot be deleted one by one and stay. See \
             \"Purge copies\" in the section Media.",
            files.remote
        ),
    ]);
    if files.unusable > 0 {
        form.effects.push(format!(
            "{} addresses are not usable and are left out.",
            files.unusable
        ));
    }
    form.items = files.local.iter().map(MediaId::to_string).collect();
    form.fields.push(Field::hidden("files", files.mark()));
    Ok(())
}

/// Deletes the files, if they are still those with the mark `seen`.
pub(super) async fn delete(
    client: &Client,
    login: &Login,
    room: &RoomId,
    seen: &str,
) -> Result<Done, Failure> {
    let files = files(client, login, room).await?;
    if files.mark() != seen {
        let text = "The files of the room are no longer those that were shown. Open the form \
                    again.";
        return Err(Failure::Refused(text.to_owned()));
    }
    delete_each(client, login, &files.local).await
}
