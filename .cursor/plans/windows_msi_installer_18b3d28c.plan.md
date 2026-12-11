---
name: Windows MSI Installer
overview: Add a WiX-based MSI that installs the full staged Windows payload (exe + GTK DLLs + SVG loader) into Program Files with Start Menu entry and Add/Remove Programs, so Mousehop runs without opening the repo or relying on the gvsbuild PATH.
todos:
  - id: wix-authoring
    content: Add packaging/windows/Mousehop.wxs (UpgradeCode, Program Files, harvest stage, Start Menu)
    status: completed
  - id: package-script
    content: Add scripts/package-windows-msi.ps1 (WiX build from stage + Cargo version)
    status: completed
  - id: fix-install-ps1
    content: Rewrite scripts/install-windows.ps1 to build+run the MSI instead of exe-only copy
    status: completed
  - id: ci-msi
    content: Upload mousehop-windows-x86_64.msi from release.yml windows job
    status: completed
  - id: docs
    content: Update README Windows install + RELEASING.md for MSI
    status: completed
isProject: false
---

# Windows MSI installer

## Problem

Today’s daily path is broken for normal use:

- [`scripts/build-windows-release.ps1`](scripts/build-windows-release.ps1) correctly stages `mousehop.exe` **plus** GTK DLLs under `target/release/mousehop-windows/`.
- [`scripts/install-windows.ps1`](scripts/install-windows.ps1) only copies the **exe** to `%USERPROFILE%\bin` and expects GTK already on `PATH` from the gvsbuild tree — so without the project/dev stack, the install does not run.
- GitHub releases only ship `mousehop-windows-x86_64.zip` ([`.github/workflows/release.yml`](.github/workflows/release.yml)).

Runtime already supports a relocatable install: [`configure_windows_pixbuf_environment`](mousehop-gtk/src/lib.rs) rewrites `GDK_PIXBUF_MODULE_FILE` from the exe directory at startup, so Program Files is fine.

## Approach (defaults)

- **WiX Toolset v5** (`wix` CLI) — harvest the existing stage folder into an MSI (no hand-listing of dozens of DLLs).
- **Per-machine** install to `C:\Program Files\Mousehop\` (requires elevation; shows in Apps & Features).
- **Local script first**, also **upload MSI from CI** next to the zip.
- Keep the zip for now; MSI becomes the recommended Windows install path.

```mermaid
flowchart LR
  buildPs[build-windows-release.ps1] --> stage[mousehop-windows stage]
  stage --> msiPs[package-windows-msi.ps1]
  wxs[packaging/windows/Mousehop.wxs] --> msiPs
  msiPs --> msi[mousehop-x86_64.msi]
  msi --> install[Program Files Mousehop]
```

## Implementation

### 1. WiX authoring — `packaging/windows/`

Add:

- `Mousehop.wxs` — Product/Package, fixed **UpgradeCode** GUID, version from Cargo workspace (`0.19.0` today via bind variable), `INSTALLFOLDER` under Program Files, harvest of stage payload, Start Menu shortcut to `mousehop.exe`, ARP/uninstall metadata (Manufacturer `Mousehop`, URL from repo).
- `README` notes inside script headers (not a new doc file unless README install section needs updating — it does).

Harvest pattern (WiX v5): bind the stage dir and include `**` under `INSTALLFOLDER` so every DLL + `lib/gdk-pixbuf-…` tree is a component.

### 2. Packaging script — `scripts/package-windows-msi.ps1`

- Prereq: WiX v5 on PATH (`dotnet tool install --global wix` + UI extension, or documented winget/choco).
- Optionally call / require existing stage from `build-windows-release.ps1` (env `MOUSEHOP_WINDOWS_STAGE`).
- Read version from root [`Cargo.toml`](Cargo.toml) `[workspace.package] version`.
- Run `wix build` → `target/release/mousehop-x86_64.msi` (or next to stage).
- Fail clearly if `wix` missing.

### 3. Replace the broken local install path

Rewrite [`scripts/install-windows.ps1`](scripts/install-windows.ps1) to:

1. Ensure stage exists (or invoke build).
2. Build MSI via `package-windows-msi.ps1`.
3. `msiexec /i … /qn` (or interactive if flag) so daily “install” is a real MSI.

Remove the exe-only `%USERPROFILE%\bin` copy path (or keep behind `-LegacyExeOnly` only if you still want it for PATH/gvsbuild machines — default becomes MSI).

### 4. CI — [`.github/workflows/release.yml`](.github/workflows/release.yml) `windows-release-build`

After the existing stage/zip step:

- Install WiX v5 on the runner.
- Build `mousehop-windows-x86_64.msi` from the same stage (production icon: do **not** set `MOUSEHOP_DEV_ICON`; CI already builds without it).
- `gh release upload` the MSI alongside the zip.

### 5. Docs

Update Windows install bullets in [`README.md`](README.md):

- Prefer downloading / installing the `.msi`.
- Local: `build-windows-release.ps1` → `package-windows-msi.ps1` (or `install-windows.ps1`).
- Note WiX v5 prereq for packaging; end users only need the MSI.
- Mention zip still available as portable.

Brief note in [`RELEASING.md`](RELEASING.md) that Windows ships zip + MSI.

## Out of scope

- Code signing / Authenticode (SmartScreen will warn on unsigned MSI; same as today’s zip).
- MSIX / Store packaging.
- Changing GTK staging contents (already correct).

## Verify locally

1. `scripts/build-windows-release.ps1`
2. `scripts/package-windows-msi.ps1`
3. Install MSI → confirm Start Menu, `Program Files\Mousehop\mousehop.exe` launches without gtk-build on PATH, tray icon present, uninstall cleans up.