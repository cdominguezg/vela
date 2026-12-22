# libmpv and its dependencies

Vela plays media through libmpv. The macOS application bundles a prebuilt
libmpv and its dependencies as dynamic libraries in `Contents/Frameworks`.

The libraries come from [media-kit/libmpv-darwin-build](https://github.com/media-kit/libmpv-darwin-build)
release `v0.7.3`, flavor `video-full`. That build recipe pins the exact upstream
source of every library listed below; the corresponding source code is
available from the tag
[v0.7.3](https://github.com/media-kit/libmpv-darwin-build/tree/v0.7.3) and the
upstream projects.

## Licenses

| Library | License |
| --- | --- |
| mpv 0.36.0 (built with `-Dgpl=false`) | LGPL-2.1-or-later |
| FFmpeg 6.0 (built with `--enable-version3`, without `--enable-gpl` or `--enable-nonfree`) | LGPL-3.0-or-later |
| FriBidi | LGPL-2.1-or-later |
| uchardet | MPL-1.1, GPL-2.0-or-later or LGPL-2.1-or-later |
| Mbed TLS | Apache-2.0 |
| dav1d | BSD-2-Clause |
| libass | ISC |
| FreeType | FreeType License (FTL) |
| HarfBuzz | MIT |
| libxml2 | MIT |
| libpng | libpng License v2 |

The GNU Lesser General Public License version 3 is in `LGPL-3.0.txt`. It
supplements the GNU General Public License version 3, which is in
`GPL-3.0.txt`.

## Replacing the libraries

The LGPL-licensed libraries are dynamically linked. You may replace any of the
files in `Vela.app/Contents/Frameworks` with a modified, ABI-compatible build;
re-sign the application afterwards with `codesign --force --deep --sign -
Vela.app`.
