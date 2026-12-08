---
name: Teleport edge animation
overview: Add a daemon-owned soft edge-segment pulse plus portal flash on host exit and a reciprocal enter flash on the remote after warp, with native topmost overlays for Windows, macOS, and Linux layer-shell.
todos:
  - id: fx-crate
    content: "Add mousehop-fx crate: EdgeSegment/Portal/Phase API, timing constants, no-op fallback, geometry helpers + unit tests"
    status: completed
  - id: fx-windows
    content: Windows layered click-through HWND overlay with pulse + portal animation
    status: completed
  - id: fx-macos
    content: macOS borderless non-activating overlay with pulse + portal animation
    status: completed
  - id: fx-linux
    content: Linux visual-only layer-shell Overlay surfaces (independent of capture barriers)
    status: completed
  - id: wire-capture
    content: Resolve ArmedRoute/legacy segment on Begin in capture.rs; play Exit (incl. return/EnterOnly path)
    status: completed
  - id: wire-emulation
    content: After warp on Enter/HandoverEnter/HandoverEnterSpatial, play Enter; share Arc<TeleportFx> from service
    status: completed
  - id: docs
    content: Document teleport FX and Linux layer-shell requirement in README/DOC
    status: completed
isProject: false
---

# Teleport edge-crossing animation (Win / macOS / Linux)

## Goal

When the cursor teleports across a crossing zone:

1. **Host (exit):** soft pulse along the **active route interval** on the exit edge, plus a brief portal flash at the exit point.
2. **Remote (enter):** reciprocal pulse + portal at the landing edge/point, starting as soon as the cursor warps in.

Same visual language both ways (outbound and return). No protocol change — each side animates from events it already has.

## Architecture

```mermaid
sequenceDiagram
    participant HostCapture
    participant HostFx
    participant Wire
    participant RemoteEmu
    participant RemoteFx

    HostCapture->>HostFx: play_exit(segment, portal)
    Note over HostFx: pulse ~280ms + flash ~140ms
    HostCapture->>Wire: HandoverEnter / Enter
    Wire->>RemoteEmu: enter + warp
    RemoteEmu->>RemoteFx: play_enter(segment, portal)
    Note over RemoteFx: same timings, enter easing
```

- New workspace crate **`mousehop-fx`**: shared `TeleportFx` API + platform backends. Daemon-only (not GTK) so CLI/daemon and tray-hidden sessions still show FX.
- Wire from [`mousehop/src/capture.rs`](mousehop/src/capture.rs) on accepted `CaptureEvent::Begin`, and from [`mousehop/src/emulation.rs`](mousehop/src/emulation.rs) right after successful warp on `Enter` / `HandoverEnter` / `HandoverEnterSpatial`.
- Return path: same hooks (`EnterOnly` Begin on the guest → exit FX; host reclaim after Leave → enter FX).

### Shared API (crate surface)

```rust
pub struct EdgeSegment {
    pub edge: DisplayEdge, // Left/Right/Top/Bottom
    pub start: i32,        // cross-axis inclusive
    pub end: i32,          // cross-axis exclusive
    pub coordinate: i32,   // on-axis edge pixel
}

pub struct PortalPoint { pub x: i32, pub y: i32 }

pub enum Phase { Exit, Enter }

pub trait TeleportFx: Send {
    fn play(&self, phase: Phase, segment: EdgeSegment, portal: PortalPoint);
}
```

Platform `create()` returns a no-op impl if overlays fail (log once); never block capture/emulation.

### Timing / look (locked)

| Element | Duration | Behavior |
|---------|----------|----------|
| Edge pulse | ~280 ms | Soft translucent strip (~10–14 px thick) along `start..end`; ease in/out alpha |
| Portal flash | ~140 ms | Brighter radial/soft blot at exit or landing point; peaks early, fades |
| Enter easing | same | Pulse radiates from portal along the segment (reciprocal of exit) |

Color: cool accent (~workspace-editor blue `rgba(0.15, 0.45, 0.85, …)`), exit slightly brighter at the portal. Overlays are click-through / no-activate / no taskbar.

## Segment resolution

**Host exit** (in capture task when Begin is accepted):

- Prefer armed spatial route: match `cursor` + `outbound` against [`input-capture/src/spatial.rs`](input-capture/src/spatial.rs) `current_armed_routes()` / `crossed_armed_route` geometry → `EdgeSegment` = that `ArmedRoute`.
- Fallback (legacy whole-edge / no armed routes): full virtual-screen or barrier edge for `Position`, portal from `cursor` or edge midpoint.

**Remote enter:**

- Spatial (`HandoverEnterSpatial`): portal = `(local_x, local_y)`; segment = short interval centered on the cross-axis landing on the nearest `dst_edge` (from warp outcome / edge proximity), ~120–200 px or full known route interval if workspace snapshot is available locally.
- Atomic (`HandoverEnter` + `cross_fraction`): portal along opposite `pos` edge at fraction; segment = full edge or a centered window around the portal.
- Legacy `Enter` + `CursorPos`: same as fraction path.

Do **not** widen capture barriers; FX windows are visual-only and separate from input hit targets.

## Platform backends

### Windows

- Topmost layered HWND: `WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`, sized to segment + portal padding.
- Animate via `UpdateLayeredWindow` / timer on a small dedicated UI thread (pattern adjacent to existing HWND usage in [`input-capture/src/windows/event_thread.rs`](input-capture/src/windows/event_thread.rs) and [`mousehop-gtk/src/windows_tray.rs`](mousehop-gtk/src/windows_tray.rs)).
- Virtual-screen coords for multi-monitor segments.

### macOS

- Borderless, non-activating `NSWindow` (or AppKit panel) at a high window level, `ignoresMouseEvents = true`.
- Draw pulse/portal with Core Animation / Core Graphics; dismiss after duration.

### Linux (layer-shell)

- **Visual-only** `zwlr_layer_shell_v1` Overlay surfaces (empty input region), separate from capture’s 1px barriers in [`input-capture/src/layer_shell.rs`](input-capture/src/layer_shell.rs).
- Width/height ~10–14 px on the on-axis; length = route interval; SHM ARGB animation similar to the existing `draw` path.
- Works whenever the compositor exposes layer-shell — including when **capture** is libei. If layer-shell is unavailable (typical stock GNOME), FX is a logged no-op (document in README).

## Integration points

1. Root [`Cargo.toml`](Cargo.toml): add `mousehop-fx` member; [`mousehop/Cargo.toml`](mousehop/Cargo.toml) depends on it.
2. [`mousehop/src/capture.rs`](mousehop/src/capture.rs) — after Begin is accepted / before or alongside sending Enter (~1749–1940): resolve segment → `fx.play(Exit, …)`. Skip EnterOnly until release path needs guest-side exit (same call when EnterOnly Begin triggers Leave).
3. [`mousehop/src/emulation.rs`](mousehop/src/emulation.rs) — after `warp_cursor_*` succeeds for Enter / HandoverEnter / HandoverEnterSpatial (~722, ~894, ~1258): `fx.play(Enter, …)`.
4. Construct one `TeleportFx` handle in the daemon service and share with capture + emulation tasks (Arc).
5. Docs: short note in [`README.md`](README.md) / [`DOC.md`](DOC.md) — visual feedback on cross; Linux requires layer-shell for FX.

## Out of scope

- GTK preferences toggle / CSS (follow-up).
- Protocol-timed sync of host/remote clocks.
- Cursor trail or interpolating the real OS pointer.
- X11 / dummy backends.
- Changing barrier thickness or capture hit testing.

## Verification

- Unit tests in `mousehop-fx` for segment geometry helpers (interval → screen rect, portal clamp).
- Manual: Windows dual-machine cross on a partial spatial route — host shows interval pulse (not full edge) + portal; remote shows reciprocal enter flash at landing.
- Manual: legacy Position-only peer — full-edge pulse still acceptable.
- Manual: Linux wlroots with layer-shell; confirm libei+layer-shell still flashes; GNOME without layer-shell stays silent without breaking handoff.
- Confirm overlays never steal focus or block clicks (`WS_EX_TRANSPARENT` / empty input region / `ignoresMouseEvents`).
