# Mousehop Agent Instructions

## Overview

Mousehop is an open-source Software KVM sharing mouse/keyboard input across local networks. The Rust workspace combines a GTK frontend, CLI/daemon mode, and multi-OS capture/emulation backends for Linux, Windows, and macOS.

## Core principles

- **Scope discipline.** Only implement what was requested; describe follow-up work instead of absorbing it.
- **Clarify OS behavior.** Ask when requirements touch OS-specific capture/emulation (they differ significantly).
- **Docs stay current.** Update [README.md](README.md) or [DOC.md](DOC.md) when touching public APIs or platform support.
- **Rust idioms.** Use `Result`/`Option`, `thiserror` for errors, descriptive logs, and concise comments for non-obvious invariants.

## Terminology

- **Client:** A remote machine that can receive or send input events. Each client is either _active_ (receiving events) or _inactive_ (can send events back). This mutual exclusion prevents feedback loops.
- **Backend:** OS-specific implementation for capture or emulation (e.g., libei, layer-shell, wlroots, X11, Windows, macOS).
- **Handle:** A per-client identifier used to route events and track state (pressed keys, position).

## Architecture

**Pipeline:** `input-capture` → `mousehop-ipc` → `input-emulation`

- **input-capture:** Reads OS events into a `Stream<CaptureEvent>`. Backends tried in priority order (libei → layer-shell → X11 → fallback). Tracks `pressed_keys` to avoid stuck modifiers. `position_map` queues events when multiple clients share a screen edge.
- **input-emulation:** Replays events via the `Emulation` trait (`consume`, `create`, `destroy`, `terminate`). Maintains `pressed_keys` and releases them on disconnect.
- **mousehop-ipc / mousehop-proto:** Protocol glue and serialization. Events are UDP; connection requests are TCP on the same port. Version bumps required when serialization changes.
- **input-event:** Shared scancode enums and abstract event types—extend here, don't duplicate translations.

## Feature & cfg discipline

- Feature flags live in root `Cargo.toml`. Gate OS-specific modules with tight cfgs (e.g., `cfg(all(unix, feature = "layer_shell", not(target_os = "macos")))`).
- Prefer module-level gating over per-function cfgs to avoid empty stubs.
- New backends: add feature in `Cargo.toml`, create gated module, log backend selection.

## Async patterns

- Tokio runtime with `futures` streams and `async_trait`. Model new flows as streams or async methods.
- Avoid blocking; use `spawn_blocking` if needed. Prefer existing single-threaded stream handling.
- `InputCapture` implements `Stream` and manually pumps backends—don't short-circuit this logic.

## Commands

```sh
cargo build --workspace                                    # full build
cargo build -p <crate>                                     # single crate
cargo test --workspace                                     # all tests
cargo fmt && cargo clippy --workspace --all-targets --all-features  # lint
RUST_LOG=mousehop=debug cargo run                         # debug logging
```

Run from repo root—no `cd` in scripts.

## Testing

- Unit tests for utilities; integration tests for protocol behavior.
- OS-specific backends: test via GTK/CLI on target OS or document manual verification.
- Dummy backend exercises pipeline without real dependencies.
- Verify `terminate()` releases keys on unexpected disconnect.

## Workflow

1. Clarify ambiguous requirements, especially OS-specific behavior.
2. Implement minimal change; flag follow-up work.
3. Add proportional tests; run `cargo test` on affected crates.
4. Run `cargo fmt` and `cargo clippy --workspace --all-targets --all-features`.

## Learned User Preferences

- Primary day-to-day setup is a Windows host with a physical mouse/keyboard controlling a remote Mac; prioritize that path for capture, return-to-host, scroll, and packaging work.
- Prefer a real Windows install path (MSI / installed exe) over requiring the repo open to run the app.
- Keep host-return / edge-crossing snappy; regressions that add noticeable lag when control returns to the Windows host are high priority.
- VS Code Action Buttons belong in the repo `*.code-workspace`, never in the user's global settings.
- Workspace Run/Deploy actions should launch `mousehop` in the background, leave the process running after the terminal closes, and keep logs visible enough to diagnose crashes and connection failures.
- Surface connection/dial status in the GUI client row (e.g. connecting/unreachable) so failures are obvious without opening the log.
- Clipboard sync should be one local per-outgoing-client gate (send and accept together); do not put clipboard preference on authorized/incoming peers or let the remote decide what lands on this host's clipboard.

## Learned Workspace Facts

- Windows packaging flows live under `scripts/` (`build-windows-release.ps1`, install helpers); release/install docs belong in README when those paths change.
- Local/dev Windows releases should use the DEV icon at `assets/icons/png/mousehop-DEV-512.png`.
- Outgoing clients use Setup Layout / Shared Layout instead of the legacy per-client Position (e.g. "Right") placement UI; Shared Layout edits should persist on Apply and sync to the peer workspace.
- Per-client keymap alterations are a supported product direction (generalized remaps; keep `command_as_ctrl` as an example/migration path).
- Windows → macOS scroll direction with a regular mouse has been a recurring cross-platform bug area and needs explicit verification after input-path changes.
