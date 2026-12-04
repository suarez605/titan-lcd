#!/usr/bin/env bash
# Create or repair a GitHub release and upload the given assets.
#
# Idempotent: an existing release for the tag is reused, the tag target is
# verified and only missing assets are uploaded. Existing assets are never
# overwritten, and existing tags are never moved.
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

release_id_for_tag() {
  gh api --paginate "repos/${GH_REPO}/releases" \
    --jq ".[] | select(.tag_name==\"${TAG}\") | .id" | head -1
}

# Verify the tag, if it already exists, points at the commit being released.
# A mismatch means the pipeline is trying to republish a different build
# under a tag that is already taken; abort rather than move the tag.
if gh api "repos/${GH_REPO}/git/ref/tags/${TAG}" >/dev/null 2>&1; then
  target="$(gh api "repos/${GH_REPO}/commits/${TAG}" --jq .sha)"
  if [ "$target" != "$SHA" ]; then
    echo "::error::tag $TAG points at $target but this run built $SHA" >&2
    exit 1
  fi
fi

existing="$(release_id_for_tag || true)"
if [ -z "$existing" ]; then
  args=(release create "$TAG" --target "$SHA" --title "titan-lcd $TAG" --generate-notes)
  [ "${DRAFT:-0}" = 1 ] && args+=(--draft)
  [ "${PRERELEASE:-0}" = 1 ] && args+=(--prerelease)
  [ "${LATEST:-0}" = 1 ] && args+=(--latest)
  [ -n "${NOTES_START_TAG:-}" ] && args+=(--notes-start-tag "$NOTES_START_TAG")
  gh "${args[@]}"
  existing="$(release_id_for_tag)"
fi

if [ -z "$existing" ]; then
  echo "::error::release for $TAG not found after creation" >&2
  exit 1
fi

existing_assets="$(gh api "repos/${GH_REPO}/releases/${existing}" --jq '.assets[].name')"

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
  gh api "repos/${GH_REPO}/releases/${existing}/assets?name=${name}" \
    -X POST -H "Content-Type: application/octet-stream" --input "$file" >/dev/null
  echo "uploaded $name"
  uploaded=$((uploaded + 1))
done <<<"$FILES"

echo "release $TAG ready (id $existing), $uploaded asset(s) uploaded"
