# Changelog

## 0.9.0 (2026-12-26) 

- The default of `ui.source_url` is the address of the source, no longer a
  placeholder.
- The GitHub workflow of every push and pull request builds the release
  artifacts too. GitHub keeps them for 14 days.
- README.md updated for release

## 0.1.0-rc1 (2026-12-25)

- The licence is `AGPL-3.0-or-later` instead of `AGPL-3.0-only`.
- `scripts/release.py` checks that all files agree on the version and builds the
  Debian package, a binary archive, a source archive and their checksums.
- GitHub workflows run the tests, and build these artifacts for version tags. A
  GitHub release is made only for a tag like `v1.2.3`.
- The room list can be limited to spaces. This loads the list of all rooms, as
  the homeserver cannot filter by type. Rooms below a space are shown on its
  hierarchy page.
- "Delete old files" first counts the uploaded files that match, and asks for
  confirmation with their number and size.
- Deleting old files, purging copies of files of other servers and purging the
  history of a room refuse a day in the future.
- Lists of files, of a user and of a room, have a checkbox per file of this
  server, and "Delete selected files". The chosen files are listed again, and
  the name of the server has to be typed. Shift-click sets all boxes between two
  (with the new script `select.js` in the asset directory).
- A room has the action "Delete media", which deletes the files of this server
  that the unencrypted events of the room name. Files of other servers and files
  of encrypted messages stay. A file also used elsewhere is gone there too.
- Event IDs in the data of events link to the page of that event: on the page
  of an event, in the content of messages that are not text, and in the state of
  a room.
- A server whose pause after the latest failure is over is shown as "failed
  earlier", without the warning mark. The homeserver keeps failure records long
  after that, so "failing" was also shown for failures of weeks ago.
- The hierarchy page of a room says why the homeserver does not list the rooms
  below it. The form for changing e-mail addresses warns that an address of
  another account is accepted, and that password reset then goes to the
  changed account.
- With `--devtest FILE` a button offers to measure the homeserver: times, sizes,
  numbers and field names of its answers are added to the file, without names,
  IDs, addresses or texts. Nothing is changed.
- Installation and use are described in `README.md`. Packaging: a Debian
  package with a runit service, which is not enabled by itself; examples for
  nginx, systemd and sysvinit.
- Configuration file in TOML, checked at startup. Unknown keys, invalid
  addresses and values out of range stop the start with a message. See
  `tuwwelface.example.toml`.
- Page frame with top line, menu, main area and bottom line. In narrow windows
  the menu is a row under the top line.
- Pages can be sent in two parts, so that the frame and a note on what is being
  loaded appear before the homeserver answers.
- Themes `dark` and `light`, switched by a button in the top line. A CSS file
  added to `themes/` in the asset directory adds a theme.
- Style sheets, fonts and icons are read from an asset directory at startup, and
  can be changed without rebuilding.
- Login with password or access token, for administrators of the homeserver
  only. Other users are refused. Attempts are limited. A reverse proxy must set
  `X-Forwarded-For`, so that clients are counted separately.
- Login by single sign-on, with one button per provider of the homeserver. Only
  the browser that started a login can finish it.
- Sessions expire after the configured time without activity. Logging out or
  expiry revokes the access token, unless it was entered by the user. A login
  or logout is completed even if the browser stops waiting, and a revocation
  that fails is tried again every minute.
- The bottom line shows version and lag of the homeserver, and everything that is
  running, with its duration.
- User list with search and filter, each view with its own address.
- Tables are sorted by clicking the header of a column: ascending, descending,
  original order. Sorting users by anything but the ID loads the complete list,
  as the homeserver cannot do it.
- Pages of a user: account, identity, connections, devices, rooms, memberships,
  media, pushers and account data. They can be switched while one is loading.
- Room list with search, filter and sorting. A complete room ID in the search
  field leads to the room.
- Pages of a room: overview, members, state, messages, media, hierarchy of a
  space and forward extremities. Single events have a page too.
- The members of a room can be limited to those from this server.
- The content of messages is hidden, because administrators can read rooms they
  are not in. "Show content" shows it for one page, and this is logged with user
  and room, but without the content.
- The rooms and memberships of a user are shown with the names of the rooms,
  as tables that can be sorted.
- User, room, event and media IDs are links. Users of other servers lead to
  their server.
- Media: number and size of files per user, and a page for each file, reached
  from lists or by entering its address.
- Pictures have previews in the lists of a user and of a room, and on the page of
  the file. Only PNG, JPEG, GIF and WebP are passed on; anything else is replaced
  by an icon. For files of other servers the preview is only loaded on request,
  because the homeserver may ask the other server for the file.
- Room directory with search.
- Federation: servers with their failures, next attempt and shared rooms.
- Scheduled tasks with result or error. They are always up to date. A note tells
  that deleting a room can be reported as complete although it failed.
- Registration tokens. They are never part of an address, so that they do not
  end up in logs or in the history of the browser.
- Changes to users: create, edit, reset the password, grant or revoke server
  administration, lock, suspend, deactivate, erase, reactivate, log out
  devices, redact events, delete media, join to a room, allow a cross-signing
  reset and send a server notice. Administrators cannot lock themselves out.
- Changes to rooms: make a user room admin, join a user, publish in or remove
  from the directory, block, reduce forward extremities, purge history and
  delete.
- Changes to files, servers and tokens: delete one file, delete files by age and
  size, purge copies of files of other servers, reset the connection to a
  server, and create, change and delete registration tokens.
- Every change has a page that names its target and effect; only its button
  changes anything. Changes that cannot be undone need the target to be typed.
- A form changes something only once, so reloading a result page repeats
  nothing. If the answer to a change is late, lost or unusable, the outcome is
  reported as unknown and not as a failure, so that it is checked before it is
  repeated. A connection that cannot be made is reported as that.
- A change runs to its end even if the browser goes away. "Notices" lists the
  results since login, with date and time.
- When stopped, the program waits up to 30 seconds for running requests and
  changes.
- Devices to log out are chosen without their IDs becoming part of an address.
  Forms that can end the own session say so.
- The page of a running task updates itself. After a room was deleted, it says
  whether the room is really gone, because the homeserver reports success even
  if removing the data failed.
- A page explains where abuse reports are found, as the homeserver has no list of
  them.
- Answers of the homeserver are kept for up to 5 minutes per login, so that going
  back is fast and shows the same rows. The top line shows the time of the data;
  "Refresh" loads it again. An answer that was asked for before a change or a
  "Refresh", and arrives after it, is not kept.
- Control characters and characters that change the direction of text are shown
  as their code, such as `[U+202E]`, so that names cannot pretend to be others.
- Security headers on every response, and refusal of changes requested by other
  web sites. Forms can only be sent to this service. Pages with message content
  or registration tokens are not stored by the browser.
- Control characters in error messages of the homeserver are replaced, so that
  such a message cannot imitate lines of the log.
- The log names logins with method and address, logouts, the start and end of
  changes, and at `debug` each request to the homeserver. Requests that pages
  make by themselves are logged at `debug` only, and an unusable `RUST_LOG` is
  reported.
- A warning at startup if `homeserver.url` uses http to another host, or the
  service listens on another than a loopback address.
- The nginx example keeps the login token of single sign-on out of the error log
  too.

