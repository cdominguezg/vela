# Vela

A cross-platform IPTV player built with Tauri 2, Rust, and TypeScript.

## Status

Vela manages M3U/M3U8 and Xtream Codes Live TV sources, keeps their channels in a local cache and lets you browse them. Live TV playback through libmpv is in progress and works on macOS only: double-click a channel or press Enter to play it, Command+F to search channels by name, F for fullscreen, M to mute and Escape to leave fullscreen. EPG, movies, series, favorites, and watch progress are planned, not implemented.

## Disclaimer

Vela is a media player. It does not provide, host, sell or link to any channels, playlists or subscriptions. You are responsible for having the right to access the content you add. Vela is not affiliated with Xtream Codes or any IPTV provider.

## Installation

Download the disk image for your Mac from the [releases page](https://github.com/cdominguezg/vela/releases): `aarch64` for Apple Silicon, `x64` for Intel. It requires macOS 11 or newer.

Vela is not notarized by Apple yet, so macOS blocks it the first time. Try to open it once, then go to **System Settings → Privacy & Security** and choose **Open Anyway**. Only do this with images from the releases page.

## Prerequisites

- Node.js 22.19.0 (`nvm use`) and npm 10 or newer.
- Rust and Cargo through rustup. `rust-toolchain.toml` pins the toolchain and includes rustfmt and clippy.
- Native dependencies from the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/): Xcode Command Line Tools on macOS, C++ Build Tools and WebView2 on Windows, or the documented WebKitGTK and build packages on Linux.
- libmpv for playback. On macOS, `npm run fetch:libmpv` downloads a pinned, checksum-verified prebuilt libmpv ([media-kit/libmpv-darwin-build](https://github.com/media-kit/libmpv-darwin-build), LGPL-3.0-or-later) into `native/vendor/libmpv`; no system mpv is needed. On Linux, install your distribution's libmpv development package (`libmpv-dev` on Debian and Ubuntu). Windows builds need a libmpv that is not provided yet, so they currently fail to link.

## Development

```sh
npm ci
npm run fetch:libmpv # macOS only, once per libmpv version
npm run tauri dev
```

`npm run dev` starts only the Vite frontend at http://localhost:1420. Native capabilities require the Tauri application.

## Validation and packaging

```sh
npm run build
npm run check
npm run test:rust
npm run test:ui
npm run tauri build
```

The build command checks TypeScript and bundles the frontend. The check command checks TypeScript, Rust formatting, and clippy warnings. Rust tests use Cargo and TypeScript tests use the Node.js test runner.

Tauri packages the application for the host platform. On macOS the bundle carries libmpv in `Contents/Frameworks`, its license notices in `Contents/Resources/licenses/libmpv` and Vela's own license in `Contents/Resources`. Debug builds and tests load libmpv from `native/vendor/libmpv`; an unbundled release binary and `cargo test --release` cannot find it, and `npm run tauri build -- --debug` would embed that local path, so only distribute release bundles. The license notices describe the macOS libraries but are currently copied into every platform's bundle. Windows and Linux builds need validation on their respective platforms. Mobile project generation, signing, installers, and distribution are separate setup steps.

## Credentials

Source addresses, usernames, passwords and channel stream URLs are encrypted in the local database. The key lives in the system's credential storage: the keychain on macOS and the Credential Manager on Windows. Linux is not supported yet, so sources cannot be saved there. If the key is deleted, the saved sources can no longer be read.

Development builds are not signed with a stable identity, so macOS may ask for permission to use the key again after rebuilding the application.

## Continuous integration

GitHub Actions runs `.github/workflows/ci.yml` only on pushes, for changes anywhere in the repository.
The workflow installs the pinned Node.js and Rust versions, checks TypeScript, Rust formatting and Clippy, builds the frontend, and runs the frontend and Rust tests on Ubuntu.
It does not build macOS or Windows applications, create installers or publish releases.

## Releases

[release-please](https://github.com/googleapis/release-please) keeps a pull request open with the next version and its changelog, built from the Conventional Commits on `master`. Merging it creates the tag and the GitHub release. Never change versions by hand: they live in `package.json`, `native/tauri.conf.json`, `native/Cargo.toml` and both lockfiles. Until 1.0.0, `fix` raises the patch version, and `feat` and breaking changes raise the minor one.

Once the release exists, GitHub Actions builds a disk image for Apple Silicon and another for Intel, checks them and attaches them to it. `npm run release:macos` builds the same image locally; it needs [cargo-about](https://github.com/EmbarkStudios/cargo-about) to collect the license notices.

## Structure

- `ui/`: frontend source, HTML entry point, TypeScript and Vite configuration. Build output lives in `ui/dist/`.
- `package.json`: shared development commands and frontend dependencies; run npm commands from the repository root.
- `native/src/`: Rust application entry points. Add domain logic independent of Tauri and keep future commands thin.
- `native/capabilities/`: native API permissions.
- `native/tauri.conf.json`: application, window, CSP, and packaging configuration.
- `AGENTS.md`: coding and collaboration instructions.
- `CLAUDE.md`: relative symbolic link to `AGENTS.md`.

The frontend started from the [official vanilla TypeScript template](https://v2.tauri.app/start/create-project/) without a UI framework. Bundle icons are temporary template assets.
