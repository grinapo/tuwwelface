# tuwwelface

A web interface for administrators of a [tuwunel](https://github.com/matrix-construct/tuwunel)
Matrix homeserver: users, rooms, media, federation, tasks and registration
tokens can be looked at and changed in the browser.

The program is a small server between the browser and the homeserver. The access
tokens stay in the server; the browser only gets a session cookie. It keeps no
database: restarting it logs everyone out. The tokens of those logins stay valid
at the homeserver, and their devices, named "tuwwelface", can be removed there.

It was written against tuwunel 2.1.1. It is tested with a simulated homeserver,
not against a running tuwunel.

## Requirements

- A tuwunel homeserver, and an account that is one of its administrators, that
  is, a member of its admin room.
- A reverse proxy that provides HTTPS, unless it is only used on the same
  machine.
- To build: Rust 1.100.1 or later.
- Memory: up to 64 MiB of answers of the homeserver are kept per login, as
  received; decoded they take more.

## Installation

### Debian package

In the source directory:

```bash
dpkg-buildpackage -b -us -uc
```

With Rust installed by rustup instead of the Debian packages, add `-d`. The build
downloads the Rust libraries from crates.io, unless they are cached already. The
package is written to the parent directory:

```bash
sudo apt install ../tuwwelface_*_amd64.deb
```

It installs the program, the assets, `/etc/tuwwelface/tuwwelface.toml` and a
runit service, which is not enabled.

### By hand

```bash
cargo build --release --locked
```

```bash
sudo install -m 0755 target/release/tuwwelface /usr/bin/
```

```bash
sudo mkdir -p /usr/share/tuwwelface /etc/tuwwelface && sudo cp -R assets /usr/share/tuwwelface/
```

```bash
sudo install -m 0644 tuwwelface.example.toml /etc/tuwwelface/tuwwelface.toml
```

```bash
sudo adduser --system --group --no-create-home --home /nonexistent tuwwelface
```

## Configuration

Edit `/etc/tuwwelface/tuwwelface.toml`; every setting is explained in it. At
least these have to be changed:

- `public_url`: the address in the browser's address bar. If it differs, every
  button answers with "Request refused".
- `homeserver.url`: how this program reaches the homeserver.
- `homeserver.public_url`: how browsers reach it, for single sign-on.
- `ui.source_url`: where the source of the running version can be obtained.

## Running

With runit, enable the service that the package installs:

```bash
sudo ln -s /etc/sv/tuwwelface /etc/service/
```

The log is in `/var/log/tuwwelface/current`. When installing by hand, copy
`packaging/runit` to `/etc/sv/tuwwelface` and create the log directory. Examples
for systemd and sysvinit are in `packaging/`, and in
`/usr/share/doc/tuwwelface/examples/` of the package.

The log level is set by the environment variable `RUST_LOG`, by default `info`.
At `info` there is a line for each page, login, logout and change. With
`RUST_LOG=info,tuwwelface=debug` there is also one for each request to the
homeserver, with status, duration and size, and for what the cache does. The
`number` of a request connects the lines that belong to it.

When stopped, it waits up to 30 seconds for requests and changes that are still
running.

## Measurements for developers

Started with `--devtest FILE`, tuwwelface shows a button "Measure" to logged in
administrators. It asks the homeserver for samples of what the pages show and
adds to `FILE` how long each request took, how large the answer was, how many
entries it had and which fields. Names, IDs, addresses, texts and tokens are not
written; read the file before you pass it on. Nothing is changed. The requests
put load on the server for some minutes. Reading messages is a separate choice.
A new file can only be read by the user that runs tuwwelface. The systemd
example does not let the service write files, so start the program by hand for
measuring.

## Reverse proxy

`packaging/nginx/tuwwelface.conf` is an example for nginx. Any other proxy must:

- pass the path and query unchanged, without decoding `%2F`;
- append the client's address to `X-Forwarded-For`, and run on the same machine,
  as the header is ignored otherwise;
- not buffer responses that carry `X-Accel-Buffering: no`, or pages appear only
  when complete;
- not log the query of `/login/sso/return`, which contains a login token.

## Logging in

With user name and password, by single sign-on if the homeserver offers it, or
with an access token. A token entered by hand stays valid after logging out;
tokens obtained by the other two ways are revoked.

For single sign-on, tuwunel first shows a page that asks whether to continue to
`public_url`. To skip it, add the host name of `public_url` to
`approved_redirect_hosts` in the section `[global.authentication.oidc]` of
tuwunel's configuration. If tuwunel is configured with
`sso_custom_providers_page`, single sign-on from here does not work.

## Navigation

The interface is designed around the browser _Back_ button feature: going back should always land you where you're coming from.

## Security

- Whoever can log in controls the homeserver. Limit who can reach this service,
  if you can, for example with the `allow` and `deny` lines of the nginx
  example.
- Login attempts are limited to 10 in 5 minutes per client address (per /64
  network with IPv6) and 100 from all addresses together. A few clients can
  reach the total, and then nobody can log in until it passes; existing logins
  go on working. Limiting who can reach the service prevents this.
- tuwwelface warns at startup if `homeserver.url` uses http to another host, or
  if it listens on another than a loopback address.
- Changes need a confirmation; those that cannot be undone need the target to be
  typed. Every change is logged with the administrator, the target and the
  result.
- Administrators can read the content of rooms they are not in. It is hidden
  until asked for, and showing it is logged.
- The asset directory must be writable only by root or the deploying user: its
  script runs in the administrators' browsers.

## Development

```bash
cargo test
```

The tests need no homeserver and no network besides the loopback interface.

## Releasing

The version is set in `Cargo.toml`. Before a release, head its section in
`Changes` with `VERSION  YYYY-MM-DD`, and in `Changelog.md` with
`## VERSION (YYYY-MM-DD)`. Sections marked `unreleased` are ignored.

```bash
scripts/release.py release
```

This updates `Cargo.lock`, writes the entry of `debian/changelog` from `Changes`,
runs the tests, commits, builds the artifacts into `dist/` and sets the tag
`vVERSION`. It pushes nothing. `check` only reports inconsistencies, and `build`
only builds the artifacts of the committed source. The script needs Python 3.11
or later, `debhelper` and `dpkg-dev`.

On GitHub, every push and pull request is tested and built, and the same artifacts
are attached to the workflow run. They are named after the version in
`Cargo.toml`, also if the source has changed since that release. A GitHub release
is made only for a tag of a plain version such as `v1.2.3`.

## Licence

GNU Affero General Public License, version 3 or any later version
(`AGPL-3.0-or-later`); see `LICENSE`. htmx is under the
0BSD licence, the font Marmelad under the SIL Open Font License 1.1.
