#!/usr/bin/env bash
# Package one Stream build as a release archive.
#
# Usage: tools/package-release.sh <binary> <version> <platform> [output-dir] [python-runtime-dir]
#   binary    path to the built executable (Cargo names it `stream`)
#   version   release version without the leading v, for example 0.1.0
#   platform  archive label, for example windows-x64
#   output    directory for the archives (default: dist)
#   python-runtime-dir  unpacked Python 3.12 embeddable runtime required for
#                       windows-x64 (or set STREAM_WINDOWS_PYTHON_RUNTIME)
set -euo pipefail

if [ "$#" -lt 3 ]; then
  echo "usage: $0 <binary> <version> <platform> [output-dir] [python-runtime-dir]" >&2
  exit 2
fi

binary="$1"
version="$2"
platform="$3"
output="${4:-dist}"
python_runtime="${5:-${STREAM_WINDOWS_PYTHON_RUNTIME:-}}"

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

# Stream embeds CPython through PyO3, so a Windows package must carry the
# runtime beside Stream.exe. python312._pth makes CPython look for the standard
# library in python312.zip and extension modules in the package directory.
if [ "$platform" = "windows-x64" ]; then
  if [ -z "$python_runtime" ] || [ ! -d "$python_runtime" ]; then
    echo "error: windows-x64 packages need the Python 3.12 embeddable runtime" >&2
    echo "       pass its directory or set STREAM_WINDOWS_PYTHON_RUNTIME" >&2
    echo "       (run tools/fetch-windows-python.sh <dir> to download it)" >&2
    exit 2
  fi
  for required in python3.dll python312.dll python312.zip python312._pth LICENSE.txt; do
    if [ ! -f "$python_runtime/$required" ]; then
      echo "error: Python runtime in $python_runtime is missing $required" >&2
      exit 1
    fi
  done
  cp -R "$python_runtime"/. "$staging/$name/"
fi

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
