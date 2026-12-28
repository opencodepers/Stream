#!/usr/bin/env python3
"""Make Inter's tabular figures (`tnum`) the default digits.

egui shapes text without OpenType feature selection, so Inter's `tnum`
feature cannot be switched on at draw time. This script remaps the digit
codes U+0030..U+0039 in every cmap subtable to the glyphs the font's own
`tnum` single-substitution lookup selects (zero.tf .. nine.tf). Every digit
then has the same advance while the rest of the face is unchanged.

Usage, with upstream Inter 4.1 static TTFs and Python `fonttools` installed:

    python3 tools/tabular-inter.py Inter-Regular.ttf Inter-Tabular-Regular.ttf
"""

from pathlib import Path
import sys

from fontTools.ttLib import TTFont


def tnum_substitutions(font: TTFont) -> dict[str, str]:
    gsub = font["GSUB"].table
    subs: dict[str, str] = {}
    for record in gsub.FeatureList.FeatureRecord:
        if record.FeatureTag != "tnum":
            continue
        for index in record.Feature.LookupListIndex:
            for subtable in gsub.LookupList.Lookup[index].SubTable:
                mapping = getattr(subtable, "mapping", None)
                if mapping:
                    subs.update(mapping)
    return subs


def main() -> int:
    if len(sys.argv) != 3:
        print(__doc__, file=sys.stderr)
        return 2
    source, target = Path(sys.argv[1]), Path(sys.argv[2])
    font = TTFont(source)
    subs = tnum_substitutions(font)
    remapped = 0
    for table in font["cmap"].tables:
        for code in range(0x30, 0x3A):
            if code not in table.cmap:
                continue
            glyph = table.cmap[code]
            if glyph in subs:
                table.cmap[code] = subs[glyph]
                remapped += 1
    if remapped == 0:
        print(f"{source}: no tnum substitutions found", file=sys.stderr)
        return 1
    font.save(target)
    print(f"{target}: remapped {remapped} digit entries to tabular glyphs")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
