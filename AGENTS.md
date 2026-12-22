# Agent instructions

Vela is an open-source project. Use English for all project communication, including assistant responses, documentation, issues, pull requests, and commit messages, as well as code, comments, identifiers, and UI text.

## Project

Vela is a cross-platform IPTV player built with Tauri 2, Rust, and TypeScript.
Use Rust for domain logic, provider integrations, persistence, and expensive processing.
Keep the TypeScript frontend in ui/ focused on presentation and user interaction.
Keep the Rust application and Tauri configuration in native/.
Organize future features by domain, such as playlists, playback, epg, and library. Extract shared Rust crates only when reuse or clear boundaries justify them.
Apply Domain Driven Design as features emerge: domain rules must not depend on Tauri or infrastructure. Keep Tauri commands thin. Avoid speculative abstractions and empty layers.
M3U and Xtream Codes Live TV sources, their synchronization and the Live TV browser exist. Playback uses libmpv and is in progress; EPG, movies and series are not implemented yet.

## Code style and structure

- Write concise, technical TypeScript and idiomatic Rust.
- Prefer iteration and modularization over duplication.
- Use descriptive variable names, including auxiliaries such as isLoaded and hasError.
- Favor named exports. Classes use PascalCase.
- Use TypeScript for frontend and Node.js code; prefer interfaces over types.
- Avoid enums in TypeScript; use objects or maps.
- Avoid any, unknown, type assertions, and non-null assertions unless necessary. Reuse existing type definitions.
- Use the function keyword for pure functions.
- Avoid unnecessary braces in simple TypeScript conditionals.
- Use rustfmt and clippy for Rust. Return explicit errors at external boundaries.
- Do not log provider credentials or include them in committed fixtures.
- Add Tauri permissions and CSP sources only when required by implemented features.

## Development and validation

- Install dependencies with npm ci. On macOS, run npm run fetch:libmpv once to vendor the pinned libmpv; on Linux, install the libmpv development package.
- Run the desktop app with npm run tauri dev; npm run dev starts only the frontend.
- Run npm run build, npm run check, npm run test:rust, and npm run test:ui before handing off relevant changes.
- Follow DESIGN_SYSTEM.md for every visual decision; add tokens only there.
- Use the Node.js test runner for TypeScript/Node tests and follow existing test conventions.
- Use assert.strictEqual or assert.deepStrictEqual instead of assert.equal or assert.deepEqual.
- Run frontend tests with npm run test:ui (Node test runner over ui/src/**/*.test.ts, type-stripped natively). Run a single spec with node --test <relative-test-path>. Frontend logic lives in DOM-free modules (controller, model, validation, format) so tests need no DOM environment.
- Use cargo test for Rust tests. Add meaningful tests as behavior is introduced.
- Consult official Node.js, Rust, and Tauri documentation when needed.

## Git workflow

When asked to open a new branch, run git checkout master, git fetch, and git pull first. Preserve any existing user changes.
Name branches <type>/<description>, using feat, fix, refactor, or chore and a concise kebab-case description. Include an issue reference when relevant.
NEVER create a commit unless the user explicitly requests it.

CLAUDE.md must remain a relative symbolic link to AGENTS.md.
