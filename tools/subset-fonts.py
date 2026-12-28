#!/usr/bin/env python3
"""Shrink the bundled fonts to the glyphs the editor UI uses.

The browser build embeds every font with `include_bytes!`, so full CJK/Latin
font files added megabytes to the wasm. This script keeps printable ASCII and
Latin-1, plus every non-ASCII character found in the source strings, demo
scenes and tests. Run it from the repo root with the full upstream font files in place
(Source Sans 3 from its OFL release, Inter-Tabular made by
`tools/tabular-inter.py` from Inter 4.1, JetBrains Mono from its OFL
release) and Python `fonttools` installed:

    python3 tools/subset-fonts.py
"""

from pathlib import Path
import subprocess
import sys

FONTS = [
    "assets/fonts/SourceSans3-Regular.ttf",
    "assets/fonts/SourceSans3-Medium.ttf",
    "assets/fonts/SourceSans3-Semibold.ttf",
    "assets/fonts/Inter-Tabular-Regular.ttf",
    "assets/fonts/Inter-Tabular-Medium.ttf",
    "assets/fonts/Inter-Tabular-SemiBold.ttf",
    "assets/fonts/JetBrainsMono-Regular.ttf",
    "assets/Pretendard-Regular.otf",
    "assets/Pretendard-Medium.otf",
    "assets/Pretendard-SemiBold.otf",
    "assets/Pretendard-Bold.otf",
]

SOURCES = ["src", "assets/demos", "tests", "index.html"]


def used_codepoints() -> list[int]:
    points = set(range(0x20, 0x7F)) | set(range(0xA0, 0x100))
    for source in SOURCES:
        path = Path(source)
        files = [path] if path.is_file() else list(path.rglob("*"))
        for file in files:
            if not file.is_file():
                continue
            try:
                text = file.read_text(encoding="utf-8")
            except (UnicodeDecodeError, OSError):
                continue
            points.update(
                ord(ch) for ch in text if ord(ch) > 0x7E and ch not in "\r\n\t"
            )
    return sorted(points)


def main() -> int:
    points = used_codepoints()
    unicodes = ",".join(f"U+{point:04X}" for point in points)
    for font in FONTS:
        path = Path(font)
        if not path.exists():
            print(f"missing {font}", file=sys.stderr)
            return 1
        command = [
            sys.executable,
            "-m",
            "fontTools.subset",
            str(path),
            f"--unicodes={unicodes}",
            "--layout-features=kern",
            f"--output-file={path}",
        ]
        subprocess.run(command, check=True)
        print(f"{font}: {path.stat().st_size} bytes")
    print(f"{len(points)} codepoints kept")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
