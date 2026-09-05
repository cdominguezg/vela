# Vela

A cross-platform IPTV player built with Tauri 2, Rust, and TypeScript.

## Status

This repository currently contains the desktop development scaffold and a welcome screen. Xtream Codes, M3U/M3U8 import, playback, EPG, movies, series, favorites, and watch progress are planned, not implemented.

## Prerequisites

- Node.js 22.19.0 (`nvm use`) and npm 10 or newer.
- Rust and Cargo through rustup. `rust-toolchain.toml` pins the toolchain and includes rustfmt and clippy.
- Native dependencies from the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/): Xcode Command Line Tools on macOS, C++ Build Tools and WebView2 on Windows, or the documented WebKitGTK and build packages on Linux.

## Development

```sh
npm ci
npm run tauri dev
```

`npm run dev` starts only the Vite frontend at http://localhost:1420. Native capabilities require the Tauri application.

## Validation and packaging

```sh
npm run build
npm run check
npm run test:rust
npm run tauri build
```

The build command checks TypeScript and bundles the frontend. The check command checks TypeScript, Rust formatting, and clippy warnings. Rust tests use Cargo; there are no application tests yet. Future TypeScript tests should use the Node.js test runner.

Tauri packages the application for the host platform. Windows and Linux builds need validation on their respective platforms. Mobile project generation, signing, installers, and distribution are separate setup steps.

## Continuous integration

GitHub Actions runs `.github/workflows/ci.yml` on every push and pull request, for changes anywhere in the repository. It can also be triggered manually.
The workflow installs the pinned Node.js and Rust versions, checks TypeScript, Rust formatting and Clippy, runs Rust tests, and builds the frontend and native application in release mode on Linux, macOS, and Windows. There are no application tests yet; the Rust test command currently discovers zero tests.
This workflow validates builds without creating installers or publishing releases.

## Structure

- `ui/`: frontend source, HTML entry point, TypeScript and Vite configuration. Build output lives in `ui/dist/`.
- `package.json`: shared development commands and frontend dependencies; run npm commands from the repository root.
- `native/src/`: Rust application entry points. Add domain logic independent of Tauri and keep future commands thin.
- `native/capabilities/`: native API permissions.
- `native/tauri.conf.json`: application, window, CSP, and packaging configuration.
- `AGENTS.md`: coding and collaboration instructions.
- `CLAUDE.md`: relative symbolic link to `AGENTS.md`.

The scaffold uses the [official vanilla TypeScript template](https://v2.tauri.app/start/create-project/) without a UI framework. Bundle icons are temporary template assets. The playback engine and codec support still need evaluation across platforms before implementing streaming.
