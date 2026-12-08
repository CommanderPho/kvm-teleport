---
name: Per-client key maps
overview: Add Synergy/Barrier/Deskflow-compatible per-client modifier remaps on outgoing `[[clients]]`, generalize the capture-side Command→Ctrl mapper to apply them, and migrate `command_as_ctrl` into that map (kept as the documented example).
todos:
  - id: keymap-types
    content: Add Synergy-compatible ModifierKey + key_map on ClientConfig / TomlClient / ConfigClient with command_as_ctrl load migration
    status: pending
  - id: capture-mapper
    content: Generalize CommandCtrlMapper to ModifierKeyMapper; wire Begin snapshot, send path, masks, peer_pressed_keys; extend unit tests
    status: pending
  - id: ipc-service
    content: Replace SetClientCommandAsCtrl with SetClientKeyMap; update ClientManager + Service + CaptureRequest
    status: pending
  - id: gtk-ui
    content: Replace macOS-only switch with Synergy-style modifier dropdowns (+ optional Command-as-Control preset)
    status: pending
  - id: docs-verify
    content: Update README with key_map + migrated command_as_ctrl example; run tests/fmt/clippy on touched crates
    status: pending
isProject: false
---

# Per-client Synergy-style key maps

## Research verdict (config language)

There is **no cross-vendor IETF/ISO keymap remap standard**. Closest options:

| Ecosystem | Language | Fit for Mousehop |
|-----------|----------|------------------|
| **Synergy / Barrier / Deskflow / Input Leap** | Per-screen `ctrl = meta`, `meta = ctrl`, … (`shift\|ctrl\|alt\|altgr\|meta\|super\|none`) | **Best match** — same product class (software KVM), same use case as your example |
| FreeRDP | `/kbd:remap:0x1e=0x1f` (RDP scancodes) | Too low-level; wrong scancode space |
| NoMachine | Fixed Ctrl↔Cmd UI presets | Not a general language |
| VNC / xmodmap | Host X11 keysym tables | Not connection-scoped |

**Adopt the Synergy/Barrier/Deskflow modifier remap vocabulary** (TOML-shaped), not FreeRDP scancode pairs.

Example (your swap + the migrated Command-as-Control case):

```toml
[[clients]]
hostname = "win-box"
# Synergy-compatible modifier map (applied on this sender while controlling the peer)
key_map = { ctrl = "meta", meta = "ctrl" }

[[clients]]
hostname = "linux-box"
# Formerly: command_as_ctrl = true
key_map = { meta = "ctrl", super = "ctrl" }
```

## Semantics

- **Scope:** modifier **families** only (not arbitrary letter keys), matching Synergy.
- **Names:** `shift`, `ctrl`, `alt`, `altgr`, `meta`, `super`, `none` (case-insensitive parse).
- **Sidedness:** left+right together for `shift`/`ctrl`/`alt`/`meta`/`super`. `altgr` maps to **Right Alt** only (Synergy parity); if unused, identity.
- **`meta` vs `super`:** Mousehop’s wire already uses Linux Meta + Mod4 for Command/Win/Super. Treat `meta` and `super` as **aliases for the same physical family**. Setting both to different targets is a config error. Either name may appear in TOML for Synergy familiarity.
- **Application point:** sender-side in [`mousehop/src/capture.rs`](mousehop/src/capture.rs) on the wire path (same place as today’s `CommandCtrlMapper`) — after Ack gate / in `pop_mapped`, before `peer_pressed_keys` updates. Physical keys stay used for release-bind and crossing-modifier gates.
- **All sender OSes** (drop the macOS-only gate for remaps).
- **Modifiers events:** rewrite XKB masks consistently with the active map (generalize `command_mask_as_ctrl`).
- **Swaps / collisions:** apply the full table atomically (so `ctrl↔meta` works). Identity omitted keys pass through. Target `none` suppresses that family’s downs (and corresponding mask bits).
- **Session snapshot:** load map at capture `Begin` (same deferral rule as today’s `command_as_ctrl`).

```mermaid
flowchart LR
  capture[OS capture raw keys]
  gates[Release-bind and crossing gates on physical keys]
  map[ModifierKeyMapper from client key_map]
  wire[ProtoEvent Input / HandoverInput]
  peerKeys[peer_pressed_keys post-map]
  capture --> gates --> map --> wire
  map --> peerKeys
```

## Config / IPC / migration

1. Add `ModifierKey` enum + `KeyMap` (e.g. `HashMap<ModifierKey, ModifierKey>` or fixed struct with optional targets) in [`mousehop-ipc/src/lib.rs`](mousehop-ipc/src/lib.rs) on `ClientConfig` as `key_map` (`#[serde(default)]`, empty = identity).
2. Mirror on disk in [`mousehop/src/config.rs`](mousehop/src/config.rs) `TomlClient` / `ConfigClient`.
3. **Migrate `command_as_ctrl`:**
   - On load: if `command_as_ctrl = true` and `key_map` does not already remap meta/super, inject `meta → ctrl` and `super → ctrl`.
   - README documents `command_as_ctrl = true` as the **worked example** equivalent of that `key_map`.
   - Stop writing `command_as_ctrl` on new saves once the effective map is persisted; keep reading it indefinitely for old configs.
4. Replace `FrontendRequest::SetClientCommandAsCtrl` with `SetClientKeyMap(handle, key_map)` (and update [`mousehop/src/client.rs`](mousehop/src/client.rs) / [`mousehop/src/service.rs`](mousehop/src/service.rs) / capture registration). Keep a thin compat path if needed for in-tree GTK only during the same PR.
5. **No protocol version bump** — remap stays local before UDP/DTLS.

## Capture implementation

- Generalize `CommandCtrlMapper` → `ModifierKeyMapper` driven by the session’s `KeyMap`.
- Preserve existing tested invariants: transform may suppress events; rollback mapper state on send failure; Leave/release uses **post-map** `peer_pressed_keys`.
- Port/extend unit tests in [`mousehop/src/capture.rs`](mousehop/src/capture.rs) for: identity, one-way `meta→ctrl` (legacy example), full swap, `none`, mask rewriting, Begin snapshot.

## GTK

- Replace the single macOS-only Command-as-Control switch in [`mousehop-gtk/resources/client_row.ui`](mousehop-gtk/resources/client_row.ui) with a small **Modifier remap** block (Synergy-style): dropdowns for Ctrl / Alt / Shift / Super(Meta) → target (`same`, `ctrl`, `alt`, `shift`, `super`, `none`). Show on **all** OS builds.
- Optional convenience: a “Command as Control” preset action (macOS-oriented subtitle) that sets Super/Meta → Ctrl only — documents the migrated example in UI without a separate persisted bool.
- Wire through [`mousehop-gtk/src/client_row/imp.rs`](mousehop-gtk/src/client_row/imp.rs) + [`mousehop-gtk/src/window.rs`](mousehop-gtk/src/window.rs).

## Docs / tests

- Update [`README.md`](README.md) Configuration: Synergy-compatible `key_map`, swap example, and **`command_as_ctrl` as the legacy/example** of `meta/super → ctrl`.
- Round-trip tests in config + IPC serde; capture mapper tests as above.
- Run `cargo test` on affected crates; `cargo fmt` / `clippy` per AGENTS.md.
