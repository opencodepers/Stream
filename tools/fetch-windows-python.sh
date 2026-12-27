#!/usr/bin/env bash
# Download and unpack the Python 3.12 embeddable runtime for Windows packages.
#
# Usage: tools/fetch-windows-python.sh <output-dir>
#
# The Windows package puts these files beside Stream.exe. python3.dll and
# python312.dll satisfy PyO3's ABI3 import, and python312._pth plus
# python312.zip give the embedded interpreter its isolated standard library.
set -euo pipefail

if [ "$#" -lt 1 ]; then
  echo "usage: $0 <output-dir>" >&2
  exit 2
fi

output="$1"
version="3.12.10"
url="https://www.python.org/ftp/python/${version}/python-${version}-embed-amd64.zip"
sha256="4acbed6dd1c744b0376e3b1cf57ce906f9dc9e95e68824584c8099a63025a3c3"

if [ -e "$output" ]; then
  rm -rf "$output"
fi
mkdir -p "$output"

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
archive="$tmp/python-embed.zip"

echo "fetching Python $version embeddable runtime"
if ! curl -sSL --fail -o "$archive" "$url"; then
  echo "error: could not download $url" >&2
  exit 1
fi

if command -v sha256sum >/dev/null 2>&1; then
  echo "$sha256  $archive" | sha256sum -c - >/dev/null
elif command -v shasum >/dev/null 2>&1; then
  echo "$sha256  $archive" | shasum -a 256 -c - >/dev/null
else
  echo "error: need sha256sum or shasum to verify the Python download" >&2
  exit 1
fi

extract() {
  if command -v unzip >/dev/null 2>&1; then
    unzip -q "$archive" -d "$output"
  elif command -v python3 >/dev/null 2>&1; then
    python3 -m zipfile -e "$archive" "$output"
  elif command -v python >/dev/null 2>&1; then
    python -m zipfile -e "$archive" "$output"
  elif command -v 7z >/dev/null 2>&1; then
    win_archive="$(cygpath -w "$archive" 2>/dev/null || printf '%s' "$archive")"
    win_output="$(cygpath -w "$output" 2>/dev/null || printf '%s' "$output")"
    7z x -y "-o$win_output" "$win_archive" >/dev/null
  elif command -v powershell.exe >/dev/null 2>&1; then
    win_archive="$(cygpath -w "$archive" 2>/dev/null || printf '%s' "$archive")"
    win_output="$(cygpath -w "$output" 2>/dev/null || printf '%s' "$output")"
    powershell.exe -NoProfile -NonInteractive -Command \
      "Expand-Archive -LiteralPath '$win_archive' -DestinationPath '$win_output' -Force"
  else
    echo "error: need unzip, 7z, PowerShell or Python to extract $archive" >&2
    exit 1
  fi
}
extract

for required in python3.dll python312.dll python312.zip python312._pth LICENSE.txt; do
  if [ ! -f "$output/$required" ]; then
    echo "error: the Python embeddable archive is missing $required" >&2
    exit 1
  fi
done

echo "Python $version runtime ready in $output"
