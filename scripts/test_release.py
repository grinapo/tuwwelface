"""Tests of release.py. Run with `python3 -m unittest discover -s scripts`."""

import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import release

SCRIPT = Path(release.__file__)


class Source(unittest.TestCase):
    """A small source directory whose files agree on version 1.2.0-rc1."""

    def setUp(self):
        self.root = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.root)
        (self.root / "debian").mkdir()
        self.write("Cargo.toml", '[package]\nname = "tuwwelface"\nversion = "1.2.0-rc1"\n')
        self.write("Cargo.lock",
                   '[[package]]\nname = "tuwwelface"\nversion = "1.2.0-rc1"\n')
        self.write("Changes", "1.3.0  unreleased\n  - not yet\n\n"
                              "1.2.0-rc1  2026-01-31\n  - first, on\n    two lines\n  - second\n\n"
                              "1.1.0  2025-01-01\n  - old\n")
        self.write("Changelog.md", "# Changelog\n\n## Unreleased\n\n- not yet\n\n"
                                   "## 1.2.0-rc1 (2026-01-31)\n\n- first\n")
        self.write("debian/control", "Source: tuwwelface\n"
                                     "Maintainer: Test <test@tuwwelface.test>\n")
        self.write("debian/changelog",
                   "tuwwelface (1.3.0) UNRELEASED; urgency=medium\n\n  * not yet\n\n"
                   " -- T <t@tuwwelface.test>  Sun, 01 Feb 2026 12:00:00 +0000\n\n"
                   "tuwwelface (1.1.0) unstable; urgency=medium\n\n  * old\n\n"
                   " -- T <t@tuwwelface.test>  Wed, 01 Jan 2025 12:00:00 +0000\n")
        release.write_debian_changelog(self.root)

    def write(self, name, text):
        (self.root / name).write_text(text, encoding="utf-8")

    def replace(self, name, old, new):
        text = (self.root / name).read_text(encoding="utf-8")
        self.assertIn(old, text)
        self.write(name, text.replace(old, new, 1))

    def assert_problem(self, part, tag=None):
        found = release.problems(self.root, tag)
        self.assertTrue(any(part in problem for problem in found), found)


class CheckTests(Source):
    def test_consistent_files_pass_and_unreleased_sections_are_ignored(self):
        self.assertEqual(release.problems(self.root, "v1.2.0-rc1"), [])

    def test_debian_entry_is_made_from_changes(self):
        text = (self.root / "debian/changelog").read_text(encoding="utf-8")
        self.assertTrue(text.startswith(
            "tuwwelface (1.2.0~rc1) unstable; urgency=medium\n\n"
            "  * first, on\n    two lines\n  * second\n\n"
            " -- Test <test@tuwwelface.test>  Sat, 31 Jan 2026 12:00:00 +0000\n"), text)
        self.assertNotIn("UNRELEASED", text)
        self.assertIn("(1.1.0)", text)

    def test_writing_twice_changes_nothing(self):
        before = (self.root / "debian/changelog").read_text(encoding="utf-8")
        release.write_debian_changelog(self.root)
        self.assertEqual((self.root / "debian/changelog").read_text(encoding="utf-8"), before)

    def test_other_version_in_cargo_toml(self):
        self.replace("Cargo.toml", "1.2.0-rc1", "1.2.0")
        self.assert_problem("Changes:4")
        self.assert_problem("Changelog.md:7")
        self.assert_problem("Cargo.lock")

    def test_malformed_version(self):
        self.replace("Cargo.toml", "1.2.0-rc1", "1.2")
        with self.assertRaisesRegex(release.Refused, "neither"):
            release.problems(self.root)

    def test_release_section_still_unreleased(self):
        self.write("Changes", "1.2.0-rc1  unreleased\n  - first\n")
        self.assert_problem("no released section")

    def test_different_dates(self):
        self.replace("Changelog.md", "2026-01-31", "2026-01-30")
        self.assert_problem("same date")

    def test_impossible_date(self):
        self.replace("Changes", "2026-01-31", "2026-02-31")
        self.assert_problem("is not a date")

    def test_broken_heading(self):
        self.replace("Changelog.md", "## 1.2.0-rc1 (2026-01-31)", "## 1.2.0-rc1")
        self.assert_problem("Changelog.md:7: heading not understood")

    def test_edited_changes_make_debian_changelog_stale(self):
        self.replace("Changes", "- second", "- changed")
        self.assert_problem("debian/changelog")

    def test_placeholder_maintainer(self):
        self.replace("debian/control", "test@tuwwelface.test", "a@example.org")
        self.assert_problem("debian/control:2")

    def test_wrong_tag(self):
        self.assert_problem("tag v1.2.0:", tag="v1.2.0")

    def test_the_program_refuses_with_status_1(self):
        def check():
            return subprocess.run([sys.executable, SCRIPT, "check", "--root", self.root],
                                  capture_output=True, text=True)
        self.assertEqual(check().returncode, 0)
        (self.root / "Changes").unlink()
        result = check()
        self.assertEqual(result.returncode, 1)
        self.assertIn("refused", result.stderr)


class RepositoryTests(Source):
    def setUp(self):
        super().setUp()
        self.git("init", "-q")
        self.git("add", ".")
        self.git("-c", "user.name=T", "-c", "user.email=t@tuwwelface.test",
                 "commit", "-q", "-m", "start")

    def git(self, *arguments):
        subprocess.run(["git", *arguments], cwd=self.root, check=True)

    def test_clean_tree_is_accepted(self):
        release.refuse_changes(self.root)

    def test_uncommitted_and_unknown_files_are_refused(self):
        self.write("stray", "x")
        self.replace("Changes", "second", "changed")
        with self.assertRaisesRegex(release.Refused, "(?s)Changes.*stray"):
            release.refuse_changes(self.root)
        with self.assertRaisesRegex(release.Refused, "stray"):
            release.refuse_changes(self.root, release.RELEASE_FILES)

    def test_existing_tag_is_refused(self):
        release.refuse_existing_tag(self.root, "v1.2.0-rc1")
        self.git("tag", "v1.2.0-rc1")
        with self.assertRaisesRegex(release.Refused, "exists already"):
            release.refuse_existing_tag(self.root, "v1.2.0-rc1")


if __name__ == "__main__":
    unittest.main()
