#!/usr/bin/env bash
# Verify the Windows archives contain the embedded Python runtime and run.
#
# Usage: tools/verify-windows-package.sh <zip> <tar.gz> [standalone.exe]
#
# On Windows the extracted Stream.exe is run with a PATH that has no Python
# installation and without PYTHONHOME/PYTHONPATH, using the tiny Python SOP
# smoke test in tools/windows-python-smoke.py. On other systems only the
# archive contents and checksums are checked.
set -euo pipefail

if [ "$#" -lt 2 ]; then
  echo "usage: $0 <zip> <tar.gz> [standalone.exe]" >&2
  exit 2
fi

zip_path="$1"
tar_path="$2"
standalone="${3:-}"
repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
smoke="$repo_root/tools/windows-python-smoke.py"

for archive in "$zip_path" "$tar_path"; do
  if [ ! -f "$archive" ]; then
    echo "error: no such archive: $archive" >&2
    exit 1
  fi
done

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

extract_zip() {
  local archive="$1" dest="$2"
  if command -v unzip >/dev/null 2>&1; then
    unzip -q "$archive" -d "$dest"
  elif command -v python3 >/dev/null 2>&1; then
    python3 -m zipfile -e "$archive" "$dest"
  elif command -v python >/dev/null 2>&1; then
    python -m zipfile -e "$archive" "$dest"
  elif command -v 7z >/dev/null 2>&1; then
    local win_archive win_dest
    win_archive="$(cygpath -w "$archive" 2>/dev/null || printf '%s' "$archive")"
    win_dest="$(cygpath -w "$dest" 2>/dev/null || printf '%s' "$dest")"
    7z x -y "-o$win_dest" "$win_archive" >/dev/null
  elif command -v powershell.exe >/dev/null 2>&1; then
    local win_archive win_dest
    win_archive="$(cygpath -w "$archive" 2>/dev/null || printf '%s' "$archive")"
    win_dest="$(cygpath -w "$dest" 2>/dev/null || printf '%s' "$dest")"
    powershell.exe -NoProfile -NonInteractive -Command \
      "Expand-Archive -LiteralPath '$win_archive' -DestinationPath '$win_dest' -Force"
  else
    echo "error: need unzip, 7z, PowerShell or Python to extract $archive" >&2
    exit 1
  fi
}

is_windows() {
  case "$(uname -s 2>/dev/null || true)" in
    MINGW* | MSYS* | CYGWIN* | Windows_NT*) return 0 ;;
    *) return 1 ;;
  esac
}

check_package() {
  local dir="$1" label="$2"
  if [ -z "$dir" ] || [ ! -d "$dir" ]; then
    echo "error: $label has no package folder" >&2
    exit 1
  fi
  local exe="$dir/Stream.exe"
  if [ ! -f "$exe" ]; then
    echo "error: $label is missing Stream.exe" >&2
    exit 1
  fi
  for required in python3.dll python312.dll python312.zip python312._pth LICENSE.txt README.md SHA256SUMS.txt; do
    if [ ! -f "$dir/$required" ]; then
      echo "error: $label is missing $required" >&2
      exit 1
    fi
  done
  if ! grep -q '^python312\.zip' "$dir/python312._pth" || ! grep -q '^\.' "$dir/python312._pth"; then
    echo "error: $label python312._pth does not list python312.zip and ." >&2
    exit 1
  fi
  if [ -s "$dir/SHA256SUMS.txt" ]; then
    (
      cd "$dir"
      if command -v sha256sum >/dev/null 2>&1; then
        sha256sum -c SHA256SUMS.txt >/dev/null
      elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 -c SHA256SUMS.txt >/dev/null
      fi
    )
  fi
  echo "$label: package files and checksums ok"

  if is_windows; then
    # Prove the package does not borrow the runner's Python installation.
    local out="$tmp/$label-smoke.txt"
    if ! env -u PYTHONHOME -u PYTHONPATH -u PYTHONSTARTUP -u PYTHONEXECUTABLE \
      -u STREAM_NO_PYTHON PATH="/c/Windows/System32:/c/Windows" \
      "$exe" --python-script "$smoke" >"$out" 2>&1; then
      echo "error: $label Stream.exe smoke test failed:" >&2
      cat "$out" >&2
      exit 1
    fi
    if ! grep -q "Python: 3.12" "$out" || ! grep -q "Python script ok:" "$out"; then
      echo "error: $label Stream.exe did not report the embedded Python 3.12 runtime:" >&2
      cat "$out" >&2
      exit 1
    fi
    echo "$label: clean-PATH Python SOP smoke test ok"
  else
    echo "$label: smoke test skipped on $(uname -s 2>/dev/null || echo this host)"
  fi
}

mkdir -p "$tmp/zip" "$tmp/tar"
extract_zip "$zip_path" "$tmp/zip"
tar -xzf "$tar_path" -C "$tmp/tar"

pkg_dir() {
  local parent="$1"
  find "$parent" -mindepth 1 -maxdepth 1 -type d | head -n 1
}
check_package "$(pkg_dir "$tmp/zip")" "zip"
check_package "$(pkg_dir "$tmp/tar")" "tar.gz"

if [ -n "$standalone" ] && [ "$standalone" != "-" ]; then
  if [ ! -f "$standalone" ]; then
    echo "error: no such standalone executable: $standalone" >&2
    exit 1
  fi
  if [ "$(head -c 2 "$standalone")" != "MZ" ]; then
    echo "error: $standalone is not a Windows executable" >&2
    exit 1
  fi
  echo "standalone: $standalone ($(wc -c <"$standalone" | tr -d ' ') bytes)"
fi

echo "Windows package verification passed"
