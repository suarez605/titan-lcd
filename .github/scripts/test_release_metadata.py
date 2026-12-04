#!/usr/bin/env python3
"""Unit tests for .github/scripts/release_metadata.py."""

from __future__ import annotations

import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPT_DIR))

import release_metadata  # noqa: E402


def git(repo: Path, *args: str) -> str:
    result = subprocess.run(
        ["git", "-c", "user.name=test", "-c", "user.email=test@example.com", *args],
        cwd=repo,
        text=True,
        capture_output=True,
        check=True,
    )
    return result.stdout.strip()


class ReleaseMetadataTest(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = Path(tempfile.mkdtemp(prefix="titan-lcd-meta-"))
        self.addCleanup(shutil.rmtree, self.tmp, ignore_errors=True)
        (self.tmp / "Cargo.toml").write_text(
            '[package]\nname = "titan-lcd"\nversion = "0.1.0"\n',
            encoding="utf-8",
        )
        git(self.tmp, "init", "-q", "-b", "main")
        git(self.tmp, "add", "-A")
        git(self.tmp, "commit", "-q", "-m", "initial")
        self.initial_sha = git(self.tmp, "rev-parse", "HEAD")

    def add_commit(self, message: str) -> str:
        (self.tmp / "note.txt").write_text(message, encoding="utf-8")
        git(self.tmp, "add", "-A")
        git(self.tmp, "commit", "-q", "-m", message)
        return git(self.tmp, "rev-parse", "HEAD")

    def tag(self, name: str, sha: str) -> None:
        git(self.tmp, "tag", name, sha)

    def compute(self, mode: str, sha: str | None = None, recovery: str | None = None):
        return release_metadata.compute(
            mode,
            self.tmp,
            sha or git(self.tmp, "rev-parse", "HEAD"),
            recovery,
        )

    def test_check_mode_has_no_tag(self):
        meta = self.compute("check")
        self.assertEqual(meta["base_version"], "0.1.0")
        self.assertEqual(meta["deb_version"], "0.1.0~dev.0-1")
        self.assertEqual(meta["release_tag"], "")
        self.assertEqual(meta["publish"], "false")

    def test_first_development_build(self):
        self.tag("v0.0.1", self.initial_sha)
        meta = self.compute("development")
        self.assertEqual(meta["release_tag"], "v0.1.0-dev.1")
        self.assertEqual(meta["deb_version"], "0.1.0~dev.1-1")
        self.assertEqual(meta["notes_start_tag"], "v0.0.1")
        self.assertEqual(meta["publish"], "true")

    def test_development_rerun_reuses_tag(self):
        self.tag("v0.0.1", self.initial_sha)
        self.tag("v0.1.0-dev.1", self.initial_sha)
        meta = self.compute("development")
        self.assertEqual(meta["release_tag"], "v0.1.0-dev.1")
        self.assertEqual(meta["deb_version"], "0.1.0~dev.1-1")

    def test_development_number_increases_for_new_commit(self):
        self.tag("v0.0.1", self.initial_sha)
        self.tag("v0.1.0-dev.1", self.initial_sha)
        new_sha = self.add_commit("second")
        meta = self.compute("development", sha=new_sha)
        self.assertEqual(meta["release_tag"], "v0.1.0-dev.2")
        self.assertEqual(meta["deb_version"], "0.1.0~dev.2-1")
        self.assertEqual(meta["notes_start_tag"], "v0.1.0-dev.1")

    def test_development_numbers_are_numeric_not_lexical(self):
        self.tag("v0.0.1", self.initial_sha)
        for index in (1, 2, 9, 10):
            self.tag(f"v0.1.0-dev.{index}", self.initial_sha)
        new_sha = self.add_commit("later")
        meta = self.compute("development", sha=new_sha)
        self.assertEqual(meta["release_tag"], "v0.1.0-dev.11")

    def test_production_creates_stable_tag(self):
        self.tag("v0.0.1", self.initial_sha)
        meta = self.compute("production")
        self.assertEqual(meta["release_tag"], "v0.1.0")
        self.assertEqual(meta["deb_version"], "0.1.0-1")
        self.assertEqual(meta["notes_start_tag"], "v0.0.1")
        self.assertEqual(meta["publish"], "true")

    def test_production_same_commit_is_repairable(self):
        self.tag("v0.1.0", self.initial_sha)
        meta = self.compute("production", sha=self.initial_sha)
        self.assertEqual(meta["publish"], "true")

    def test_production_different_commit_is_skipped(self):
        self.tag("v0.1.0", self.initial_sha)
        newer = self.add_commit("docs after release")
        meta = self.compute("production", sha=newer)
        self.assertEqual(meta["publish"], "false")
        self.assertEqual(meta["release_tag"], "v0.1.0")

    def test_recovery_rejects_development_tag(self):
        self.tag("v0.1.0-dev.1", self.initial_sha)
        with self.assertRaises(release_metadata.MetadataError):
            self.compute("production", sha=self.initial_sha, recovery="v0.1.0-dev.1")

    def test_recovery_rejects_version_mismatch(self):
        self.tag("v0.0.1", self.initial_sha)
        with self.assertRaises(release_metadata.MetadataError):
            self.compute("production", sha=self.initial_sha, recovery="v0.0.1")

    def test_recovery_rejects_missing_tag(self):
        with self.assertRaises(release_metadata.MetadataError):
            self.compute("production", sha=self.initial_sha, recovery="v0.1.0")

    def test_recovery_rejects_wrong_commit(self):
        self.tag("v0.1.0", self.initial_sha)
        newer = self.add_commit("not the release commit")
        with self.assertRaises(release_metadata.MetadataError):
            self.compute("production", sha=newer, recovery="v0.1.0")

    def test_recovery_accepts_matching_stable_tag(self):
        self.tag("v0.1.0", self.initial_sha)
        meta = self.compute("production", sha=self.initial_sha, recovery="v0.1.0")
        self.assertEqual(meta["publish"], "true")
        self.assertEqual(meta["release_tag"], "v0.1.0")

    def test_deb_version_orders_before_stable(self):
        dev = release_metadata.compute("check", self.tmp, self.initial_sha)
        stable = release_metadata.compute("production", self.tmp, self.initial_sha)
        result = subprocess.run(
            ["dpkg", "--compare-versions", dev["deb_version"], "lt", f'{stable["base_version"]}-1'],
            check=False,
        )
        if shutil.which("dpkg"):
            self.assertEqual(result.returncode, 0)


if __name__ == "__main__":
    unittest.main()
