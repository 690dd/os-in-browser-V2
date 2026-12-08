# OS in Browser

Stream a GitHub Actions runner's desktop — Linux, Windows or macOS — to a
browser tab over a private [Tailscale](https://tailscale.com/) network.

This is v2 of the Cloudflare-tunnel bridge of the same name. The stream is
WebRTC (GStreamer `webrtcsink` → `gstwebrtc-api`) instead of an HTTP tunnel,
and the design goal is a short path from job start to first frame: prebuilt
binaries, a minimal desktop session, and a direct WebRTC path over the tailnet.

The runner runs a small Rust agent that captures the screen with
[GStreamer](https://gstreamer.freedesktop.org/) and publishes it through
`webrtcsink`. The browser is a static [SolidJS](https://www.solidjs.com/) app
that consumes the stream with `gstwebrtc-api`. There is no Electron runtime, no
native viewer, and no cloud relay: media goes browser ↔ runner directly over
Tailscale.

```
┌─────────────── runner ───────────────┐        ┌──────── browser ────────┐
│ ximagesrc / d3d11 / avfvideosrc      │        │ SolidJS client          │
│        │                             │        │        │                │
│        ▼                             │  P2P   │        ▼                │
│  webrtcsink ── signalling ───────────┼────────┼─► gstwebrtc-api        │
│        │        (loopback WS)        │  media │        │                │
│        ▼                             │        │        ▼                │
│  axum: static files, /api, /webrtc   │        │  <video> + input        │
└──────────────────────────────────────┘        └─────────────────────────┘
```

## Project status

This project is being built in public. The table tracks what exists in the
repository today. **“Implemented” means the code is present; “validated” means
it has passed the GitHub Actions matrix.** The agent is never built or run on
the maintainers' machines, only on CI runners; the browser client is also
checked locally against a mock signalling peer.

| Area | State | Notes |
| --- | --- | --- |
| Repository skeleton, licensing, CI | Implemented | MIT / Apache-2.0 dual license |
| Documentation, systemd unit, packaging scripts | Implemented | `docs/`, `deploy/`, `scripts/` |
| GStreamer 1.28 pipeline (`webrtcsink`) | Implemented | Static plugin registration, GCC, FEC off, retransmission on |
| Linux capture (`ximagesrc`) | Validated | Whole X screen; X11 only (XWayland works) |
| Windows capture (`d3d11screencapturesrc`, `gdiscreencapsrc` fallback) | Validated | Hosted `windows-latest` session 2; the host mode is reported at runtime (1440×900 on the Dec 2026 image); monitor index supported |
| macOS capture (`avfvideosrc` screen capture) | Validated | Hosted `macos-latest` GUI session defaults to 1024×768 and exposes 4:3/16:9 modes (no 16:10); cursor capture enabled |
| Input injection (mouse, wheel, keyboard) | Validated (Linux, Windows, macOS) | `enigo` backend; macOS posts buttons at the mapped point so a display-mode change cannot displace clicks; drag + typing verified over the tailnet on all three; US layout assumed on Windows/macOS |
| Browser client (SolidJS 2 + `gstwebrtc-api`) | Implemented | Auto-connect, reconnect, stats, fullscreen |
| Black letterboxing / correct aspect ratio | Implemented | `object-fit: contain` on a black stage |
| Viewport reporting for accurate pointer mapping | Validated | `POST /api/viewport`; refreshed from `requestVideoFrameCallback` so congestion downscales cannot leave a stale coordinate space |
| Keyboard shortcuts (`Ctrl`/`Cmd`) | Validated (Linux, Windows, macOS) | Browser modifier state is injected as named modifiers; standalone modifier keys are ignored. On macOS hosts a Linux/Windows viewer's `Ctrl` is delivered as `Command` by default, so host clipboard and menu shortcuts work; the toolbar `⌘` button toggles it |
| Viewer-window display matching | Validated (Windows, macOS) | The client reports its window and waits before connecting, so the first offer already matches; one-shot per session, `--match-viewer=false` disables. macOS restarts its capture so the new size reaches the viewer |
| Tailscale Serve deployment | Validated (Linux, Windows, macOS) | HTTPS rule, loopback-only agent, ephemeral CI node |
| Audio capture | Implemented (opt-in) | `--audio`; Windows loopback, default input elsewhere |
| Clipboard sync | Planned | M1 |
| Native input backends (`x11rb`, Win32, CoreGraphics) | Planned | M1; replaces `enigo` |
| Multi-monitor picker, hardware encoder pinning | Planned | M2 |
| Multi-viewer, TURN fallback, packaging | Planned | M3 |
| CI validation on Linux / Windows / macOS | Validated | Builds, clippy, tests and packaged artifacts for all three |
| End-to-end agent + browser test | Validated | Chrome drives each runner: live frames, viewport round trip and input on Linux, Windows and macOS |

### Runner support

| Runner | Desktop session | Codec | Verified on 2026-12-08 |
| --- | --- | --- | --- |
| `ubuntu-26.04` | Xvfb + openbox + xterm | H.264 | 1440×900@60, typing + drag, 226 ms RTT |
| `windows-latest` | Session 2, `explorer.exe`, 1440×900 (Dec 2026 image; earlier images 1024×768) | H.264 | 60 fps, pointer + typing + Ctrl shortcuts in Notepad, 150–314 ms RTT |
| `macos-latest` (arm64) | Logged-in GUI session, 1024×768 default (4:3 and 16:9 modes) | H.264 (`x264enc`) | 60 fps, pointer + typing + Ctrl/Cmd shortcuts in Terminal, 175–315 ms RTT |

The hosted images provide a logged-in desktop even though the job runs
non-interactively: Windows runners execute in the active console session (not
session 0) and macOS runners boot Finder and the Dock with a pre-granted Screen
Recording permission for `/bin/bash`. `diagnose-windows.yml` and
`probe-desktop.yml` record the evidence on the images; `stream-windows.yml`,
`stream-macos.yml` and `stream.yml` are the deployable versions.


See [`docs/architecture.md`](docs/architecture.md) for the design,
[`docs/roadmap.md`](docs/roadmap.md) for milestone details and
[`docs/perf.md`](docs/perf.md) for measured boot, frame-rate and latency numbers.

### Verification

The two halves are tested independently, without shipping an Electron client:

- **Browser client** — the built `web/dist` artifact was loaded in Brave
  (Chromium 158) against a mock `webrtcsink` signalling peer. It negotiated a
  live VP8 stream, showed advancing frames and live `getStats()` values, sent
  mouse/keyboard/wheel input over the control data channel, reported the
  decoded resolution back over `POST /api/viewport`, and letterboxed with
  pure black at 16:10, 1:1 and 21:9 viewports.
- **Agent** — the `e2e-linux` CI job unpacks the release tarball, starts it on a
  virtual X display, streams a real `ximagesrc` capture through `webrtcsink`,
  and drives the shipped client in headless Chrome (Chrome 158, H.264,
  1440×900 at 60 fps). The fixture maps a full-screen X client window because
  `ximagesrc` captures window contents, not the root background pixmap; a bare
  Xvfb screen legitimately streams black. The job asserts a live stream,
  advancing frames, the decoded pixel matching the screen colour within
  encoding error, viewport round-tripping, and pointer movement from a browser
  click.
- **Runner over Tailscale** — a `stream.yml` dispatch on `ubuntu-26.04` reached
  agent-ready in 30 s, joined the tailnet as an ephemeral node and served the
  client. The shipped client in Brave (Chromium 158) on another tailnet machine
  decoded it as H.264 at 1440×900, 68 fps, 0 dropped frames, 0 % packet loss,
  with a 226 ms round trip over a DERP relay. Navigation to the first frame was
  3.5 s cold and 2.8 s on a warm reload. Typing into the runner's `bash` prompt
  produced the expected output in the stream, dragging the terminal by its title
  bar moved it, and Enter reached the rendered frame 368 ms after dispatch;
  screenshots of each step were captured from Brave.
- **Windows runner** — a `stream-windows.yml` dispatch on `windows-latest`
  reached agent-ready in **95–116 s** across runs, including the GStreamer
  runtime install, the release download, the tailnet join and the HTTPS
  certificate. GitHub runs the job in session 2 with `explorer.exe`, not session
  0, so `d3d11screencapturesrc` negotiated 1024×768 BGRA on the Microsoft Basic
  Render Driver. The client in Brave decoded H.264 at 60 fps, about 0.2–0.5 Mbit/s,
  with a 245–314 ms round trip over DERP. Clicking moved the desktop pointer and
  typing appeared in Notepad; both steps were captured from Brave.
- **macOS runner** — a `stream-macos.yml` dispatch on `macos-latest` (arm64)
  reached agent-ready in **65–69 s**. The logged-in GUI session (Finder, Dock)
  was captured at 1024×768, and the client in Brave decoded H.264 at 60 fps and
  0.2–1.3 Mbit/s (about 0.5 Mbit/s on a mostly static screen) with a 175–315 ms
  round trip over DERP. Typing `clear; echo osib-macos-h264 input ok; uname -sm`
  into Terminal produced `osib-macos-h264 input ok` and `Darwin arm64` in the
  stream. The package's VideoToolbox encoders (`vtenc_h264`, `vtenc_h264_hw`)
  cannot open a session in the hosted VM, so the workflow demotes them, pins
  `--codecs h264` and streams through the bundled `x264enc`; the agent disables
  CABAC so x264 emits the constrained-baseline profile `webrtcsink` negotiates,
  instead of the ~4 Mbit/s VP8 fallback.

The Windows and macOS desktops are verified from Brave with screenshots rather
than pixel assertions, because their wallpaper is not deterministic like the
Xvfb root colour. Input injection, the served HTTPS client, advancing frames and
`getStats()` are checked on all three; the Linux job additionally asserts the
decoded pixel colour and the pointer's reported position.

![The Windows runner desktop streamed into Brave, with text typed through the browser](docs/assets/runner-windows.png)

![The macOS runner desktop streamed into Brave, with a command typed through the browser](docs/assets/runner-macos.png)

## Why this stack

- **GStreamer 1.28 + `webrtcsink`** gives a maintained WebRTC producer with
  congestion control, retransmission, and a signalling server, without writing
  SDP/ICE plumbing by hand.
- **`gstwebrtc-api`** already implements the browser-side consumer session and
  the remote-control data channel, including GstNavigation input events.
- **SolidJS** compiles to small, fast DOM code with no virtual DOM, which keeps
  the client responsive on low-power devices.
- **Tailscale Serve** terminates TLS and restricts access to the tailnet, so the
  agent can stay bound to loopback and no public port is opened.

## Prerequisites

### All platforms

- **Rust** 1.93 or newer (`rustup` recommended).
- **Node.js** 22.12 or newer and npm 10 or newer.
- **GStreamer 1.28.x** runtime and development packages, including:
  - core: `gstreamer-1.0`, `gstreamer-base-1.0`, `gstreamer-app-1.0`,
    `gstreamer-audio-1.0`, `gstreamer-video-1.0`, `gstreamer-pbutils-1.0`,
    `gstreamer-net-1.0`
  - WebRTC: `gstreamer-webrtc-1.0`, `gstreamer-sdp-1.0`, `gstreamer-rtp-1.0`,
    plus `libnice`
  - plugins: `webrtcbin`, `nice`, `vp8enc`/`vp9enc`, and an H.264 encoder
    (`openh264enc`, `x264enc`, or a platform encoder such as `vtenc_h264` or
    `mfh264enc`)
- **Tailscale** on both the host and the device running the browser.

The exact 1.28.x patch release is not critical, but the development headers must
match the runtime. The Windows and macOS installers from
[gstreamer.freedesktop.org/download](https://gstreamer.freedesktop.org/download/)
include the required plugins.

### Linux

```bash
# Debian / Ubuntu
sudo apt install \
  libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
  libgstreamer-plugins-bad1.0-dev \
  gstreamer1.0-plugins-base gstreamer1.0-plugins-good \
  gstreamer1.0-plugins-bad gstreamer1.0-libav gstreamer1.0-x \
  gstreamer1.0-nice \
  libnice-dev libx11-dev libxkbcommon-dev
```

Capture uses `ximagesrc`, so the agent must run inside an X11 session (a normal
X11 desktop, or XWayland). Native Wayland capture is not implemented yet.

`ximagesrc` reads the contents of mapped windows, not the root background
pixmap, so that session must have at least one visible window. A headless
runner with only `Xvfb` and a painted root streams black; start a window
manager/desktop, or at least one full-screen client, before the agent.

### Windows

1. Install the GStreamer **1.28 MSVC x86_64** installer. Since 1.28 the
   installer is a single Inno Setup bundle; select the *Runtime and development
   headers* (`devel`) component, for example:

   ```powershell
   .\gstreamer-1.0-msvc-x86_64-1.28.9.exe /TYPE=devel
   ```

2. Add `C:\gstreamer\1.0\msvc_x86_64\bin` to `PATH`, or run the agent from a
   shell where `gst-launch-1.0.exe` works.
3. Install `pkg-config` (for example `choco install pkgconfiglite`) and set
   `PKG_CONFIG_PATH` to
   `C:\gstreamer\1.0\msvc_x86_64\lib\pkgconfig` for the build.

### macOS

1. Install the GStreamer runtime and development packages.
2. Grant **Screen Recording** and **Accessibility** permissions to the terminal
   (or the packaged app) that runs the agent. Without them, capture is black and
   input injection is ignored. The hosted `macos-latest` image already grants
   Screen Recording to `/bin/bash` and boots a logged-in desktop.
3. The official macOS installer ships `vtenc_h264`, `vtenc_h264_hw` and
   `x264enc`. On a real Mac VideoToolbox is preferred. In a VM where it cannot
   open a session (such as a hosted runner), demote both features
   (`GST_PLUGIN_FEATURE_RANK=vtenc_h264:0,vtenc_h264_hw:0`) and run with
   `--codecs h264`; `webrtcsink` then uses `x264enc`.
3. If GStreamer is not on the default path, export:

   ```bash
   export PKG_CONFIG_PATH="/Library/Frameworks/GStreamer.framework/Versions/1.0/lib/pkgconfig"
   export DYLD_FALLBACK_LIBRARY_PATH="/Library/Frameworks/GStreamer.framework/Versions/1.0/lib"
   ```

## Build

```bash
# 1. Build the browser client
npm --prefix web ci
npm --prefix web run build

# 2. Build the agent
cargo build --release -p osib-agent
```

The agent looks for the client in `web/dist` (relative to the working
directory), next to the executable, and in `./dist`. Override with `--web-root`.

See [`docs/build.md`](docs/build.md) for platform-specific GStreamer setup,
environment variables, and CI notes.

## Run

```bash
./target/release/osib-agent --web-root web/dist
```

The agent listens on `127.0.0.1:8080` by default. Open
`http://127.0.0.1:8080/` on the host to verify the client loads.

### Expose it to your tailnet

```bash
tailscale serve --bg --https=443 http://127.0.0.1:8080
tailscale serve status
```

Then open `https://<host>.<your-tailnet>.ts.net/` from any device on the
tailnet. Tailscale Serve terminates TLS, so the browser gets a secure context
and WebRTC works without extra certificates.

To stop serving:

```bash
tailscale serve --https=443 off
```

See [`docs/tailscale.md`](docs/tailscale.md) for details.

### On a GitHub Actions runner

The target deployment is a runner, not a workstation. The job needs to start a
display, start the agent, join the tailnet and keep the job alive; each step
adds to the time before the first frame, so the packaged form will download the
release binary instead of building it.

```bash
# 1. runtime + display (pin the GStreamer 1.28 packages)
sudo apt install -y --no-install-recommends xvfb xterm \
  gstreamer1.0-plugins-base gstreamer1.0-plugins-good \
  gstreamer1.0-plugins-bad gstreamer1.0-libav gstreamer1.0-x gstreamer1.0-nice

# 2. a display with a real window, then the agent on it
Xvfb :99 -screen 0 1440x900x24 &
DISPLAY=:99 xterm -geometry 1440x900+0+0 -bg '#2b4a6f' -e sleep 3600 &
DISPLAY=:99 ./osib-agent --bind 127.0.0.1:8080 &

# 3. tailnet join + serve, then keep the job alive
sudo tailscale up --authkey "$TS_AUTHKEY" --hostname osib-runner
sudo tailscale serve --bg --https=443 http://127.0.0.1:8080
sleep infinity
```

A packaged [`stream.yml`](.github/workflows/stream.yml) workflow does the above
on `workflow_dispatch` for Linux runners: it downloads the release binary
(falling back to a source build), starts `Xvfb` + `openbox` + `xterm`, joins the
tailnet as an ephemeral `osib-<run id>` node and serves the client, then keeps
the job alive. It needs one tailnet credential, added as repository secrets:

- `TS_OAUTH_CLIENT_ID` + `TS_OAUTH_SECRET` for an OAuth client with the
  `auth_keys` scope and the `tag:osib-runner` tag, or
- `TS_AUTHKEY` with an ephemeral, tagged auth key.

The URL is printed in the step summary; nodes the action creates are ephemeral
and removed when the job ends.

![The runner's desktop streamed into Brave, with the connection statistics panel open](docs/assets/runner-desktop.png)

The browser advertises the size it actually renders through SDP `max-fs`, so a
small window receives a smaller stream (1152×720 in the capture above) and a
full-screen viewer receives the full 1440×900 capture.

A `dry_run: true` dispatch runs the same boot path without the tailnet. That
path currently reaches agent-ready in about **30 s** from runner start on
`ubuntu-26.04` (`v0.1.0`, 2026-12-07), including the package install, the
release download and the desktop session. From another tailnet machine the
first frame arrives about **3.5 s** after navigation (2.8 s warm), and the
stream decodes at 1440×900 H.264 with no packet loss. When both ends sit behind
restrictive NAT, Tailscale relays over DERP, which is what the measured 226 ms
round trip reflects.

The ready path from the old project, Cloudflare Tunnel, is deliberately not
used: it adds an HTTP hop between the browser and the media.

## Configuration

| Flag | Environment variable | Default | Description |
| --- | --- | --- | --- |
| `--bind` | `OSIB_BIND` | `127.0.0.1:8080` | HTTP/WebSocket listen address |
| `--signalling-host` | `OSIB_SIGNALLING_HOST` | `127.0.0.1` | Loopback host for the internal signalling server |
| `--signalling-port` | `OSIB_SIGNALLING_PORT` | `8443` | Internal signalling port |
| `--web-root` | `OSIB_WEB_ROOT` | auto-detect | Directory containing `index.html` |
| `--fps` | `OSIB_FPS` | `60` | Capture frame rate |
| `--codecs` | `OSIB_CODECS` | `h264,vp8,vp9` | Preferred video codecs, in order |
| `--min-bitrate` | `OSIB_MIN_BITRATE` | `1000000` | Minimum congestion-controlled bitrate, bit/s |
| `--max-bitrate` | `OSIB_MAX_BITRATE` | `40000000` | Maximum bitrate, bit/s |
| `--start-bitrate` | `OSIB_START_BITRATE` | `8000000` | Starting bitrate, bit/s |
| `--stun-server` | `OSIB_STUN_SERVER` | empty | Optional STUN URI; empty disables STUN |
| `--audio` | `OSIB_AUDIO` | `false` | Capture audio (Windows loopback; default input elsewhere) |
| `--allow-input` | `OSIB_ALLOW_INPUT` | `true` | Inject remote mouse and keyboard events |
| `--use-damage` | `OSIB_USE_DAMAGE` | `false` | Use XDamage on X11 to skip unchanged frames |
| `--monitor` | `OSIB_MONITOR` | `0` | Monitor index (Windows; ignored on Linux/macOS) |
| `--match-viewer` | `OSIB_MATCH_VIEWER` | `true` | Match the host display mode to the first viewer's window |
| `--retransmission` | `OSIB_RETRANSMISSION` | `true` | Offer RTP retransmission; `--retransmission=false` disables it |
| `--fec` | `OSIB_FEC` | `false` | Enable WebRTC forward error correction |
| `--key-int-max` | `OSIB_KEY_INT_MAX` | `0` | Maximum frames between keyframes; `0` keeps the encoder default |

Bitrates are in **bit/s**, matching `webrtcsink`. For example, `8_000_000` is
8 Mbit/s.

### Disable input injection

```bash
./osib-agent --allow-input=false
```

This is useful for a read-only dashboard or when debugging capture.

## How input works

1. The browser attaches the `<video>` element to `ConsumerSession.remoteController`.
2. `gstwebrtc-api` converts DOM mouse and keyboard events into GstNavigation
   events and sends them over the control data channel.
3. `webrtcsink` pushes the events upstream on the video request pad.
4. The agent probes that pad, maps video pixels to host screen coordinates, and
   injects the event with `enigo`.

Pointer coordinates are in **video-frame pixels**. The client reports the
decoded resolution to `POST /api/viewport`, so mapping stays correct when
`webrtcsink` downscales under congestion control.

On Windows and macOS the agent maps X11 keysym names to physical keys on a US
layout. A non-US layout may produce incorrect characters; a native input
backend with layout-aware mapping is planned.

### Keyboard shortcuts

`gstwebrtc-api` reports the browser's modifier state with every navigation
event. The agent ignores standalone modifier key events and instead injects
the matching named modifier (Ctrl, Shift, Alt, Meta) around each key press and
release. This is what makes `Ctrl+C`, `Ctrl+V`, `Ctrl+A`, `Ctrl+Z` and their
macOS `Cmd` equivalents arrive at the host: macOS only applies `CGEvent` flags
that come from named modifier events, and a lost key-up can no longer leave a
modifier stuck down.

macOS applies clipboard and menu shortcuts to **Command**, not Control. A
viewer on Linux or Windows therefore cannot produce `Cmd+C`/`Cmd+V`/`Cmd+X`/
`Cmd+A` with its own keyboard, so the agent delivers the viewer's `Control`
chord as `Command` when the host is macOS. This is on by default for every
non-Apple viewer and can be switched at runtime with the `⌘` button in the
toolbar; the choice is stored in the browser. An Apple viewer keeps plain
Control by default and can turn the remap on if it wants a Windows-like
keyboard. `GET /api/info` exposes the current state under `keyboard`, and
`POST /api/keyboard` sets it.

Turn the remap off when you need a real Control chord on the macOS host:
`Ctrl+C` in Terminal is `SIGINT`, and readline bindings such as `Ctrl+A`
(beginning of line) and `Ctrl+K` (kill line) only exist as Control. With the
remap on, `Ctrl+C` reaches GUI applications as Copy.

Verified with the real agent and a browser over the tailnet:

| Runner | Check | Result |
| --- | --- | --- |
| Linux (Xvfb + xterm) | `Ctrl+A` followed by `xyz` in a raw-mode `cat` | `^Axyz` / `0x01` bytes arrive |
| Windows (Notepad) | `Ctrl+A`, `Ctrl+Z`, `Ctrl+C` + `Ctrl+V` | Replace, undo and clipboard round trip all work |
| macOS (Terminal) | `Ctrl+A` via `od -tx1`, plus `Cmd` shortcuts | `0x01` arrives; `Cmd` combinations work |

Some combinations never reach the page because the browser handles them
itself (`Ctrl`/`Cmd` + `W`, `T`, `N`, and similar window or tab commands). They
cannot be forwarded to the host. `gstwebrtc-api` calls `preventDefault` on the
key events it does receive, which suppresses some browser commands and lets
them reach the host, but this varies by browser and combination. If a shortcut
opens a viewer-side dialog instead of reaching the host, use the host
application's menu.

## Repository layout

```
agent/          Rust host agent (GStreamer, axum, input)
web/            SolidJS browser client
deploy/         systemd unit and Tailscale notes
docs/           architecture, build, deployment, performance, roadmap
scripts/        helper scripts for CI and local builds
.github/        CI and release workflows
```

## Development

```bash
# Terminal 1: agent (expects web/dist to exist)
cargo run -p osib-agent -- --web-root web/dist

# Terminal 2: Vite dev server with API and WebSocket proxy
npm --prefix web run dev
```

Open `http://127.0.0.1:5173/`. Vite proxies `/api` and `/webrtc` to the agent.

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
npm --prefix web run typecheck
npm --prefix web test
npm --prefix web run build
```

The end-to-end test needs a running agent, Chrome/Chromium, and (on Linux)
Xvfb plus the GStreamer plugins listed above:

```bash
node web/e2e/agent-smoke.mjs --url http://127.0.0.1:8080
```

## Limitations

- End-to-end verification targets the hosted runner images: Linux under
  Xvfb/openbox, Windows in console session 2 with the Basic Render Driver, and
  the macOS GUI session. A self-hosted Windows runner whose service runs in
  session 0 has no desktop to capture, and macOS requires Screen Recording (and,
  on a normal Mac, Accessibility) grants for the process that launches the
  agent; the hosted image pre-grants Screen Recording to `/bin/bash`. Hardware
  encoding depends on the image: hosted macOS runners cannot open a
  VideoToolbox session, so the macOS workflow demotes `vtenc_h264` and
  `vtenc_h264_hw` and streams H.264 through `x264enc`.
- Linux capture requires X11 (or XWayland). Native Wayland capture is not
  implemented yet.
- Windows and macOS keyboard mapping assumes a US layout.
- `--monitor` is supported on Windows. `ximagesrc` captures the whole X screen,
  and the macOS screen-capture element captures the main display, so the flag is
  ignored on Linux and macOS.
- Audio capture uses the default input on Linux and macOS. Capturing system
  audio there requires a monitor/loopback device configured at the OS level.
  Windows uses WASAPI loopback.
- One viewer at a time. There is no input arbitration between clients.
- The first viewer decides the display mode, and the switch is one-shot.
  Resizing the window later does not reconfigure a running capture. The hosted
  macOS image defaults to 1024×768 and has no 16:10 modes, so a 16:10 viewer
  keeps the current mode; `GET /api/display` reports the current mode, the
  available modes and the last decision. On macOS the switch restarts the
  capture element, which costs a brief renegotiation hiccup. Browser-reserved
  shortcuts such as `Ctrl+W` cannot be intercepted by the page.
- No clipboard sync, TURN fallback, or application-level authentication in v1.

## Security

- The agent binds to loopback by default. Do not expose it to the public
  internet; use Tailscale Serve.
- There is no application-level authentication in v1. Access is whatever
  Tailscale grants to the tailnet.
- Input injection is enabled by default because that is the point of a remote
  desktop. Disable it with `--allow-input=false` if you only need to watch.
- The client does not use public STUN servers by default, so it does not leak
  addresses to third parties.

## Forking

This repository is published at `github.com/690dd/os-in-browser-V2`. If you fork
it, update the repository URLs in `Cargo.toml` and
`deploy/osib-agent.service` to your own account or organization. Do not commit
tailnet names, tokens, or absolute home paths; the documentation uses
placeholders such as `<host>.<your-tailnet>.ts.net`.

## License

Dual licensed under either of

- Apache License, Version 2.0 ([`LICENSE-APACHE`](LICENSE-APACHE))
- MIT License ([`LICENSE-MIT`](LICENSE-MIT))

at your option. Contributions are accepted under the same terms.
