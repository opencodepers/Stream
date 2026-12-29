#!/usr/bin/env bash
# Resolve and validate the release version from a tag.
# Thin entry point kept at scripts/resolve-version.sh; the checks live in
# tools/resolve-version.sh (Cargo.toml version and matching CHANGELOG section).
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
exec "$repo_root/tools/resolve-version.sh" "$@"
