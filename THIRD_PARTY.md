# Third-party notices

Stream is MIT licensed. It includes the following third-party work.

## Lucide icons

The icon geometry in `src/lucide.rs` is generated from Lucide 0.469.0 by
`tools/gen_lucide.py`. Lucide is a community-run fork of Feather.

ISC License

Copyright (c) for portions of Lucide are held by Cole Bemis 2013-2022 as part of Feather
(MIT). All other copyright (c) for Lucide are held by Lucide Contributors 2022.

Permission to use, copy, modify, and/or distribute this software for any purpose with or
without fee is hereby granted, provided that the above copyright notice and this permission
notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS
SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL
THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY
DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF
CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE
OR PERFORMANCE OF THIS SOFTWARE.

Source: <https://lucide.dev/license>

## Pretendard

The application and documentation site use Pretendard. Pretendard is licensed under the
SIL Open Font License, Version 1.1.

- Application fonts and license: `assets/Pretendard-*.otf`, `assets/Pretendard-OFL.txt`
- Web variable font and license: `site/assets/fonts/PretendardVariable.woff2`,
  `site/assets/fonts/OFL.txt`
- Project: <https://github.com/orioncactus/pretendard>

The OFL permits bundling and redistribution of the font with this software. The font is
provided as-is, without warranty.

## CPython

The Windows release archives include the Python 3.12.10 embeddable distribution
from python.org so the embedded Python SOP and `hou` module work without a
system Python installation. CPython is licensed under the PSF License
Agreement; the distribution's `LICENSE.txt` travels beside `Stream.exe`, along
with `python3.dll`, `python312.dll`, `python312.zip`, `python312._pth` and its
supporting extension modules and DLLs.

## Rust dependencies

Stream links the Rust crates listed in `Cargo.lock`, including eframe, egui, egui_dock,
wgpu, glam, petgraph, serde, serde_json, noise and bytemuck. Those crates are distributed
under their respective MIT, Apache-2.0 and compatible licenses. Their license texts are
available from the crate sources and the projects' repositories; `cargo metadata` and
`cargo tree` can enumerate the exact versions used by a build.
