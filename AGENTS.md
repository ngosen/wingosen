# wingosen — agent notes

Delta on top of the workspace `AGENTS.md`.

## Commands

- Tests (Linux): `cargo test -p wingosen-typing -p ngosen-tray -p ngosen-update -p ngosen-settings`
- Windows DLL: `tools/build/build.sh x64`; test package: `tools/package.sh`
- `wingosen-tsf` only compiles for Windows targets; `cargo check` on Linux skips it.

## Boundaries

- The typing core is `ngosen-bamboo` from ngosen/ngosen, pinned by commit in
  `crates/wingosen-typing/Cargo.toml` and shared with Ngó Sen on Linux and Android. Core changes go
  there, not into a copy here.
- `crates/wingosen-typing` holds every decision that does not need Windows; keep it testable on Linux.
- `crates/wingosen-tsf` runs inside other people's processes: every COM entry point goes through
  `guard()` (no panic may unwind into the host), state goes through `Sta` (apartment thread only).

## Tripwires

- Each build gets a new DLL file name: a DLL loaded in a running app cannot be overwritten.
- Never log typed keys. The log records events, not text.
- The profile must keep the US substitute layout, or the number row types ă â ê ô.
- PowerShell 5 reads installer scripts as ANSI: keep them ASCII (`tools/package.sh` checks).

## Branches

Same layout as ngosen/ngosen:

- `main` holds what was released; release tags (`v*`) sit on it.
- `next` holds features; feature PRs target it.
- `patch` holds fixes for the current release; fix PRs target it.
- After a release, merge `main` back into `next` and `patch` through PRs.

## Commits

Conventional Commits, English. End the message with `Assisted-by: AI` when AI drafted it.
