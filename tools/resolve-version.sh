#!/usr/bin/env bash
# Resolve and validate the version for a release.
#
# Usage: tools/resolve-version.sh [tag]
# Prints "<tag> <version>" on stdout. With no tag, uses the tag on HEAD (or
# $GITHUB_REF_NAME in Actions) and checks Cargo.toml and CHANGELOG.md.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

tag="${1:-}"
if [ -z "$tag" ]; then
  tag="$(git -C "$repo_root" describe --tags --exact-match 2>/dev/null || true)"
fi
if [ -z "$tag" ]; then
  tag="${GITHUB_REF_NAME:-}"
fi
if [ -z "$tag" ]; then
  echo "no tag given and HEAD is not tagged" >&2
  exit 1
fi

case "$tag" in
  v*) ;;
  *)
    echo "release tags must start with v: $tag" >&2
    exit 1
    ;;
esac

version="${tag#v}"
case "$version" in
  *[!0-9A-Za-z._-]* | "")
    echo "invalid version in tag: $tag" >&2
    exit 1
    ;;
esac

manifest_version="$(awk -F'"' '/^version = "/ { print $2; exit }' "$repo_root/Cargo.toml")"
if [ "$manifest_version" != "$version" ]; then
  echo "Cargo.toml is $manifest_version but the tag is $tag" >&2
  exit 1
fi

if ! grep -Fq "## [$version]" "$repo_root/CHANGELOG.md"; then
  echo "CHANGELOG.md has no section for $version" >&2
  exit 1
fi

# A checked-out tagged commit must be this tag, not another release.
if head_tag="$(git -C "$repo_root" describe --tags --exact-match 2>/dev/null)"; then
  if [ "$head_tag" != "$tag" ]; then
    echo "HEAD is tagged $head_tag, not $tag" >&2
    exit 1
  fi
fi

printf '%s %s\n' "$tag" "$version"
