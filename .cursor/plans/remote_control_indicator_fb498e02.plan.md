---
name: Remote control indicator
overview: Add a Windows-only, daemon-owned centered click-through overlay that appears while outbound capture is active and names the remote peer, then hides when control returns to the host.
todos:
  - id: indicator-module
    content: Add Windows RemoteControlIndicator (layered centered click-through HWND + UI thread) and no-op stub for other OS
    status: completed
  - id: wire-capture
    content: Show/hide from CaptureTask on Default Begin active_client set and leave/clear paths; hostname via MousehopConnection accessor
    status: completed
  - id: docs-verify
    content: README note + manual Windows→Mac cross/return verification checklist
    status: completed
isProject: false
---

# Windows remote-control host indicator

## Goal

On a **Windows host**, while the cursor/keyboard is forwarded to an outgoing peer, show a **large centered non-blocking panel** on the host desktop naming that remote. Hide it as soon as control returns to the host. No GTK/IPC work in this change; macOS/Linux hosts stay no-op.

## Why daemon-owned (not GTK)

Outbound focus lives in [`CaptureTask.active_client`](mousehop/src/capture.rs) and is never sent to the frontend today. On Windows the GUI is a separate process and is often tray-hidden, so a prefs-window toast would miss. Match the planned `mousehop-fx` approach: a daemon HWND that is topmost, click-through, and independent of the prefs window.

```mermaid
sequenceDiagram
    participant Capture as CaptureTask
    participant Ind as RemoteIndicator
    participant Peer as RemotePeer

    Capture->>Capture: Begin sets active_client
    Capture->>Ind: show(hostname)
    Note over Ind: centered click-through panel
    Capture->>Peer: Enter plus Inputs
    Capture->>Capture: notify_peer_of_leave clears active_client
    Capture->>Ind: hide()
```

## Approach

### 1. Indicator module (Windows)

Add [`mousehop/src/windows_remote_indicator.rs`](mousehop/src/windows_remote_indicator.rs) behind `cfg(windows)`, plus a tiny no-op stub used on other OSes so call sites stay unconditional.

API (shared surface):

- `RemoteControlIndicator::new() -> Self` — starts a dedicated UI thread with a message pump (same pattern as [`mousehop-gtk/src/windows_tray.rs`](mousehop-gtk/src/windows_tray.rs) / capture HWND usage).
- `show(&self, label: &str)` — post “show/update text” to that thread.
- `hide(&self)` — post hide.
- Drop / shutdown posts quit and joins the thread.

Windows window style (locked):

- `WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST`
- No taskbar entry, never activates, never receives mouse/keyboard (click-through) so edge-return and release-bind stay snappy.
- Sized as a **large centered card** on the **primary monitor** work area (approx 420×140–480×160 dip), not full-screen modal chrome.
- Content: short title (`Controlling remote`) + peer label (hostname). Semi-transparent dark panel via `UpdateLayeredWindow` / layered alpha; GDI text. Fail soft: if HWND creation fails, log once and become a no-op — never block capture.

Expand [`mousehop/Cargo.toml`](mousehop/Cargo.toml) `windows` crate features as needed (`Win32_UI_WindowsAndMessaging`, `Win32_Graphics_Gdi`, layered-window APIs).

### 2. Wire into capture enter/leave

Construct one `RemoteControlIndicator` when building `Capture` / `CaptureTask` in [`mousehop/src/capture.rs`](mousehop/src/capture.rs) (alongside existing task fields).

**Show** when outbound control becomes live — the same place `active_client` is set after an accepted `CaptureEvent::Begin` (~1991–2001). Resolve the label with `client_manager.get_hostname(handle)` via a thin accessor on [`MousehopConnection`](mousehop/src/connect.rs) (field is private today). Fallback if hostname empty: peer fingerprint short form if already in `peer_fingerprints`, else `"remote"`.

Skip `CaptureType::EnterOnly` registrations (those are return/handover edges, not “you are controlling this peer”).

**Hide** in every path that clears `active_client`, especially [`notify_peer_of_leave`](mousehop/src/capture.rs) (~2316+) and the session-clear helpers that set `active_client = None` without going through leave. Re-`show` with a new label if Begin switches from peer A to peer B without an intervening clear.

Do **not** add `FrontendEvent` / GTK changes in this PR; tray icon text is out of scope.

### 3. Docs

Short note in [`README.md`](README.md) under Windows / usage: while controlling a peer from a Windows host, a centered on-screen indicator names the remote; it disappears when the cursor returns (release bind / auto-release / edge return).

## Out of scope

- macOS / Linux host overlays (follow-up; stub stays silent).
- GTK prefs toggle, client-row “controlling” badge, or new IPC.
- Edge pulse / portal FX (`mousehop-fx` plan remains separate).
- Making the panel interactive (would steal or block input).

## Verification

- Manual Windows host → Mac: cross edge → centered panel shows Mac hostname; release bind / return → panel hides immediately; host mouse clicks pass through the panel region.
- Switch between two remotes (if available): label updates; hide only when fully back on host.
- Daemon without GUI / tray-hidden prefs: panel still appears.
- `cargo check -p mousehop` on Windows; non-Windows builds compile with the no-op stub.
