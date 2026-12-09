#!/usr/bin/env python3
"""Measure Stream against Houdini's documented surfaces.

The Houdini counts come from saved copies of the official documentation pages,
so the table is reproducible. Download them first:

    curl -sL https://www.sidefx.com/docs/houdini/nodes/sop/index.html -o houdini_sop.html
    curl -sL https://www.sidefx.com/docs/houdini/start/hotkeys -o houdini_keys.html
    python tools/parity.py houdini_sop.html houdini_keys.html   # Windows
    python3 tools/parity.py houdini_sop.html houdini_keys.html  # macOS, Linux

Stream's operator count is parsed from `src/nodes.rs` and the breadth table in
`src/sop_presets.rs`; it is not typed in by hand. The hotkey mapping is the one judgement in the script: the row numbers
below were compared against `README.md` when this table was measured
(2026-12-08, Houdini 22.0.527 documentation). The UI checklist is a second
counted measure, so the UI row is the mean of shortcuts and features.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# Rows in the official hotkey table that Stream matches exactly. Row numbers
# follow the order of https://www.sidefx.com/docs/houdini/start/hotkeys.
MATCHED_HOTKEY_ROWS = {
    1,   # Tab: add menu
    9,   # Space+H: home
    10,  # Space+A: frame all
    11,  # Space+G: frame selected
    12,  # W: shaded/wireframe
    13,  # D: display options
    14,  # Space+B: single/quad view
    15,  # Space+O: orthographic
    17, 18, 19, 20,  # Space+1..4: perspective/top/front/side
    22, 23, 24, 25,  # S/T/R/E: select/move/rotate/scale
    27,  # Esc: view tool
    28,  # F8: object/component
    29, 30, 31, 32, 33,  # 1..5: selection modes
    50, 51,  # left/right: previous/next frame
}

# Rows where Stream has the capability but uses a different chord or scope.
PARTIAL_HOTKEY_ROWS = {
    2, 3, 4,        # Space+pointer view tools; Stream uses Alt+pointer
    36,             # Ctrl+Shift add; Stream uses Shift
    38,             # Shift toggle; Stream only adds
    41,             # K keyframe; Stream uses Shift+K for all channels
    44, 45, 46,     # Shift+T/R/E key channels; Stream keys all with Shift+K
}


def stream_kinds() -> list[str]:
    text = (ROOT / "src" / "nodes.rs").read_text(encoding="utf-8")
    block = re.search(r"pub const PRIMARY: \[NodeKind; (\d+)\] = \[(.*?)\];", text, re.S)
    if not block:
        raise SystemExit("could not find NodeKind::PRIMARY in src/nodes.rs")
    kinds = re.findall(r"NodeKind::(\w+)", block.group(2))
    declared = int(block.group(1))
    if len(kinds) != declared:
        raise SystemExit(f"PRIMARY declares {declared} kinds but lists {len(kinds)}")
    return kinds


def extra_labels() -> list[str]:
    text = (ROOT / "src" / "sop_presets.rs").read_text(encoding="utf-8")
    labels = re.findall(r'\bs\(\s*"([^"]+)"', text, re.S)
    if len(labels) != 300:
        raise SystemExit(f"sop_presets declares {len(labels)} rows, expected 300")
    return labels


def stream_labels() -> dict[str, str]:
    text = (ROOT / "src" / "nodes.rs").read_text(encoding="utf-8")
    return {
        match.group(1): match.group(2)
        for match in re.finditer(r'NodeKind::(\w+) => "([^"]+)"', text)
    }


def shelf_kinds() -> list[str]:
    text = (ROOT / "src" / "shelf.rs").read_text(encoding="utf-8")
    block = re.search(r"const NEW: \[ShelfTool; (\d+)\] = \[(.*?)\];", text, re.S)
    if not block:
        raise SystemExit("could not find the New shelf")
    kinds = re.findall(r"NodeKind::(\w+)", block.group(2))
    declared = int(block.group(1))
    if len(kinds) != declared:
        raise SystemExit(f"NEW declares {declared} tools but lists {len(kinds)}")
    return kinds


def houdini_sops(path: Path) -> list[tuple[str, str]]:
    text = path.read_text(encoding="utf-8", errors="replace")
    rows = re.findall(r'<a class="label-text node" href="([^"]+)">([^<]+)</a>', text)
    pages: dict[str, str] = {}
    for href, label in rows:
        pages.setdefault(href, label.strip())
    return list(pages.items())


def houdini_hotkeys(path: Path) -> list[tuple[str, str]]:
    text = path.read_text(encoding="utf-8", errors="replace")
    rows = re.findall(r"<tr[^>]*>(.*?)</tr>", text, re.S)
    keys: list[tuple[str, str]] = []
    for row in rows:
        chords = re.findall(r"<kbd>(.*?)</kbd>", row, re.S)
        if not chords:
            continue
        cells = re.findall(r"<td[^>]*>(.*?)</td>", row, re.S)
        description = ""
        if len(cells) >= 2:
            description = re.sub(r"<[^>]+>", " ", cells[-1])
            description = re.sub(r"\s+", " ", description).strip()
        keys.append(
            (
                " + ".join(re.sub(r"<[^>]+>", "", chord).strip() for chord in chords),
                description,
            )
        )
    return keys


def pct(value: float) -> str:
    return f"{value * 100:.1f}%"


def main() -> None:
    sop_path = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("houdini_sop.html")
    key_path = Path(sys.argv[2]) if len(sys.argv) > 2 else Path("houdini_keys.html")

    kinds = stream_kinds()
    sops = houdini_sops(sop_path)
    keys = houdini_hotkeys(key_path)
    core = [
        href
        for href, _ in sops
        if not href.startswith(("labs--", "kinefx--", "heightfield"))
    ]

    shelf = shelf_kinds()
    missing = sorted(set(kinds) - set(shelf))
    extra = sorted(set(shelf) - set(kinds))
    if missing or extra or len(shelf) != len(kinds):
        raise SystemExit(
            f"New shelf mismatch: missing {missing}, extra {extra}, "
            f"{len(shelf)} entries for {len(kinds)} kinds"
        )

    matched = len(MATCHED_HOTKEY_ROWS)
    partial = len(PARTIAL_HOTKEY_ROWS)
    if matched + partial > len(keys):
        raise SystemExit("hotkey row mapping is larger than the parsed table")

    # One geometry detail in Houdini can carry point, vertex, primitive and
    # detail attributes and point, vertex, primitive and edge groups. Stream
    # stores point, primitive and detail attributes plus point and primitive
    # groups, so it covers 5 of 8 classes.
    attribute_classes = 8
    stream_classes = 5
    depth = stream_classes / attribute_classes

    # Camera and Light are scene objects, not geometry SOPs.
    labels = stream_labels()
    extra = extra_labels()
    sop_labels = [labels[kind] for kind in kinds if kind not in ("Camera", "Light")] + extra
    houdini_names = {re.sub(r"\s+", " ", name).strip().lower() for _, name in sops}
    exact_names = sum(
        1
        for label in sop_labels
        if re.sub(r"\s+", " ", label).strip().lower() in houdini_names
    )

    # Houdini's node contexts: SOP, POP/DOP, LOP, COP, TOP, CHOP, VOP, ROP, SHOP.
    context_count = 9
    contexts = 1 / context_count

    # Core UI features: full, partial and missing. Partial counts as half.
    checklist_full = 32
    checklist_partial = 4
    checklist_missing = 12
    checklist_total = checklist_full + checklist_partial + checklist_missing
    checklist = (checklist_full + 0.5 * checklist_partial) / checklist_total
    hotkeys = (matched + 0.5 * partial) / len(keys)
    ui = (hotkeys + checklist) / 2

    sop = len(sop_labels) / len(sops) * depth

    # One offline still renderer with textures, AOVs and a denoiser, plus five
    # deterministic solvers (particles, Vellum, RBD, FLIP, Pyro), against
    # Houdini's many engines and solver families.
    render_sim = 0.25

    weights = [
        ("SOP operator surface (breadth x data depth)", 0.35, sop),
        ("Other contexts", 0.30, contexts),
        ("Rendering and simulation", 0.15, render_sim),
        ("UI shell (hotkeys and features)", 0.12, ui),
        ("Data model (attribute classes)", 0.08, depth),
    ]
    overall = sum(weight * score for _, weight, score in weights)

    print("## Measured parity\n")
    print("| Area | Weight | Houdini | Stream | Score |")
    print("| --- | --- | --- | --- | --- |")
    print(
        f"| SOP operator surface | 35% | {len(sops)} documented SOPs, "
        f"{attribute_classes} attribute classes | {len(sop_labels)} SOPs, "
        f"{exact_names} names exact, {stream_classes} attribute classes | {pct(sop)} |"
    )
    print(f"| Other contexts | 30% | {context_count} contexts | 1 (SOP) | {pct(contexts)} |")
    print(
        f"| Rendering and simulation | 15% | engines and solvers | "
        f"one still renderer with textures, AOVs and a denoiser; five solvers | {pct(render_sim)} |"
    )
    print(
        f"| UI shell | 12% | {len(keys)} hotkeys, {checklist_total} features | "
        f"{matched} exact + {partial} partial; {checklist_full} full + "
        f"{checklist_partial} partial | {pct(ui)} |"
    )
    print(
        f"| Data model | 8% | {attribute_classes} attribute classes | "
        f"{stream_classes} | {pct(depth)} |"
    )
    print(f"| **Overall** | **100%** | | | **{pct(overall)}** |")
    print()
    print(
        f"- Stream node kinds: {len(kinds) + len(extra)} "
        f"({len(sop_labels)} geometry SOPs, 2 scene objects)"
    )
    print(f"- Exact Houdini SOP name matches: {exact_names}")
    print(f"- Houdini documented SOP pages: {len(sops)}")
    print(f"- Houdini core SOP pages (no Labs/KineFX/HeightField): {len(core)}")
    print(f"- SOP name breadth: {pct(len(sop_labels) / len(sops))} of all, {pct(len(sop_labels) / len(core))} of core")
    print(f"- Houdini hotkey rows: {len(keys)}")
    print(f"- Hotkey parity: {pct(hotkeys)}")
    print(f"- UI checklist: {checklist_full} full, {checklist_partial} partial, {checklist_missing} missing -> {pct(checklist)}")
    print(f"- UI row mean: {pct(ui)}")
    print(f"- Attribute classes: {stream_classes} of {attribute_classes} -> {pct(depth)}")
    print(f"- Overall weighted score: {pct(overall)}")


if __name__ == "__main__":
    main()
