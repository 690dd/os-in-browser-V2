# Architecture

OS in Browser has two halves: a Rust agent that runs on the machine being
shared, and a static browser client. They meet at a WebSocket signalling
connection and then exchange media peer-to-peer.

```
                 host (Windows / macOS / Linux)
┌──────────────────────────────────────────────────────────────┐
│                                                              │
│  ximagesrc / d3d11screencapturesrc / avfvideosrc             │
│        │                                                     │
│        ▼                                                     │
│  videoconvert ──► queue ──► webrtcsink ──► webrtcbin ────────┼──► ICE
│                               │                              │
│                               │ navigation events (upstream) │
│                               ▼                              │
│                        osib-agent input thread               │
│                               │                              │
│                               ▼                              │
│                        enigo → OS input APIs                 │
│                                                              │
│  axum (127.0.0.1:8080)                                        │
│    ├── /                static web client                    │
│    ├── /api/info        host metadata                        │
│    ├── /api/viewport    decoded resolution reporting         │
│    ├── /api/keyboard    Ctrl-as-Command preference           │
│    └── /webrtc          WebSocket proxy ──► 127.0.0.1:8443   │
│                                                              │
└──────────────────────────────────────────────────────────────┘
                              ▲
                              │ Tailscale Serve (HTTPS)
                              ▼
┌──────────────────────────────────────────────────────────────┐
│ browser                                                      │
│  SolidJS client ──► gstwebrtc-api ──► RTCPeerConnection      │
│       │                    │                                 │
│       ▼                    ▼                                 │
│  <video> + controls   control data channel (input)           │
└──────────────────────────────────────────────────────────────┘
```

## Why this shape

### No Electron

The client is a static site. It is served by the same small axum process that
runs on the host, so there is no desktop runtime to install or keep updated.
The agent itself is a single Rust binary; the only large runtime dependency is
the system GStreamer installation, which the host already needs for capture and
encoding.

### GStreamer instead of a bespoke encoder

`webrtcsink` handles the parts of WebRTC that are easy to get wrong:

- codec discovery and payload negotiation,
- congestion control (Google Congestion Control),
- retransmission and pacing,
- an embedded signalling server,
- a control data channel for GstNavigation events.

The agent only supplies a capture chain and translates navigation events into
OS input. Encoding is delegated to `openh264enc`, `vp8enc`, `vp9enc`, or a
hardware encoder, depending on what the platform provides.

`gst-plugin-webrtc` is statically registered with
`gstrswebrtc::plugin_register_static()`. That guarantees the `webrtcsink`
element exists even on systems where the Rust plugin was not installed
system-wide, and it prevents a version mismatch between the agent and a
separate plugin build.

### Embedded signalling, proxied through axum

`webrtcsink` starts its signalling server on `127.0.0.1:8443`. It is a raw
WebSocket server: there is no HTTP routing and no static file serving. The
agent exposes `/webrtc` on its own HTTP listener and copies frames between the
browser and the signalling server.

This keeps a single public surface (`127.0.0.1:8080`, published by Tailscale
Serve) and means the signalling port is never reachable from the tailnet.

### Tailscale instead of STUN/TURN

Tailscale gives every device a stable address inside the tailnet and handles
NAT traversal before WebRTC is involved. Host ICE candidates are enough for a
direct connection. Public STUN servers are disabled by default because they add
startup latency and leak the client's address to third parties.

There is no TURN fallback in v1. If two devices cannot reach each other over
the tailnet, WebRTC will not connect either. That is intentional: adding TURN
would require a relay and credentials, and it is outside the single-viewer,
Tailscale-only scope.

## Video path

1. The platform source captures the primary display at `--fps`.
2. `videoconvert` normalises the format.
3. A leaky queue drops stale frames instead of growing latency.
4. `webrtcsink` discovers encoders, negotiates a codec, and applies congestion
   control between `--min-bitrate` and `--max-bitrate`.
5. The browser receives the stream and attaches it to a `<video>` element.

Before the first frame is negotiated, the client reports its window size to
`POST /api/window`. When `--match-viewer` is on (the default), the agent picks
the host display mode with the same aspect ratio that fits inside that window
and applies it as a session-only configuration, so a later logout restores the
runner's original mode. The switch is attempted once per process: a window
resize alone never reconfigures a live capture. After a successful switch the
capture element is restarted on macOS, because `avfvideosrc` fixes its output
size when it starts; `webrtcsink` then renegotiates the new resolution with the
viewer. Other platforms pick the new size up by themselves. `GET /api/display`
returns the current mode, the available modes and the outcome of the last
attempt, which is how a single-mode runner reports the degradation instead of
silently ignoring the request.

The browser reports its window before it creates the consumer session and waits
for `/api/window` to answer (up to 3 s). The agent answers only after the mode
change — including the macOS capture restart — has finished, so the first
offer already carries the matched size. Answering early let the switch race the
first negotiation, and the consumer could keep the old resolution for the whole
session because the browser has no reason to renegotiate later.

The client uses `object-fit: contain` on a black stage. Letterboxing is black,
so an aspect-ratio mismatch does not produce white bars, and the video is never
stretched.

## Input path

`gstwebrtc-api` converts DOM mouse and keyboard events into GstNavigation
events and sends them over the control data channel. `webrtcsink` pushes those
events upstream on the video request pad. The agent installs an upstream pad
probe, translates the event, and forwards it to a dedicated input thread.

The browser's `modifier_state` travels with each navigation event. The agent
drops standalone modifier events and wraps every key press/release in the
matching named modifier before injecting it. That is what makes `Ctrl`/`Cmd`
shortcuts work on macOS, where `CGEvent` flags must come from named modifier
events, and it keeps a lost key-up from leaving a modifier held down.

macOS binds clipboard and menu shortcuts to Command, while a Linux or Windows
viewer only sends Control. When the remap is enabled the input thread rewrites
each event's Control flag to Meta before injection, so the viewer's `Ctrl+C`
arrives as `Cmd+C`. The default is on for macOS hosts, and the viewer can
change it through `POST /api/keyboard`; the value travels through the same
channel as the key events and releases any held modifier when it changes, so a
toggle cannot leave a chord stuck. Turning it off restores real Control for
`SIGINT` and readline bindings. Meta is never rewritten to Control, so an
Apple viewer can always send Command directly.

Input is injected with `enigo` in M0. The `InputEvent` enum and the input
thread boundary are deliberately independent of `enigo`, so native backends can
replace it without touching the GStreamer or server code.

Mouse buttons are posted at the already-mapped screen point instead of asking
the platform where the pointer is. `enigo` 0.6 on macOS derives the button
location from `NSEvent::mouseLocation` (points) and subtracts
`CGDisplayPixelsHigh` (pixels). The two agree before a display-mode change and
did not afterwards: every press landed well below the pointer, so a click
missed and a drag selected down to the bottom of the screen. The macOS backend
now posts `CGEvent` buttons itself, with a small counter for double and triple
clicks. A successful mode switch also rebuilds the input backend, so no cached
display geometry survives the change.

### Coordinate mapping

Navigation coordinates are expressed in **video-frame pixels**. That is not
necessarily the capture resolution: `webrtcsink` may downscale under congestion
control. The browser reports the decoded resolution to `POST /api/viewport`
whenever the video metadata changes; it watches `requestVideoFrameCallback` in
addition to the `resize` event, so a mid-session downscale or recovery cannot
leave a stale coordinate space behind. The agent maps

```
screen_x = pointer_x / reported_width  * screen_width
screen_y = pointer_y / reported_height * screen_height
```

where `screen_width` and `screen_height` are in the coordinate space the input
backend expects. On Windows and X11 that is physical pixels; on macOS it is
points.

If the browser has not reported a resolution yet, the agent falls back to the
caps negotiated on the video pad.

### Keyboard

The browser already normalises keys to X11 keysym names. On Linux those names
are converted directly to keysyms and injected. On Windows and macOS the names
are mapped to the physical key that produces the character on a US layout, and
modifier keys are injected as separate press/release events. Non-US layouts are
a known limitation of the M0 backend.

## Server surface

| Route | Method | Purpose |
| --- | --- | --- |
| `/` | GET | Static client, with `index.html` fallback |
| `/healthz` | GET | Liveness probe |
| `/api/info` | GET | Host metadata and geometry |
| `/api/viewport` | POST | Decoded video resolution |
| `/api/keyboard` | POST | Deliver Control chords as Command (macOS) |
| `/api/clipboard` | GET/POST | Reserved for M1 |
| `/webrtc` | WebSocket | Proxy to the embedded signalling server |

The agent binds to loopback by default. `tailscale serve` terminates TLS and
publishes the listener to the tailnet.

## Failure modes

- **No capture source**: the agent exits with the missing element name. Install
  the matching GStreamer plugin set.
- **Black video on macOS**: Screen Recording permission is missing.
- **Input ignored on macOS**: Accessibility permission is missing.
- **`webrtcsink` missing**: the static registration failed; the binary was
  probably built without `gst-plugin-webrtc`.
- **Video connects but no input**: `--allow-input=false`, or the control data
  channel was disabled in the client.
