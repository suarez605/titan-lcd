#!/usr/bin/env bash
# Create or repair a GitHub release and upload the given assets.
#
# Idempotent: an existing release for the tag is reused, the tag target is
# verified and only missing assets are uploaded. Existing assets are never
# overwritten, and existing tags are never moved.
#
# Notes
#
# * A draft release does not create its git tag on GitHub, so the tag is
#   created explicitly before the release. That keeps the release bound to a
#   real tag (instead of an `untagged-...` placeholder) and lets
#   release_metadata.py recognise a rerun of the same commit offline.
# * Release assets must be uploaded through the `gh release upload` command;
#   the `api.github.com` endpoint used by `gh api` cannot reach the
#   `uploads.github.com` asset endpoint.
#
# Required environment:
#   GH_REPO   owner/name repository
#   TAG       release tag (for example v0.1.0-dev.1)
#   SHA       commit SHA the release must point at
#   FILES     newline-separated list of files to upload
# Optional:
#   NOTES_START_TAG  tag to start generated notes from ("" for the first release)
#   DRAFT=1          create the release as a draft
#   PRERELEASE=1     mark the release as a prerelease
#   LATEST=1         mark the release as Latest
set -euo pipefail

: "${GH_REPO:?GH_REPO is required}"
: "${TAG:?TAG is required}"
: "${SHA:?SHA is required}"
: "${FILES:?FILES is required}"

tag_exists() {
  gh api "repos/${GH_REPO}/git/ref/tags/${TAG}" >/dev/null 2>&1
}

# Resolve a tag to its commit. Lightweight tags point straight at a commit,
# annotated tags point at a tag object that must be dereferenced.
tag_commit() {
  local type sha
  type="$(gh api "repos/${GH_REPO}/git/ref/tags/${TAG}" --jq '.object.type')"
  sha="$(gh api "repos/${GH_REPO}/git/ref/tags/${TAG}" --jq '.object.sha')"
  if [ "$type" = "tag" ]; then
    sha="$(gh api "repos/${GH_REPO}/git/tags/${sha}" --jq '.object.sha')"
  fi
  printf '%s\n' "$sha"
}

release_exists() {
  gh release view "$TAG" --repo "$GH_REPO" >/dev/null 2>&1
}

release_assets() {
  gh release view "$TAG" --repo "$GH_REPO" --json assets --jq '.assets[].name'
}

find_release_with_retry() {
  local attempt=0
  while [ "$attempt" -lt 5 ]; do
    if release_exists; then
      return 0
    fi
    attempt=$((attempt + 1))
    sleep 2
  done
  return 1
}

# 1. Verify an existing tag points at the commit being released. A mismatch
#    means the pipeline is trying to republish a different build under a tag
#    that is already taken; abort rather than move the tag.
if tag_exists; then
  target="$(tag_commit)"
  if [ "$target" != "$SHA" ]; then
    echo "::error::tag $TAG points at $target but this run built $SHA" >&2
    exit 1
  fi
else
  # 2. Create the tag explicitly so a draft release is bound to a real tag.
  echo "creating tag $TAG at $SHA"
  gh api -X POST "repos/${GH_REPO}/git/refs" \
    -f "ref=refs/tags/${TAG}" -f "sha=${SHA}" >/dev/null
fi

# 3. Create the release if it does not exist yet.
if ! find_release_with_retry; then
  args=(release create "$TAG" --repo "$GH_REPO" --target "$SHA" --title "titan-lcd $TAG" --generate-notes)
  [ "${DRAFT:-0}" = 1 ] && args+=(--draft)
  [ "${PRERELEASE:-0}" = 1 ] && args+=(--prerelease)
  [ "${LATEST:-0}" = 1 ] && args+=(--latest)
  [ -n "${NOTES_START_TAG:-}" ] && args+=(--notes-start-tag "$NOTES_START_TAG")
  gh "${args[@]}"
  if ! find_release_with_retry; then
    echo "::error::release for $TAG not found after creation" >&2
    exit 1
  fi
fi

# 4. Upload only the assets that are still missing.
existing_assets="$(release_assets)"

uploaded=0
while IFS= read -r file; do
  [ -z "$file" ] && continue
  if [ ! -f "$file" ]; then
    echo "::error::missing asset $file" >&2
    exit 1
  fi
  name="$(basename "$file")"
  if grep -qx "$name" <<<"$existing_assets"; then
    echo "asset $name already present; skipping"
    continue
  fi
  gh release upload "$TAG" --repo "$GH_REPO" "$file"
  echo "uploaded $name"
  uploaded=$((uploaded + 1))
done <<<"$FILES"

echo "release $TAG ready, $uploaded asset(s) uploaded"
