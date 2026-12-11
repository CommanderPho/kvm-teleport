---
name: macOS Deploy and Run
overview: Extend the existing Deploy and Run action button so on macOS it builds MousehopDev.app, installs it to ~/bin/, and launches it detached in the background—mirroring the Windows build → install → detach flow.
todos:
  - id: install-script
    content: Add scripts/install-macos.sh (rsync MousehopDev.app to ~/bin/, stop locking process)
    status: completed
  - id: workspace-task
    content: Retarget Deploy task + action button for current-platform macOS/Windows
    status: completed
  - id: readme
    content: Document macOS ~/bin install next to Windows install notes
    status: completed
isProject: false
---

# macOS Deploy and Run

## Approach

Reuse the same action-button entry and a single cross-platform task (same pattern as **Build** / **Launch** current-platform tasks). On macOS: build → install `MousehopDev.app` to `~/bin/` → `open` and exit. Keep the Windows PowerShell path unchanged.

## Changes

### 1. Add [`scripts/install-macos.sh`](scripts/install-macos.sh)

Mirror [`scripts/install-windows.ps1`](scripts/install-windows.ps1):

- Source: repo-root `MousehopDev.app` (output of [`scripts/build-macos-release.sh`](scripts/build-macos-release.sh))
- Dest: `$HOME/bin/MousehopDev.app`
- `mkdir -p "$HOME/bin"`
- Stop any process whose executable is `$HOME/bin/MousehopDev.app/Contents/MacOS/mousehop` before overwrite (path-scoped, like Windows)
- `rsync -a --delete` into the dest bundle (stable path for TCC, same as the build script’s sync into `MousehopDev.app`)
- Fail clearly if source `.app` is missing

### 2. Retarget the workspace Deploy task in [`kvm-teleport.code-workspace`](kvm-teleport.code-workspace)

- Rename label to **`Deploy and run mousehop (current platform)`**
- **`osx`**: run `scripts/build-macos-release.sh`, then `scripts/install-macos.sh`, then `open "$HOME/bin/MousehopDev.app"` and exit (no log tail—match Windows detach)
- **`windows`**: keep existing build → `install-windows.ps1` → `Process.Start` flow
- Default (non-Win/non-mac): keep the current “not supported” error
- Presentation stays close/shared like today’s Windows deploy (no dedicated log panel)

### 3. Update the action button

In `settings.actionButtons.commands` for **Deploy and Run Exe**:

- Point `args` at `Deploy and run mousehop (current platform)`
- Broaden tooltip to cover macOS (`~/bin/MousehopDev.app`) and Windows (`%USERPROFILE%\bin`)

### 4. Docs

Add a short macOS note next to the existing Windows install mention in [`README.md`](README.md) (local release → `scripts/install-macos.sh` → `~/bin/MousehopDev.app`).

## Flow

```mermaid
flowchart LR
  btn[Deploy and Run Exe]
  task[Deploy current platform]
  build[build-macos-release.sh]
  install[install-macos.sh]
  dest["~/bin/MousehopDev.app"]
  open[open and exit]
  btn --> task --> build --> install --> dest --> open
```

## Out of scope

- Changing **Run Exe** (still launches workspace `MousehopDev.app` with log tail)
- Linux deploy/install
- Start Menu / Dock / LaunchServices registration beyond `open` on the installed `.app`