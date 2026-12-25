//! What is asked for when measuring, and which numbers are derived from the
//! answers.

use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::time::Instant;

use super::Measurer;
use crate::tuwunel::event::{Direction, MessageQuery};
use crate::tuwunel::id::{MediaId, RoomId, ServerName, UserId};
use crate::tuwunel::media::ThumbnailSize;
use crate::tuwunel::room::{RoomEntry, RoomQuery};
use crate::tuwunel::user::{MediaQuery, UserQuery};
use crate::tuwunel::{Answer, NO_LIMIT};

/// Users whose pages are all asked for.
const USERS: usize = 20;
/// Users whose number of rooms is counted.
const ROOM_COUNTS: usize = 200;
/// Rooms whose pages are all asked for, half of them the largest ones.
const ROOMS: usize = 20;
/// Other items of a kind that are looked at.
pub(super) const FEW: usize = 5;
/// Size and number of the pages of messages read in each direction.
const PAGE: u64 = 50;
const PAGES: usize = 4;

impl Measurer<'_> {
    pub(super) async fn server(&self) {
        let client = self.client;
        self.call("server version", client.server_state(), |state| {
            let version = &state.version;
            let plain = version.len() <= 40
                && version
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || ".-+ ()".contains(c));
            if plain {
                version.clone()
            } else {
                "unusual text".to_owned()
            }
        })
        .await;
        self.call("login methods", client.login_methods(), |methods| {
            format!(
                "password {}, single sign-on {}, {} providers",
                methods.password,
                methods.sso,
                methods.providers.len()
            )
        })
        .await;
    }

    pub(super) async fn users(&self) {
        let (client, token) = (self.client, self.token);
        let query = UserQuery {
            limit: NO_LIMIT,
            ..UserQuery::default()
        };
        let Some(list) = self
            .call("user list", client.users(token, &query), |answer| {
                sized(answer, answer.value.users.len())
            })
            .await
        else {
            return;
        };
        let users = list.value.users;
        let started = Instant::now();
        let mut names: Vec<_> = users.iter().map(|user| &user.displayname).collect();
        names.sort();
        self.log.line(format_args!(
            "sorting users by name: {} us",
            started.elapsed().as_micros()
        ));
        let ids: Vec<_> = users
            .iter()
            .filter_map(|user| UserId::parse(&user.name))
            .collect();
        self.log.line(format_args!(
            "user IDs that are not accepted: {}",
            users.len() - ids.len()
        ));
        for id in sample(&ids, USERS) {
            self.user(id).await;
        }
        let mut rooms = Vec::new();
        for id in sample(&ids, ROOM_COUNTS) {
            if self.ended.load(Ordering::Relaxed) {
                break;
            }
            if let Ok(answer) = client.joined_rooms(token, id).await {
                rooms.push(answer.value.len());
            }
        }
        self.log
            .line(format_args!("rooms per user: {}", spread(rooms)));
    }

    async fn user(&self, id: &UserId) {
        let (client, token) = (self.client, self.token);
        self.call("user account", client.user(token, id), |a| sized(a, 1))
            .await;
        self.call("user connections", client.connections(token, id), |a| {
            sized(a, a.value.len())
        })
        .await;
        self.call("user devices", client.devices(token, id), |a| {
            sized(a, a.value.len())
        })
        .await;
        self.call("user rooms", client.joined_rooms(token, id), |a| {
            sized(a, a.value.len())
        })
        .await;
        self.call("user memberships", client.memberships(token, id), |a| {
            sized(a, a.value.len())
        })
        .await;
        let query = MediaQuery {
            sort: None,
            from: 0,
            limit: 100,
        };
        self.call("user media", client.user_media(token, id, query), |a| {
            sized(a, a.value.media.len())
        })
        .await;
        self.call("user pushers", client.pushers(token, id), |a| {
            sized(a, a.value.len())
        })
        .await;
        self.call("user account data", client.account_data(token, id), |a| {
            sized(a, 1)
        })
        .await;
    }

    /// Returns the sampled rooms.
    pub(super) async fn rooms(&self) -> Vec<RoomId> {
        let (client, token) = (self.client, self.token);
        let query = RoomQuery::complete();
        let Some(list) = self
            .call("room list", client.rooms(token, &query), |answer| {
                sized(answer, answer.value.rooms.len())
            })
            .await
        else {
            return Vec::new();
        };
        let mut rooms: Vec<&RoomEntry> = list.value.rooms.iter().collect();
        let started = Instant::now();
        rooms.sort_by_key(|room| std::cmp::Reverse(room.joined_members));
        self.log.line(format_args!(
            "sorting rooms by members: {} us",
            started.elapsed().as_micros()
        ));
        let members = rooms.iter().map(|room| room.joined_members);
        let members = members.map(|n| usize::try_from(n).unwrap_or(usize::MAX));
        self.log.line(format_args!(
            "members per room: {}",
            spread(members.collect())
        ));
        let large = rooms.len().min(ROOMS / 2);
        let (first, rest) = rooms.split_at(large);
        let chosen = first.iter().chain(sample(rest, ROOMS - ROOMS / 2));
        let chosen: Vec<_> = chosen
            .filter_map(|room| RoomId::parse(&room.room_id))
            .collect();
        for room in &chosen {
            self.room(room).await;
        }
        chosen
    }

    async fn room(&self, room: &RoomId) {
        let (client, token) = (self.client, self.token);
        self.call("room details", client.room(token, room), |a| {
            let block = if a.value.block.is_ok() {
                "known"
            } else {
                "failed"
            };
            sized(a, 1) + ", block state " + block
        })
        .await;
        self.call("room members", client.members(token, room), |a| {
            sized(a, a.value.len())
        })
        .await;
        self.call("room media", client.room_media(token, room), |a| {
            sized(a, a.value.local.len() + a.value.remote.len())
        })
        .await;
        self.call("room hierarchy", client.hierarchy(token, room, None), |a| {
            sized(a, a.value.rooms.len())
        })
        .await;
        let extremities = client.forward_extremities(token, room);
        self.call("room extremities", extremities, |a| sized(a, a.value.len()))
            .await;
        self.call("room state", client.room_state(token, room), |a| {
            sized(a, a.value.len())
        })
        .await;
    }

    /// Reads towards the past and back again, and compares which events were
    /// seen. Only their IDs are compared, and nothing of them is recorded.
    pub(super) async fn messages(&self, room: &RoomId) {
        let mut query = MessageQuery {
            from: None,
            direction: Direction::Older,
            limit: PAGE,
        };
        let mut older = Vec::new();
        for _ in 0..PAGES {
            let Some((ids, end)) = self.page(room, &query).await else {
                return;
            };
            older.extend(ids);
            let Some(end) = end else { break };
            query.from = Some(end);
        }
        // If the start of the room was reached, this reads from the start.
        if older.len() < PAGE as usize * PAGES {
            query.from = None;
        }
        query.direction = Direction::Newer;
        let mut newer = Vec::new();
        for _ in 0..=PAGES {
            let Some((ids, end)) = self.page(room, &query).await else {
                return;
            };
            newer.extend(ids);
            let Some(end) = end else { break };
            query.from = Some(end);
        }
        let past: HashSet<_> = older.iter().collect();
        let back: HashSet<_> = newer.iter().collect();
        self.log.line(format_args!(
            "messages there and back: {} older, {} newer, {} missing on the way back, \
             {} and {} repeated",
            older.len(),
            newer.len(),
            past.difference(&back).count(),
            older.len() - past.len(),
            newer.len() - back.len(),
        ));
    }

    async fn page(
        &self,
        room: &RoomId,
        query: &MessageQuery,
    ) -> Option<(Vec<String>, Option<String>)> {
        let what = match query.direction {
            Direction::Older => "messages older",
            Direction::Newer => "messages newer",
        };
        let list = self
            .call(what, self.client.messages(self.token, room, query), |a| {
                sized(a, a.value.events.len())
            })
            .await?
            .value;
        let ids = list.events.into_iter().map(|event| event.event_id);
        Some((ids.collect(), list.end))
    }

    /// Files and thumbnails, of this homeserver only, as asking for others
    /// could make it fetch them.
    pub(super) async fn media(&self, server: &str) {
        let (client, token) = (self.client, self.token);
        let Some(mut statistics) = self
            .call("media statistics", client.media_use(token), |a| {
                sized(a, a.value.len())
            })
            .await
        else {
            return;
        };
        statistics
            .value
            .sort_by_key(|user| std::cmp::Reverse(user.media_count));
        let users = statistics.value.iter();
        let users = users.filter_map(|user| UserId::parse(&user.user_id));
        for user in users.filter(|user| user.server() == server).take(FEW) {
            let query = MediaQuery {
                sort: None,
                from: 0,
                limit: 100,
            };
            let Ok(list) = client.user_media(token, &user, query).await else {
                continue;
            };
            for entry in sample(&list.value.media, FEW) {
                let Some(file) = MediaId::new(server, &entry.media_id) else {
                    self.log.line("a media ID that is not accepted");
                    continue;
                };
                self.call("file details", client.media(token, &file), |a| sized(a, 1))
                    .await;
                let is_picture = entry.media_type.starts_with("image/");
                let small = client.thumbnail(token, &file, ThumbnailSize::Small);
                let what = if is_picture {
                    "thumbnail of a picture"
                } else {
                    "thumbnail of another file"
                };
                self.call(what, small, |thumbnail| {
                    format!(
                        "{}, {} bytes",
                        thumbnail.content_type,
                        thumbnail.content.len()
                    )
                })
                .await;
            }
        }
    }

    pub(super) async fn others(&self) {
        let (client, token) = (self.client, self.token);
        let destinations = self
            .call("federation destinations", client.destinations(token), |a| {
                sized(a, a.value.len())
            })
            .await;
        if let Some(destinations) = destinations {
            let names = destinations.value.iter();
            let names: Vec<_> = names
                .filter_map(|other| ServerName::parse(&other.server))
                .collect();
            for name in sample(&names, FEW) {
                self.call("one destination", client.destination(token, name), |a| {
                    sized(a, 1)
                })
                .await;
                self.call("shared rooms", client.shared_rooms(token, name), |a| {
                    sized(a, a.value.len())
                })
                .await;
            }
        }
        self.call("scheduled tasks", client.tasks(token), |a| {
            sized(a, a.value.len())
        })
        .await;
        self.call("room directory", client.public_rooms(token), |a| {
            sized(a, a.value.len())
        })
        .await;
        // The field names of this answer are fixed; the tokens are values.
        self.call(
            "registration tokens",
            client.registration_tokens(token),
            |a| sized(a, a.value.len()),
        )
        .await;
    }
}

fn sized<T>(answer: &Answer<T>, entries: usize) -> String {
    format!("{} bytes, {entries} entries", answer.size)
}

/// Smallest, middle and largest value.
fn spread(mut values: Vec<usize>) -> String {
    values.sort_unstable();
    match (values.first(), values.get(values.len() / 2), values.last()) {
        (Some(min), Some(median), Some(max)) => {
            format!(
                "{} values, min {min}, median {median}, max {max}",
                values.len()
            )
        }
        _ => "no values".to_owned(),
    }
}

/// At most `count` items, evenly spread over all.
fn sample<T>(items: &[T], count: usize) -> impl Iterator<Item = &T> {
    let step = items.len().div_ceil(count).max(1);
    items.iter().step_by(step)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_are_spread_and_limited() {
        let items: Vec<_> = (0..100).collect();
        assert!(sample(&items, 5).eq(&[0, 20, 40, 60, 80]));
        assert_eq!(sample(&items[..3], 5).count(), 3);
        assert_eq!(sample(&items[..0], 5).count(), 0);
        assert_eq!(spread(vec![3, 1, 2]), "3 values, min 1, median 2, max 3");
    }
}
