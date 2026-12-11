# General Software Architecture

## Shared spatial layout

See [SHARED_LAYOUT.md](SHARED_LAYOUT.md) for the Teleport-style shared canvas:
each host keeps OS monitor geometry; placement is one device-group origin in
continuous X/Y; authority syncs via `IdentifiedTopology` + `WorkspaceChunk`;
GTK planner under Outgoing Connections → Shared layout…. Capability bit
`CAP_SHARED_WORKSPACE`; Win/macOS capture arming. Legacy whole-desktop
`Position` remains the default when `workspace.toml` is absent or a peer
lacks the capability.

## Teleport edge flash (`mousehop-fx`)

When the cursor crosses a capture barrier, the daemon plays a short visual
cue (soft pulse along the active route interval + portal flash at the exit
or landing point). Exit flashes fire on the capturing host at `Begin`;
enter flashes fire on the peer immediately after a successful cursor warp.
Return crossings use the same cues in reverse. Overlays are click-through
and owned by the daemon (not the GTK prefs window).

| Platform | Overlay |
|----------|---------|
| Windows | Topmost layered HWND (capture publishes `display_layout` for placement) |
| macOS | Borderless non-activating `NSWindow` on the real AppKit main thread (daemon parks main on CFRunLoop; Tokio runs off-main) |
| Linux | Visual-only `zwlr_layer_shell_v1` Overlay (independent of capture) |

Linux compositors without layer-shell (typical stock GNOME) log once and
skip the flash; handoff still works. Set `MOUSEHOP_NO_TELEPORT_FX` to
disable overlays everywhere.


## Events

Each instance of mousehop can emit and receive events, where
an event is either a mouse or keyboard event for now.

The general Architecture is shown in the following flow chart:
```mermaid
graph TD
    A[Wayland Backend] -->|WaylandEvent| D{Input}
    B[X11 Backend] -->|X11Event| D{Input}
    C[Windows Backend] -->|WindowsEvent| D{Input}
    D -->|Abstract Event| E[Emitter]
    E -->|Udp Event| F[Receiver]
    F -->|Abstract Event| G{Dispatcher}
    G -->|Wayland Event| H[Wayland Backend]
    G -->|X11 Event| I[X11 Backend]
    G -->|Windows Event| J[Windows Backend]
```

### Input
The input component is responsible for translating inputs from a given backend
to a standardized format and passing them to the event emitter.

### Emitter
The event emitter serializes events and sends them over the network
to the correct client.

### Receiver
The receiver receives events over the network and deserializes them into
the standardized event format.

### Dispatcher
The dispatcher component takes events from the event receiver and passes them
to the correct backend corresponding to the type of client.


## Requests

// TODO this currently works differently

Aside from events, requests can be sent via a simple protocol.
For this, a simple tcp server is listening on the same port as the udp
event receiver and accepts requests for connecting to a device or to
request the keymap of a device.

```mermaid
sequenceDiagram
    Alice->>+Bob: Request Connection (secret)
    Bob-->>-Alice: Ack (Keyboard Layout)
```

## Problems
The general Idea is to have a bidirectional connection by default, meaning
any connected device can not only receive events but also send events back.

This way when connecting e.g. a PC to a Laptop, either device can be used
to control the other.

It needs to be ensured, that whenever a device is controlled the controlled
device does not transmit the events back to the original sender.
Otherwise events are multiplied and either one of the instances crashes.

To keep the implementation of input backends simple this needs to be handled
on the server level.

## Device State - Active and Inactive
To solve this problem, each device can be in exactly two states:

Either events are sent or received.

This ensures that
- a) Events can never result in a feedback loop.
- b) As soon as a virtual input enters another client, mousehop will stop receiving events,
which ensures clients can only be controlled directly and not indirectly through other clients.

## Scroll direction

Capture backends normalize wheel/trackpad scroll to a **classic**
(pre-natural) convention on the wire so peers share one sign language.

On a **macOS receiver**, synthetic `CGEvent` scroll is *not* flipped by
the OS Natural Scrolling setting the way a physical mouse or trackpad
is. The macOS emulation backend therefore reads
`com.apple.swipescrolldirection` and applies that flip itself. Win→mac
mouse wheels (and any other classic-on-the-wire sender) then match
System Settings → Mouse / Trackpad → Natural scrolling on the Mac.

Mice vs trackpads: those two System Settings panes expose the same
global preference — macOS does not natively split direction by device
class. Discrete mouse ticks and continuous trackpad deltas both follow
that single checkbox. Per-device helpers (Scroll Reverser, etc.) are
outside Mousehop's view.

The per-incoming-peer `natural_scroll` toggle is an *additional* invert
on top of platform behavior. On macOS leave it off to follow System
Settings; enable it only for a deliberate per-peer override.

