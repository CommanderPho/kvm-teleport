---
name: DEV icon for local releases
overview: Wire `assets/icons/png/mousehop-DEV-512.png` into local macOS and Windows release packaging so Dev builds show the DEV-badged icon, while GitHub Release CI keeps the production SVG-derived (or unbadged) icon.
todos:
  - id: makeicns-png
    content: Extend scripts/makeicns.sh to build icon.icns from a PNG app-icon master
    status: completed
  - id: macos-dev-wire
    content: Pass mousehop-DEV-512.png from scripts/build-macos-release.sh
    status: completed
  - id: windows-ico
    content: Add assets/icons/ico/mousehop-DEV.ico (multi-size from the DEV PNG)
    status: completed
  - id: windows-embed
    content: Gate winres icon embed on MOUSEHOP_DEV_ICON; set it in build-windows-release.ps1
    status: completed
  - id: readme
    content: Note DEV vs production icon in README macOS and Windows local-build sections
    status: completed
isProject: false
---

# Use DEV icon for local/dev releases

**Scope (confirmed):** macOS + Windows local/dev release scripts. GitHub Release CI keeps the production path.

## Context

- Production master: [`assets/icons/png/mousehop-512.png`](assets/icons/png/mousehop-512.png) (and SVG → icns via [`scripts/makeicns.sh`](scripts/makeicns.sh)).
- DEV master: [`assets/icons/png/mousehop-DEV-512.png`](assets/icons/png/mousehop-DEV-512.png) (same mark + red **DEV** ribbon).
- Local macOS build: [`scripts/build-macos-release.sh`](scripts/build-macos-release.sh) → `MousehopDev.app`.
- Local Windows build: [`scripts/build-windows-release.ps1`](scripts/build-windows-release.ps1) → staged `mousehop.exe` (currently no exe icon).
- CI [`.github/workflows/release.yml`](.github/workflows/release.yml) calls bare `makeicns.sh` / plain `cargo build --release` — leave those unbadged.
- Tray glyphs stay production (too small for a ribbon; shared with shipping builds).

## Approach

### 1. Teach `makeicns.sh` to accept a PNG app-icon master

Today the script only rasterizes an SVG tile to the Big Sur 824→1024 layout. Add a PNG path:

- If the first arg ends in `.png`, treat it as a finished rounded tile: scale into the iconset sizes and still emit `target/icon.icns` + menubar template from the tray SVG.
- Keep SVG behavior as the default so CI and README step-by-step docs stay valid.

### 2. Point local macOS release at the DEV PNG

In [`scripts/build-macos-release.sh`](scripts/build-macos-release.sh):

```sh
scripts/makeicns.sh ./assets/icons/png/mousehop-DEV-512.png
```

CI continues to call `scripts/makeicns.sh` with no args (SVG → production icon).

### 3. Windows: commit a DEV `.ico` and embed only for local builds

- Add [`assets/icons/ico/mousehop-DEV.ico`](assets/icons/ico/mousehop-DEV.ico): multi-size ICO (16/32/48/256) generated once from `mousehop-DEV-512.png` during implementation.
- In [`mousehop/build.rs`](mousehop/build.rs), after the existing `shadow-rs` setup, on Windows only: if `MOUSEHOP_DEV_ICON` is set, compile a `winresource`/`winres` resource that embeds that ICO. If unset, skip (CI and plain `cargo build` stay iconless as today).
- In [`scripts/build-windows-release.ps1`](scripts/build-windows-release.ps1), set `$env:MOUSEHOP_DEV_ICON = "1"` before `cargo build -p mousehop --release` so the staged exe shows the DEV badge in Explorer/taskbar.

Do not change the Windows CI job to set this env var.

### 4. Docs

- README macOS local-build blurb: local builds use the DEV-badged icon; tagged releases use production.
- README Windows local-build / release-script blurb: same note for `build-windows-release.ps1`.

## Out of scope

- Changing GitHub Release / Flatpak / Linux desktop SVG icons.
- Badging tray / menu-bar glyphs.
- Renaming the bundle ID or `MousehopDev.app` path.
- Adding a production Windows `.ico` for CI (follow-up if desired).
