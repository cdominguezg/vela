# libmpv and its dependencies

Vela plays media through libmpv. The macOS application bundles a prebuilt
libmpv and its dependencies as dynamic libraries in `Contents/Frameworks`.

The libraries come from [media-kit/libmpv-darwin-build](https://github.com/media-kit/libmpv-darwin-build)
release `v0.7.3`, flavor `video-full`. That build recipe pins the exact upstream
source of every library listed below; the corresponding source code is
available from the tag
[v0.7.3](https://github.com/media-kit/libmpv-darwin-build/tree/v0.7.3) and the
upstream projects.

The libraries are not the unmodified upstream versions. The build recipe applies
the changes in its [`patches`](https://github.com/media-kit/libmpv-darwin-build/tree/v0.7.3/patches)
directory, and Vela removes unused library search paths and signs the files again
(`scripts/fetch-libmpv.sh`).

## Licenses

| Library | License | Text |
| --- | --- | --- |
| mpv 0.36.0 (built with `-Dgpl=false`) | LGPL-2.1-or-later | `mpv-Copyright.txt` |
| FFmpeg 6.0 (built with `--enable-version3`, without `--enable-gpl` or `--enable-nonfree`) | LGPL-3.0-or-later | `FFmpeg-LICENSE.md`, `LGPL-3.0.txt` |
| FriBidi 1.0.13 | LGPL-2.1-or-later | `FriBidi-COPYING.txt` |
| uchardet 0.0.8 | MPL-1.1, GPL-2.0-or-later or LGPL-2.1-or-later | `uchardet-COPYING.txt` |
| Mbed TLS 3.4.1 | Apache-2.0 | `MbedTLS-LICENSE.txt` |
| dav1d 1.2.1 | BSD-2-Clause | `dav1d-COPYING.txt` |
| libass 0.17.1 | ISC | `libass-COPYING.txt` |
| FreeType 2.13.2 | FreeType License (FTL) | `FreeType-FTL.txt` |
| HarfBuzz 8.1.1 | MIT ("Old MIT") | `HarfBuzz-COPYING.txt` |
| libxml2 2.11.5 | MIT | `libxml2-Copyright.txt` |
| libpng 1.6.40 | libpng License v2 | `libpng-LICENSE.txt` |

Libraries offered under the LGPL version 2.1 or later are used under version 3.
The GNU Lesser General Public License version 3 is in `LGPL-3.0.txt`. It
supplements the GNU General Public License version 3, which is in `GPL-3.0.txt`.

Portions of this software are copyright © 2023 The FreeType Project
(www.freetype.org). All rights reserved.

## Replacing the libraries

The LGPL-licensed libraries are dynamically linked. You may replace any of the
files in `Vela.app/Contents/Frameworks` with a modified, ABI-compatible build;
re-sign the application afterwards with `codesign --force --deep --sign -
Vela.app`.
