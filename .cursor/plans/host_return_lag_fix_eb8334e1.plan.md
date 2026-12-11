---
name: Host return lag fix
overview: Fix ~600ms Windows host grab on edge-return from Mac by releasing local hooks before peer Leave cleanup, and make teleport FX actually visible on both Windows and macOS (Mac FX currently never shows because AppKit runs off the real main thread in the daemon).
todos:
  - id: reorder-release
    content: "Reorder release_capture / release_capture_handover: local capture.release first, then notify_peer_of_leave"
    status: completed
  - id: accept-release-only-leave
    content: Honor LEAVE_RELEASE_ONLY even when active_handover_serial is set
    status: completed
  - id: windows-display-layout
    content: Implement Windows display_layout from enumerate_displays for FX/warp helpers
    status: completed
  - id: windows-begin-cursor
    content: Populate Begin cursor from entry_point in Windows check_client_activation
    status: completed
  - id: enter-fx-fallback
    content: Share resolve_exit_fx last-resort geometry in play_enter_fx_at_position (and emulation play_enter_fx)
    status: completed
  - id: macos-fx-main-thread
    content: "Fix macOS FX: park daemon main on AppKit/CFRunLoop, run tokio off-main, dispatch window create/animate to real main"
    status: completed
  - id: fx-warn-logs
    content: Warn on Win/Mac FX init and play/start failures (not silent debug/ignored)
    status: completed
  - id: verify-win-mac
    content: "Manual verify: snappy Win edge return; exit FX on Win + enter FX on Mac; Mac exit FX on return; release-bind still clears Mac mods"
    status: completed
isProject: false
---

# Fix Windows host-return lag and teleport FX (Win + Mac)

## Confirmed setup

- Host: Windows (this machine) with physical mouse/keyboard
- Guest: Mac receiving input
- Return: always mouse across edge back to host
- Symptoms:
  - Host input stays grabbed ~600ms on return
  - Teleport FX never visible on Windows **or** Mac (user has never seen them; still wants them)

## Root causes

### A. Grab lag (input still eaten on Windows host)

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

### B. Missing FX on Windows (host exit + reclaim enter)

1. `WindowsInputCapture` does not implement `display_bounds` / `display_layout` → trait default returns `None`.
2. `play_enter_fx_at_position` early-returns when layout is `None` ([`mousehop/src/capture.rs`](mousehop/src/capture.rs) ~2254–2256) → **no enter flash on reclaim**.
3. Windows `Begin` always sends `cursor: None` ([`input-capture/src/windows/event_thread.rs`](input-capture/src/windows/event_thread.rs) ~492–498) → exit FX falls back to portal `(0,0)` when layout/routes are missing → pulse off-screen / invisible.
4. Without Windows `display_layout`, host often skips `CursorPos` on first cross → Mac legacy enter-FX path ([`mousehop/src/emulation.rs`](mousehop/src/emulation.rs) ~1331–1361) may never fire; handover+warp paths still call `play_enter_fx`, but Mac overlay is broken (below).

Display enumeration already exists (`enumerate_displays` ~778–819) but is never exposed to the capture trait.

### C. Missing FX on macOS (guest enter + return exit) — structural

Teleport FX is daemon-owned ([`mousehop/src/service.rs`](mousehop/src/service.rs) creates `mousehop_fx::create()`). On Mac, GTK is a **parent** process; the **daemon child** does capture/emulation/FX and runs `runtime.block_on(...)` on the process main thread ([`mousehop/src/main.rs`](mousehop/src/main.rs)).

[`mousehop-fx/src/macos.rs`](mousehop-fx/src/macos.rs) then:

1. Spawns a **background** thread
2. Calls `unsafe { MainThreadMarker::new_unchecked() }` and creates `NSApplication` / `NSWindow` there
3. Animates with `thread::sleep` — **no AppKit/CFRunLoop pump**

AppKit requires the real process main thread. Off-main `NSWindow` + no run loop ⇒ overlays never appear. That matches “I’ve never even seen them” on Mac even when `play()` is invoked after warp.

`macos_power` already shows the right CFRunLoop pattern on a helper thread for IOKit, but NSWindow cannot use that escape hatch — FX must hop onto the real main thread.

```mermaid
sequenceDiagram
    participant WinHooks
    participant CaptureTask
    participant MacPeer
    participant MacFx

    Note over WinHooks: ACTIVE_CLIENT set, input swallowed
    MacPeer->>CaptureTask: Leave / wall AutoRelease
    Note over CaptureTask: TODAY: await notify_peer first
    CaptureTask->>MacPeer: key-ups + Leave
    CaptureTask->>WinHooks: release ACTIVE_CLIENT
    CaptureTask->>MacFx: enter FX skipped or AppKit off-main

    Note over CaptureTask: FIX: release hooks first
    Note over MacFx: FIX: real main AppKit + dispatch
```

## Implementation

### 1. Release local grab before peer notify (lag fix)

In [`mousehop/src/capture.rs`](mousehop/src/capture.rs):

- Change `release_capture` and `release_capture_handover` to call `capture.release()` / `release_no_host_warp()` **first**, then `notify_peer_of_leave().await`.
- Keep key-up + Leave semantics unchanged; only reorder so Windows hooks clear immediately.
- Fire enter FX after successful local release; FX must not wait on DTLS.
- Preserve `clear_failed_session` (no notify when there is no live peer).

### 2. Do not ignore release-only Leave during transactional handover

In the `ProtoEvent::Leave(mode)` arm that currently only logs "ignoring unscoped Leave during transactional handover":

- If `mode == LEAVE_RELEASE_ONLY` and this handle/session still owns capture, call `release_capture` (local release first per step 1).
- Leave other unscoped Leave modes ignored during transactional handover so CursorPos races stay safe.

### 3. Restore Windows teleport FX geometry

- Implement `display_layout()` on `WindowsInputCapture`, reusing `enumerate_displays` / `DISPLAYS` ([`input-capture/src/windows/event_thread.rs`](input-capture/src/windows/event_thread.rs)). Snapshot readable from the async capture task without blocking the hook thread.
- Populate `CaptureEvent::Begin { cursor: Some(entry_point), ... }` in `check_client_activation`.
- Refactor `play_enter_fx_at_position` (and `ListenTask::play_enter_fx`) to share `resolve_exit_fx`'s last-resort portal window when layout is missing.
- Promote silent `PostThreadMessageW` / `start_anim` failures in [`mousehop-fx/src/windows.rs`](mousehop-fx/src/windows.rs) to `warn`.

### 4. Fix macOS teleport FX (real main-thread AppKit)

Chosen approach (matches AGENTS.md “daemon-owned FX”):

1. **macOS daemon bootstrap** ([`mousehop/src/main.rs`](mousehop/src/main.rs) `Command::Daemon` / `run_async` path):
   - On macOS only: spawn the Tokio + `LocalSet` service on a **background** thread.
   - Keep the **process main thread** for AppKit: initialize accessory `NSApplication` and run `CFRunLoopRun` / main-queue drain (helper exported from `mousehop-fx`, e.g. `mousehop_fx::macos_run_main()`).
2. **Rewrite [`mousehop-fx/src/macos.rs`](mousehop-fx/src/macos.rs)**:
   - Remove `MainThreadMarker::new_unchecked` on a random worker.
   - `play()` posts to the **main dispatch queue**; create/update/close `NSWindow`s and drive alpha animation only on main (GCD timer or `CFRunLoopTimer`).
   - `create()` returns a handle that only sends; warn once if main AppKit is not running yet.
3. Promote `start failed` from `debug` to `warn`.
4. Redeploy/rebuild the **Mac** daemon as well as Windows — FX lives in the daemon child, not the GTK parent.

Do not move FX into the GTK parent via IPC for this fix (larger architecture change); main-thread park keeps daemon ownership.

### 5. Verify

**Windows host**

- Edge-return Win→Mac→Win: host mouse responds immediately (no ~600ms dead zone).
- Exit pulse visible on outbound cross; enter pulse on reclaim.
- `MOUSEHOP_NO_TELEPORT_FX=1` still snappy (lag fix independent of FX).

**Mac guest** (rebuild/redeploy required)

- Enter flash on landing after Win→Mac cross.
- Exit flash when crossing back toward Windows (EnterOnly Begin path).
- Logs: no `teleport FX: macOS ... failed` / NoopFx; confirm daemon main is AppKit (`mousehop-fx` init info).

**Regression**

- Release-bind still clears Mac modifiers (no stuck Ctrl/Cmd).
- `RUST_LOG=mousehop=info,mousehop_fx=info` on both sides.

## Out of scope

- Changing wall-press default threshold or 150ms deferral.
- Implementing host cursor warp on Windows `release(warp_target)` (still ignored today).
- GTK preferences toggle for FX.
- MSI packaging automation beyond local Windows rebuild; Mac is a separate rebuild/redeploy.
