#!/usr/bin/env python3
"""Check, prepare and build a release of tuwwelface.

`Cargo.toml` holds the version of the release. `Changes` holds its short
changelog, from which the entry of `debian/changelog` is generated. Sections
marked as unreleased are ignored everywhere.

Commands:
  check [--tag TAG]  report inconsistencies; changes nothing
  notes              print the short changelog of the release
  prepare            update Cargo.lock and debian/changelog, then check
  build              build the artifacts of the committed source into dist/
  release            prepare, test, commit, build and tag; never pushes

Needs Python 3.11 or later and only its standard library.
"""

import argparse
import datetime
import email.utils
import hashlib
import re
import shutil
import subprocess
import sys
import tarfile
import tomllib
from pathlib import Path

PACKAGE = "tuwwelface"
VERSION = re.compile(r"\d+\.\d+\.\d+(-[0-9A-Za-z]+(\.[0-9A-Za-z]+)*)?")
CHANGES_HEADING = re.compile(r"(\S+)\s+(\d{4}-\d{2}-\d{2}|unreleased)", re.I)
MARKDOWN_HEADING = re.compile(r"##\s+(\S+)\s+\((\d{4}-\d{2}-\d{2}|unreleased)\)", re.I)
DEBIAN_HEADING = re.compile(rf"{PACKAGE} \(([^)]+)\) ([^;]+);")
# Files a release commit may contain.
RELEASE_FILES = ("Cargo.toml", "Cargo.lock", "Changes", "Changelog.md", "debian/changelog")
# Tracked files that do not belong into the published source.
NOT_PUBLISHED = ("development", "AGENTS.md", "RUST.md", ".gitignore")


class Refused(Exception):
    """The release cannot go on; the message says what to do."""


def cargo_version(root):
    with open(root / "Cargo.toml", "rb") as file:
        version = tomllib.load(file)["package"]["version"]
    if not VERSION.fullmatch(version):
        raise Refused(f"Cargo.toml: version {version!r} is neither X.Y.Z nor X.Y.Z-suffix; "
                      "correct `version` under [package].")
    return version


def debian_version(version):
    """A pre-release has to sort before the release, which `~` does."""
    return version.replace("-", "~", 1)


def released_date(value, where):
    try:
        return datetime.date.fromisoformat(value)
    except ValueError:
        raise Refused(f"{where}: {value!r} is not a date; write YYYY-MM-DD.") from None


def changes_entry(root):
    """The newest released section of `Changes`: version, date, line, items."""
    lines = (root / "Changes").read_text(encoding="utf-8").splitlines()
    found, items = None, []
    for number, line in enumerate(lines, 1):
        if not line.strip():
            continue
        if not line[0].isspace():
            if found:
                break
            if line.strip().lower() == "unreleased":
                continue
            heading = CHANGES_HEADING.fullmatch(line.strip())
            if not heading:
                raise Refused(f"Changes:{number}: heading not understood; write "
                              "`VERSION  YYYY-MM-DD` or `VERSION  unreleased`.")
            if heading[2].lower() != "unreleased":
                date = released_date(heading[2], f"Changes:{number}")
                found = (heading[1], date, number)
        elif found:
            items.append(line.rstrip())
    if not found:
        raise Refused(f"Changes: no released section. Head the section of this release with "
                      f"`{cargo_version(root)}  YYYY-MM-DD` instead of `unreleased`.")
    if not items or not items[0].lstrip().startswith("- "):
        raise Refused(f"Changes:{found[2]}: the section needs lines like `  - what changed`.")
    return (*found, items)


def changelog_entry(root):
    """The newest released heading of `Changelog.md`: version, date, line."""
    lines = (root / "Changelog.md").read_text(encoding="utf-8").splitlines()
    for number, line in enumerate(lines, 1):
        if not line.startswith("## ") or line[3:].strip().lower() == "unreleased":
            continue
        heading = MARKDOWN_HEADING.fullmatch(line.strip())
        if not heading:
            raise Refused(f"Changelog.md:{number}: heading not understood; write "
                          "`## VERSION (YYYY-MM-DD)` or `## VERSION (unreleased)`.")
        if heading[2].lower() != "unreleased":
            return heading[1], released_date(heading[2], f"Changelog.md:{number}"), number
    raise Refused(f"Changelog.md: no released section. Add `## {cargo_version(root)} "
                  "(YYYY-MM-DD)`, with the date used in Changes.")


def maintainer(root):
    for number, line in enumerate((root / "debian/control").read_text("utf-8").splitlines(), 1):
        if line.startswith("Maintainer:"):
            value = line.partition(":")[2].strip()
            if not value or "@example." in value:
                raise Refused(f"debian/control:{number}: set a real `Maintainer:`.")
            return value
    raise Refused("debian/control: add a `Maintainer:` line to the source paragraph.")


def debian_entries(root):
    """The entries of `debian/changelog` as (version, distribution, text)."""
    text = (root / "debian/changelog").read_text(encoding="utf-8")
    entries = []
    for block in re.split(rf"(?m)^(?={PACKAGE} \()", text):
        if not block.strip():
            continue
        heading = DEBIAN_HEADING.match(block)
        if not heading:
            raise Refused(f"debian/changelog: an entry does not start with `{PACKAGE} (VERSION)`; "
                          "correct or remove it.")
        entries.append((heading[1], heading[2].strip(), block.strip() + "\n"))
    return entries


def render_debian_entry(root):
    version, date, _, items = changes_entry(root)
    body = "\n".join(re.sub(r"^\s*- ", "  * ", item) if item.lstrip().startswith("- ")
                     else "    " + item.strip() for item in items)
    # A fixed time of day makes the entry depend on the committed files only.
    stamp = email.utils.format_datetime(
        datetime.datetime.combine(date, datetime.time(12), datetime.timezone.utc))
    return (f"{PACKAGE} ({debian_version(version)}) unstable; urgency=medium\n\n"
            f"{body}\n\n -- {maintainer(root)}  {stamp}\n")


def write_debian_changelog(root):
    """Puts the entry of this release on top, replacing unreleased ones."""
    new = debian_version(cargo_version(root))
    older = [text for version, distribution, text in debian_entries(root)
             if version != new and distribution != "UNRELEASED"]
    text = "\n".join([render_debian_entry(root), *older])
    (root / "debian/changelog").write_text(text, encoding="utf-8")


def lock_version(root):
    with open(root / "Cargo.lock", "rb") as file:
        for package in tomllib.load(file)["package"]:
            if package["name"] == PACKAGE:
                return package["version"]
    return None


def problems(root, tag=None):
    """All inconsistencies between the files that name the version."""
    version = cargo_version(root)
    found = []
    dates = {}
    for name, read in (("Changes", changes_entry), ("Changelog.md", changelog_entry)):
        try:
            entry = read(root)
        except Refused as refused:
            found.append(str(refused))
            continue
        dates[name] = entry[1]
        if entry[0] != version:
            found.append(f"{name}:{entry[2]}: newest released section is {entry[0]}, but "
                         f"Cargo.toml says {version}. Add or rename the section of {version}, "
                         "or correct `version` in Cargo.toml.")
    if len(set(dates.values())) > 1:
        found.append(f"Changelog.md is dated {dates['Changelog.md']}, Changes "
                     f"{dates['Changes']}. Use the same date in both headings.")
    if lock_version(root) != version:
        found.append(f"Cargo.lock: {PACKAGE} is {lock_version(root)}, not {version}. "
                     "Run `scripts/release.py prepare`.")
    try:
        released = [e for e in debian_entries(root) if e[1] != "UNRELEASED"]
        if not released or released[0][2] != render_debian_entry(root):
            found.append(f"debian/changelog: the newest released entry is not the one made from "
                         f"Changes for {debian_version(version)}. "
                         "Run `scripts/release.py prepare`.")
    except Refused as refused:
        if str(refused) not in found:
            found.append(str(refused))
    if tag is not None and tag != f"v{version}":
        found.append(f"tag {tag}: does not match version {version} of Cargo.toml; "
                     f"the tag of this source is v{version}.")
    return found


def check(root, tag=None):
    found = problems(root, tag)
    if found:
        raise Refused("versions are inconsistent:\n  - " + "\n  - ".join(found))


def run(root, *command, capture=False):
    if not capture:
        print("+", " ".join(map(str, command)), flush=True)
    result = subprocess.run(command, cwd=root, text=True,
                            stdout=subprocess.PIPE if capture else None)
    if result.returncode != 0:
        raise Refused(f"`{' '.join(map(str, command))}` failed with status {result.returncode}.")
    return result.stdout


def uses_hg(root):
    return (root / ".hg").is_dir()


def changed_files(root):
    """Uncommitted and unknown files, according to git and to Mercurial."""
    git = run(root, "git", "status", "--porcelain", "-z", "--untracked-files=all",
              "--no-renames", capture=True)
    changed = {entry[3:] for entry in git.split("\0") if entry}
    if uses_hg(root):
        hg = run(root, "hg", "status", "-0", capture=True)
        changed |= {entry[2:] for entry in hg.split("\0") if entry}
    return sorted(changed)


def refuse_changes(root, allowed=()):
    other = [path for path in changed_files(root) if path not in allowed]
    if other:
        raise Refused("commit, remove or ignore these files first, so that the release matches "
                      "a commit:\n  - " + "\n  - ".join(other))


def refuse_existing_tag(root, tag):
    if run(root, "git", "tag", "--list", tag, capture=True).strip():
        raise Refused(f"the git tag {tag} exists already; release a new version.")
    if uses_hg(root) and tag in run(root, "hg", "tags", "-q", capture=True).splitlines():
        raise Refused(f"the Mercurial tag {tag} exists already; release a new version.")


def prepare(root):
    # Fails here, before anything is written, if the short changelog is not ready.
    version, entry = cargo_version(root), changes_entry(root)
    if entry[0] != version:
        check(root)
    run(root, "cargo", "update", "--workspace", "--offline")
    write_debian_changelog(root)
    check(root)


def sha256(path):
    with open(path, "rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def build(root):
    """Builds source archive, Debian package and binary archive from HEAD."""
    check(root)
    refuse_changes(root)
    version = cargo_version(root)
    name = f"{PACKAGE}-{version}"
    dist = root / "dist"
    if dist.exists():
        shutil.rmtree(dist)
    work = dist / "work"
    work.mkdir(parents=True)

    source = dist / f"{name}.tar.gz"
    run(root, "git", "archive", "--format=tar.gz", f"--prefix={name}/", "-o", source, "HEAD",
        "--", ".", *(f":(exclude){path}" for path in NOT_PUBLISHED))
    with tarfile.open(source) as archive:
        archive.extractall(work, filter="data")
    tree = work / name
    # -d: the toolchain may come from rustup, which dpkg does not know about.
    # Cargo itself refuses a compiler older than `rust-version`.
    run(tree, "dpkg-buildpackage", "-b", "-us", "-uc", "-d")

    packages = sorted(work.glob(f"{PACKAGE}_{debian_version(version)}_*.deb"))
    if len(packages) != 1:
        raise Refused(f"expected one Debian package in {work}, found {len(packages)}.")
    shutil.copy2(packages[0], dist)
    arch = packages[0].stem.rpartition("_")[2]

    binary_name = f"{name}-linux-{arch}"
    with tarfile.open(dist / f"{binary_name}.tar.gz", "w:gz") as archive:
        # The copy in the package directory is the stripped one.
        archive.add(tree / "debian" / PACKAGE / "usr/bin" / PACKAGE, f"{binary_name}/{PACKAGE}")
        for part in ("assets", "packaging", "tuwwelface.example.toml", "LICENSE", "README.md",
                     "Changes", "Changelog.md"):
            archive.add(tree / part, f"{binary_name}/{part}")

    artifacts = sorted(path for path in dist.iterdir() if path.is_file())
    (dist / "SHA256SUMS").write_text(
        "".join(f"{sha256(path)}  {path.name}\n" for path in artifacts), encoding="utf-8")
    (dist / "RELEASE_NOTES.txt").write_text(notes(root), encoding="utf-8")
    shutil.rmtree(work)
    print("built:", ", ".join(path.name for path in artifacts), "and SHA256SUMS in dist/")


def notes(root):
    return "\n".join(changes_entry(root)[3]) + "\n"


def commit(root, version):
    files = [path for path in changed_files(root) if path in RELEASE_FILES]
    if not files:
        return
    message = f"Release {version}\n"
    if uses_hg(root):
        # Commits the same files to Mercurial and git.
        message_file = root / "dist" / "commit-message"
        message_file.parent.mkdir(exist_ok=True)
        message_file.write_text(message, encoding="utf-8")
        run(root, "development/commit.sh", message_file, *files)
    else:
        run(root, "git", "commit", "-m", message, "--", *files)


def release(root):
    version = cargo_version(root)
    tag = f"v{version}"
    refuse_existing_tag(root, tag)
    refuse_changes(root, RELEASE_FILES)
    prepare(root)
    run(root, "cargo", "fmt", "--check")
    run(root, "cargo", "clippy", "--all-targets", "--locked", "--", "-D", "warnings")
    run(root, "cargo", "test", "--locked")
    commit(root, version)
    build(root)
    run(root, "git", "tag", "-a", tag, "-m", f"Release {version}")
    if uses_hg(root):
        run(root, "hg", "tag", tag)
    print(f"released {version}: tagged {tag}, artifacts in dist/. Nothing was pushed; "
          f"to publish, run `git push REMOTE main {tag}`.")


def main(arguments=None):
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", choices=("check", "notes", "prepare", "build", "release"))
    parser.add_argument("--tag", help="with check: the tag that must match the version")
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parent.parent,
                        help="source directory (default: the one of this script)")
    args = parser.parse_args(arguments)
    if args.tag is not None and args.command != "check":
        parser.error("--tag belongs to check")
    root = args.root.resolve()
    try:
        if args.command == "check":
            check(root, args.tag)
            print(f"ok: all files agree on version {cargo_version(root)}")
        elif args.command == "notes":
            print(notes(root), end="")
        else:
            {"prepare": prepare, "build": build, "release": release}[args.command](root)
    except (Refused, OSError, tomllib.TOMLDecodeError, KeyError) as error:
        print(f"release: refused: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
