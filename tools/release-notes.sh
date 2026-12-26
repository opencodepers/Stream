#!/usr/bin/env bash
# Print the GitHub release body for a version: the archives actually present in
# an assets directory, download instructions, and the matching CHANGELOG.md
# section.
#
# Usage: tools/release-notes.sh <version> <assets-dir>
set -euo pipefail

version="${1:?usage: $0 <version> <assets-dir>}"
assets="${2:?usage: $0 <version> <assets-dir>}"
repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

case "$version" in
  *[!0-9A-Za-z._-]* | "")
    echo "invalid version: $version" >&2
    exit 2
    ;;
esac
if [ ! -d "$assets" ]; then
  echo "no such assets directory: $assets" >&2
  exit 1
fi

notes="$(
  awk -v version="$version" '
    index($0, "## [" version "]") == 1 { printing = 1; next }
    printing && index($0, "## [") == 1 { exit }
    printing { print }
  ' "$repo_root/CHANGELOG.md"
)"

if [ -z "$notes" ]; then
  echo "no CHANGELOG.md section for $version" >&2
  exit 1
fi

rows=""
seen=""
has_windows=0
has_macos=0

add_archive() {
  local archive="$1"
  [ -f "$archive" ] || return 0
  local file platform label run
  file="$(basename "$archive")"
  platform="${file#Stream-$version-}"
  platform="${platform%.zip}"
  platform="${platform%.tar.gz}"
  case "$seen" in
    *"|$platform|"*) return 0 ;;
  esac
  seen="$seen|$platform|"
  case "$platform" in
    windows-*) has_windows=1 ;;
    macos-*) has_macos=1 ;;
  esac
  case "$platform" in
    windows-*) label="Windows 10/11 (x64)" ;;
    linux-*) label="Linux (x64)" ;;
    macos-arm64*) label="macOS (Apple silicon)" ;;
    macos-x64*) label="macOS (Intel)" ;;
    macos-*) label="macOS" ;;
    *) label="$platform" ;;
  esac
  case "$file" in
    *.tar.gz) run="\`tar -xzf\` the archive, then run \`./Stream\`" ;;
    *.zip)
      case "$platform" in
        windows-*) run="Unzip and launch \`Stream.exe\`" ;;
        *) run="Unzip the archive, then run \`./Stream\`" ;;
      esac
      ;;
    *) run="See the archive" ;;
  esac
  rows="$rows| $label | \`$file\` | $run |
"
}

# Windows ships a zip; the Unix builds prefer the tarball. Anything left is a
# fallback so an unusual archive still appears.
for archive in "$assets"/Stream-"$version"-windows-*.zip "$assets"/Stream-"$version"-*.tar.gz; do
  add_archive "$archive"
done
for archive in "$assets"/Stream-"$version"-*.zip; do
  add_archive "$archive"
done

standalone_exe=0
if [ -f "$assets/Stream-$version-windows-x64.exe" ]; then
  standalone_exe=1
  rows="$rows| Windows 10/11 (x64), single exe | \`Stream-$version-windows-x64.exe\` | Download and launch \`Stream.exe\` |
"
fi

if [ -z "$rows" ]; then
  echo "no Stream-$version-* archives in $assets" >&2
  exit 1
fi

sources=""
for archive in "$assets"/stream-"$version"-source.zip "$assets"/stream-"$version"-source.tar.gz; do
  [ -f "$archive" ] || continue
  source_name="$(basename "$archive")"
  if [ -z "$sources" ]; then
    sources="\`$source_name\`"
  else
    sources="$sources and \`$source_name\`"
  fi
done

cat <<EOF
**Stream $version**

Stream is a native SOP workspace for procedural 3D, built with Rust, egui and
wgpu. This is a pre-1.0 release; see the Status section of the README for the
current limits.

Build it in your browser: <https://opencodepers.github.io/Stream/>

### Downloads

| Platform | Archive | Run |
| --- | --- | --- |
$rows
Each binary archive includes \`SHA256SUMS.txt\`, the bundled font license at
\`assets/Pretendard-OFL.txt\`, and the README with its images. The combined
checksum list for every release asset is attached as \`SHA256SUMS.txt\`.
EOF

if [ "$standalone_exe" = 1 ]; then
  printf '\nThe Windows `Stream.exe` is also attached on its own as `Stream-%s-windows-x64.exe`\nbeside the source zip.\n' "$version"
fi

if [ -n "$sources" ]; then
  printf '\nThe tagged source is attached as %s.\n' "$sources"
fi

if [ -f "$assets/SHA256SUMS.txt" ]; then
  printf '\n### Checksums\n\n```\n'
  cat "$assets/SHA256SUMS.txt"
  printf '```\n'
fi

printf '\n'
if [ "$has_windows" = 1 ]; then
  printf 'The Windows binary is not code-signed, so SmartScreen may ask you to confirm the\nfirst launch.\n\n'
fi
if [ "$has_macos" = 1 ]; then
  printf 'The macOS binary is not signed. If Gatekeeper blocks it, run\n`xattr -d com.apple.quarantine ./Stream` after extracting, or build from source.\n\n'
fi
printf '### Changes\n'

printf '%s\n' "$notes"
