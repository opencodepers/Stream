#!/usr/bin/env bash
# Package one Stream build as a release archive.
#
# Usage: tools/package-release.sh <binary> <version> <platform> [output-dir]
#   binary    path to the built executable (Cargo names it `stream`)
#   version   release version without the leading v, for example 0.1.0
#   platform  archive label, for example windows-x64
#   output    directory for the archives (default: dist)
set -euo pipefail

if [ "$#" -lt 3 ]; then
  echo "usage: $0 <binary> <version> <platform> [output-dir]" >&2
  exit 2
fi

binary="$1"
version="$2"
platform="$3"
output="${4:-dist}"

case "$version" in
  *[!0-9A-Za-z._-]* | "")
    echo "invalid version: $version" >&2
    exit 2
    ;;
esac
case "$platform" in
  *[!0-9A-Za-z._-]* | "")
    echo "invalid platform: $platform" >&2
    exit 2
    ;;
esac
if [ ! -f "$binary" ]; then
  echo "no such binary: $binary" >&2
  exit 1
fi

# Cargo's target is lowercase; ship the product name users see in Explorer and
# in the taskbar.
case "$(basename "$binary")" in
  *.exe) shipped_name="Stream.exe" ;;
  *) shipped_name="Stream" ;;
esac

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
name="Stream-$version-$platform"
staging="$(mktemp -d)"
trap 'rm -rf "$staging"' EXIT

mkdir -p "$staging/$name/assets" \
  "$staging/$name/docs" \
  "$staging/$name/site/assets/img"

cp "$binary" "$staging/$name/$shipped_name"
cp "$repo_root/README.md" "$repo_root/LICENSE" "$repo_root/THIRD_PARTY.md" \
  "$repo_root/CHANGELOG.md" "$repo_root/CONTRIBUTING.md" "$repo_root/SECURITY.md" \
  "$staging/$name/"
cp "$repo_root/docs/RELEASING.md" "$staging/$name/docs/"
# The README shows the logo and screenshots; keep every referenced image
# resolvable in the extracted archive.
cp "$repo_root/assets/stream-icon.png" "$staging/$name/assets/"
cp "$repo_root/site/assets/img/"*.png "$staging/$name/site/assets/img/"
# The app embeds Pretendard, so the OFL text must travel with the binary.
cp "$repo_root/assets/Pretendard-OFL.txt" "$staging/$name/assets/"

(
  cd "$staging/$name"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$shipped_name" > SHA256SUMS.txt
  else
    shasum -a 256 "$shipped_name" > SHA256SUMS.txt
  fi
)

mkdir -p "$output"
output="$(cd "$output" && pwd)"

tar -czf "$output/$name.tar.gz" -C "$staging" "$name"

# Build the zip inside staging and move it, so native 7z on Windows is never
# handed an absolute POSIX path.
if command -v zip >/dev/null 2>&1; then
  (cd "$staging" && zip -qr "$name.zip" "$name")
elif command -v 7z >/dev/null 2>&1; then
  (cd "$staging" && 7z a -tzip "$name.zip" "$name" >/dev/null)
elif command -v powershell.exe >/dev/null 2>&1 && command -v cygpath >/dev/null 2>&1; then
  win_dir="$(cygpath -w "$staging/$name")"
  win_zip="$(cygpath -w "$staging/$name.zip")"
  powershell.exe -NoProfile -NonInteractive -Command \
    "Compress-Archive -LiteralPath '$win_dir' -DestinationPath '$win_zip' -Force"
else
  echo "warning: neither zip nor 7z is installed; wrote the tar.gz archive only" >&2
fi
if [ -f "$staging/$name.zip" ]; then
  mv "$staging/$name.zip" "$output/$name.zip"
fi

if [ ! -f "$output/$name.zip" ] && [ "$platform" = "windows-x64" ]; then
  echo "error: windows-x64 packages need a zip; install zip or 7z" >&2
  exit 1
fi

echo "packaged $name"
echo "  $output/$name.tar.gz"
if [ -f "$output/$name.zip" ]; then
  echo "  $output/$name.zip"
fi
