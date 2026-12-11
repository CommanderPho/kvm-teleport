---
name: Host return lag fix
overview: Fix ~600ms Windows host grab on edge-return from Mac by releasing local hooks before peer Leave cleanup, and restore missing teleport FX by wiring Windows display layout + Begin cursor into the FX path.
todos:
  - id: reorder-release
    content: "Reorder release_capture / release_capture_handover: local capture.release first, then notify_peer_of_leave"
    status: pending
  - id: accept-release-only-leave
    content: Honor LEAVE_RELEASE_ONLY even when active_handover_serial is set
    status: pending
  - id: windows-display-layout
    content: Implement Windows display_layout from enumerate_displays for FX/warp helpers
    status: pending
  - id: windows-begin-cursor
    content: Populate Begin cursor from entry_point in Windows check_client_activation
    status: pending
  - id: enter-fx-fallback
    content: Share resolve_exit_fx last-resort geometry in play_enter_fx_at_position
    status: pending
  - id: fx-warn-logs
    content: Warn on Windows FX PostThreadMessageW / start_anim failures
    status: pending
  - id: verify-win-mac
    content: "Manual verify: snappy edge return + visible FX; release-bind still clears Mac mods"
    status: pending
isProject: false
---

# Fix Windows host-return lag and missing teleport FX

## Confirmed setup

- Host: Windows (this machine) with physical mouse/keyboard
- Guest: Mac receiving input
- Return: always mouse across edge back to host
- Symptom: input stays grabbed ~600ms; no FX visible (want FX back)

## Root causes

### A. Grab lag (input still eaten)

While `ACTIVE_CLIENT` is set, Windows LL hooks swallow all input ([`input-capture/src/windows/event_thread.rs`](input-capture/src/windows/event_thread.rs) ~520–541). Edge return cannot fire a local EnterOnly `Begin` during an active grab (~427), so reclaim waits for Mac `Leave` and/or wall-press `AutoRelease`.

Both reclaim helpers await peer cleanup **before** dropping hooks:

```2221:2225:mousehop/src/capture.rs
    async fn release_capture(...) {
        ...
        self.notify_peer_of_leave().await;  // DTLS key-ups + Leave
        let result = capture.release().await; // only then ACTIVE_CLIENT.clear
```

`notify_peer_of_leave` sequentially sends key-ups, mods-zero, and Leave over DTLS. That blocks host reclaim for hundreds of ms — matching the felt ~600ms.

Secondary amplifier: unscoped `ProtoEvent::Leave(...)` is ignored while `active_handover_serial` is set ([`mousehop/src/capture.rs`](mousehop/src/capture.rs) ~1493–1497), so a Mac release-only Leave can be dropped until wall-press / matching `HandoverLeave` arrives.

### B. Missing FX on Windows

1. `WindowsInputCapture` does not implement `display_bounds` / `display_layout` → trait default returns `None`.
2. `play_enter_fx_at_position` early-returns when layout is `None` ([`mousehop/src/capture.rs`](mousehop/src/capture.rs) ~2254–2256) → **no enter flash on reclaim**.
3. Windows `Begin` always sends `cursor: None` ([`input-capture/src/windows/event_thread.rs`](input-capture/src/windows/event_thread.rs) ~492–498) → exit FX falls back to portal `(0,0)` when layout/routes are missing → pulse off-screen / invisible.

Display enumeration already exists (`enumerate_displays` in the same file ~778–819) but is never exposed to the capture trait.

```mermaid
sequenceDiagram
    participant WinHooks
    participant CaptureTask
    participant MacPeer
    participant FxThread

    Note over WinHooks: ACTIVE_CLIENT set, input swallowed
    MacPeer->>CaptureTask: Leave / wall AutoRelease
    Note over CaptureTask: TODAY: await notify_peer first
    CaptureTask->>MacPeer: key-ups + Leave
    CaptureTask->>WinHooks: release ACTIVE_CLIENT
    CaptureTask->>FxThread: enter FX often skipped no layout

    Note over CaptureTask: FIX: release hooks first
```

## Implementation

### 1. Release local grab before peer notify (lag fix)

In [`mousehop/src/capture.rs`](mousehop/src/capture.rs):

- Change `release_capture` and `release_capture_handover` to call `capture.release()` / `release_no_host_warp()` **first**, then `notify_peer_of_leave().await`.
- Keep key-up + Leave semantics unchanged (still flush what the peer saw); only reorder so Windows hooks clear immediately.
- Fire enter FX after successful local release (same as today), still before or after notify — FX must not wait on DTLS.
- Preserve `clear_failed_session` behavior (no notify when there is no live peer).

Rationale: stuck-modifier cleanup on the Mac remains important, but must not gate host input responsiveness. Peer already has a 1s+ watchdog if Leave is lost.

### 2. Do not ignore release-only Leave during transactional handover

In the `ProtoEvent::Leave(mode)` arm that currently only logs "ignoring unscoped Leave during transactional handover":

- If `mode == LEAVE_RELEASE_ONLY` and this handle/session still owns capture, treat it like the non-handover path and call `release_capture` (local release first per step 1).
- Leave other unscoped Leave modes ignored during transactional handover so CursorPos races stay safe.

### 3. Restore Windows teleport FX

**Layout for FX + warp helpers**

- Expose display topology from the Windows capture backend: implement `display_layout()` (and/or `display_bounds` + multi-rect layout) on `WindowsInputCapture`, reusing `enumerate_displays` / `DISPLAYS` thread-local data in [`input-capture/src/windows/event_thread.rs`](input-capture/src/windows/event_thread.rs) + [`display_util.rs`](input-capture/src/windows/display_util.rs).
- Prefer a snapshot readable from the async capture task without blocking the hook thread (e.g. `Arc<Mutex<Vec<RECT>>>` or a generation-cached copy updated when displays are re-enumerated).

**Begin cursor for exit FX**

- In `check_client_activation`, populate `CaptureEvent::Begin { cursor: Some((entry_point.x, entry_point.y)), ... }` from the clamped entry point already computed (~478–481). Add `normalized_cursor` once layout is available if cheap; otherwise leave `None`.

**Enter FX resilience**

- Refactor `play_enter_fx_at_position` to share `resolve_exit_fx`'s last-resort portal window when layout is missing, so enter FX still paints even if layout query fails.

**Observability**

- Promote silent `PostThreadMessageW` / `start_anim` failures in [`mousehop-fx/src/windows.rs`](mousehop-fx/src/windows.rs) from ignored/`debug` to `warn` once, so a broken overlay thread is visible in logs.

### 4. Verify on this Windows host

- Edge-return Win→Mac→Win: host mouse responds immediately after crossing back (no ~600ms dead zone).
- Exit pulse on outbound cross + enter pulse on reclaim visible on the correct edge.
- Release-bind still releases Mac modifiers (no stuck Ctrl/Cmd on Mac).
- `RUST_LOG=mousehop=info,mousehop_fx=info`: look for `releasing capture: peer returned`, `[release-warp]`, and no `teleport FX: ... failed` / NoopFx warns.
- Optional A/B: `MOUSEHOP_NO_TELEPORT_FX=1` still has snappy reclaim (proves lag fix is independent of FX).

## Out of scope

- Changing wall-press default threshold or 150ms deferral (only matters if user enabled threshold > 0).
- Implementing host cursor warp on Windows `release(warp_target)` (still ignored today) — separate follow-up if reclaim lands at the wrong pixel.
- MSI packaging / redeploy automation beyond rebuilding the Windows binary for local test.