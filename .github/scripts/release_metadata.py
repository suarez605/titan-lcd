#!/usr/bin/env python3
"""Compute release metadata for the titan-lcd build-and-release workflow.

Emits `key=value` pairs on stdout, in the format expected by the
``$GITHUB_OUTPUT`` file of a GitHub Actions step.

The metadata is computed from the checked out source tree and the git tags
already present in the repository, so a rerun of the same merge commit is
idempotent: it reuses the development tag created by the first run instead of
allocating a new number.

Keys emitted:

``base_version``
    Public version taken from ``Cargo.toml`` (for example ``0.1.0``).
``deb_version``
    Debian package version (for example ``0.1.0~dev.1-1``).
``release_tag``
    Git tag to create or reuse (for example ``v0.1.0-dev.1``).
``notes_start_tag``
    Tag to start generated release notes from, or empty for the first release.
``publish``
    ``true`` when the release job should create or repair a release.
``source_sha``
    Commit SHA the release must point at.
``channel``
    One of ``check``, ``development`` or ``production``.
"""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
import tomllib
from pathlib import Path

STABLE_RE = re.compile(r"^v(\d+)\.(\d+)\.(\d+)$")
DEV_RE = re.compile(r"^v(\d+)\.(\d+)\.(\d+)-dev\.(\d+)$")


class MetadataError(RuntimeError):
    """Raised when release metadata cannot be computed safely."""


def run_git(args: list[str], repo_root: Path) -> str:
    result = subprocess.run(
        ["git", *args],
        cwd=repo_root,
        text=True,
        capture_output=True,
        check=False,
    )
    if result.returncode != 0:
        raise MetadataError(f"git {' '.join(args)} failed: {result.stderr.strip()}")
    return result.stdout.strip()


def read_base_version(repo_root: Path) -> str:
    manifest = repo_root / "Cargo.toml"
    if not manifest.is_file():
        raise MetadataError(f"{manifest} not found")
    with manifest.open("rb") as handle:
        data = tomllib.load(handle)
    try:
        version = data["package"]["version"]
    except KeyError as exc:
        raise MetadataError("Cargo.toml has no package.version") from exc
    if not STABLE_RE.match(f"v{version}"):
        raise MetadataError(f"Cargo.toml version {version!r} is not a plain X.Y.Z version")
    return version


def list_tags(repo_root: Path) -> list[str]:
    output = run_git(["tag", "--list", "v*"], repo_root)
    return [line.strip() for line in output.splitlines() if line.strip()]


def tag_commit(repo_root: Path, tag: str) -> str | None:
    try:
        return run_git(["rev-parse", f"{tag}^{{commit}}"], repo_root)
    except MetadataError:
        return None


def version_tuple(version: str) -> tuple[int, int, int]:
    return tuple(int(part) for part in version.split("."))


def dev_numbers(tags: list[str], base: str) -> list[int]:
    numbers = []
    for tag in tags:
        match = DEV_RE.match(tag)
        if match and f"{match.group(1)}.{match.group(2)}.{match.group(3)}" == base:
            numbers.append(int(match.group(4)))
    return sorted(numbers)


def previous_stable_tag(tags: list[str], base: str) -> str:
    base_tuple = version_tuple(base)
    older = []
    for tag in tags:
        match = STABLE_RE.match(tag)
        if match:
            version = version_tuple(match.group(0)[1:])
            if version < base_tuple:
                older.append(version)
    if not older:
        return ""
    best = max(older)
    return f"v{best[0]}.{best[1]}.{best[2]}"


def notes_start_for_development(tags: list[str], base: str, number: int) -> str:
    if number > 1:
        return f"v{base}-dev.{number - 1}"
    return previous_stable_tag(tags, base)


def validate_recovery(recovery_tag: str, base: str, repo_root: Path, sha: str) -> str:
    match = STABLE_RE.match(recovery_tag)
    if not match:
        raise MetadataError(
            f"recovery tag {recovery_tag!r} must be a stable vX.Y.Z tag without suffix"
        )
    tag_version = f"{match.group(1)}.{match.group(2)}.{match.group(3)}"
    if tag_version != base:
        raise MetadataError(
            f"recovery tag {recovery_tag} does not match Cargo.toml version {base}"
        )
    commit = tag_commit(repo_root, recovery_tag)
    if commit is None:
        raise MetadataError(f"recovery tag {recovery_tag} does not exist in the repository")
    if commit != sha:
        raise MetadataError(
            f"recovery tag {recovery_tag} points to {commit}, not the checked-out commit {sha}"
        )
    return recovery_tag


def compute(
    mode: str,
    repo_root: Path,
    sha: str,
    recovery_tag: str | None = None,
) -> dict[str, str]:
    base = read_base_version(repo_root)
    tags = list_tags(repo_root)
    result = {
        "base_version": base,
        "deb_version": "",
        "release_tag": "",
        "notes_start_tag": "",
        "publish": "false",
        "source_sha": sha,
        "channel": mode,
    }

    if mode == "check":
        result["deb_version"] = f"{base}~dev.0-1"
        return result

    if mode == "development":
        # Idempotency: a rerun of a merge commit that already owns a tag must
        # reuse it instead of allocating the next development number.
        for tag in tags:
            match = DEV_RE.match(tag)
            if not match:
                continue
            if f"{match.group(1)}.{match.group(2)}.{match.group(3)}" != base:
                continue
            if tag_commit(repo_root, tag) != sha:
                continue
            number = int(match.group(4))
            result["release_tag"] = tag
            result["deb_version"] = f"{base}~dev.{number}-1"
            result["notes_start_tag"] = notes_start_for_development(tags, base, number)
            result["publish"] = "true"
            return result

        numbers = dev_numbers(tags, base)
        number = numbers[-1] + 1 if numbers else 1
        result["release_tag"] = f"v{base}-dev.{number}"
        result["deb_version"] = f"{base}~dev.{number}-1"
        result["notes_start_tag"] = notes_start_for_development(tags, base, number)
        result["publish"] = "true"
        return result

    if mode == "production":
        tag = validate_recovery(recovery_tag, base, repo_root, sha) if recovery_tag else f"v{base}"
        existing = tag_commit(repo_root, tag) if tag in tags else None
        if existing is not None and existing != sha:
            # Another commit already owns this public version. Do not publish
            # anything for a later, unrelated commit on main.
            result["release_tag"] = tag
            result["deb_version"] = f"{base}-1"
            result["notes_start_tag"] = previous_stable_tag(tags, base)
            result["publish"] = "false"
            return result
        result["release_tag"] = tag
        result["deb_version"] = f"{base}-1"
        result["notes_start_tag"] = previous_stable_tag(tags, base)
        result["publish"] = "true"
        return result

    raise MetadataError(f"unknown mode {mode!r}")


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mode", choices=("check", "development", "production"), required=True)
    parser.add_argument("--repo-root", type=Path, default=Path("."))
    parser.add_argument("--sha", help="Commit SHA to release (defaults to HEAD)")
    parser.add_argument("--recovery-tag", default="")
    return parser.parse_args(argv)


def main(argv: list[str]) -> int:
    args = parse_args(argv)
    repo_root = args.repo_root.resolve()
    sha = args.sha or run_git(["rev-parse", "HEAD"], repo_root)
    try:
        metadata = compute(args.mode, repo_root, sha, args.recovery_tag or None)
    except MetadataError as exc:
        print(f"::error::{exc}", file=sys.stderr)
        return 1
    for key, value in metadata.items():
        print(f"{key}={value}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
