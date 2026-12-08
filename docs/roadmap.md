# Roadmap

Milestones are ordered by what makes the project useful, not by what is
easiest. The README table is the source of truth for current state; this file
explains the intent behind each milestone.

## M0 — Tailscale single-viewer desktop (current)

Goal: a GitHub Actions runner's desktop, streamed to one browser over the
tailnet. The runner is the target host: Linux, Windows and macOS runners all
build an agent, and the session is one viewer over Tailscale Serve.

- [x] Rust agent, axum server, static client hosting
- [x] GStreamer 1.28 capture and `webrtcsink`
- [x] Statically registered `gst-plugin-webrtc`
- [x] Embedded signalling server behind a WebSocket proxy
- [x] Linux (`ximagesrc`), Windows (`d3d11screencapturesrc` / `gdiscreencapsrc`),
      macOS (`avfvideosrc` screen capture)
- [x] Mouse, wheel, and keyboard injection through `enigo`
- [x] Browser client with auto-connect, reconnect, fullscreen, and stats
- [x] Black letterboxing and correct aspect ratio
- [x] Decoded-resolution reporting for accurate pointer mapping
- [x] `Ctrl`/`Cmd` shortcuts through modifier-aware key injection
- [x] Host display matched to the first viewer's window
- [x] `GET /api/display` reporting and single-mode degradation
- [x] Opt-in FEC, retransmission and keyframe-distance knobs
- [x] Optional system audio
- [x] CI validation on all three runners
- [x] Packaged `stream.yml` (`workflow_dispatch`: display session, prebuilt
      agent, ephemeral tailnet node, `tailscale serve`)
- [x] Boot time measurement, job start → first frame (30 s to ready, 3.5 s cold
      navigation to first frame on `ubuntu-26.04`; 95–116 s on
      `windows-latest` and 65–69 s on `macos-latest`)
- [x] First tagged release (`v0.1.0`)

Known M0 limitations:

- The agent must run in an X11 session on Linux. Native Wayland capture is not
  implemented; XWayland is supported.
- The hosted Windows image runs jobs in console session 2 with `explorer.exe`;
  a self-hosted runner whose service runs in session 0 has no desktop to
  capture. macOS requires Screen Recording (and, on a normal Mac, Accessibility)
  grants for the launching process; the hosted image pre-grants Screen Recording
  to `/bin/bash`.
- Hardware encoding depends on the image. Hosted macOS runners cannot open a
  VideoToolbox session, so the workflow demotes `vtenc_h264` and
  `vtenc_h264_hw` and uses `x264enc` (`--codecs h264`).
- Windows and macOS keyboard mapping assumes a US layout.
- Only one viewer is supported.
- There is no clipboard sync.
- `--monitor` is supported on Windows. `ximagesrc` captures the whole X screen
  and the macOS screen-capture element captures the main display, so the flag
  is ignored on Linux and macOS.
- The signalling server is loopback-only and unauthenticated; access control is
  whatever Tailscale grants.

## M1 — Better input and clipboard

Goal: make the desktop feel local for everyday work.

- Clipboard synchronisation (text first, then images) over a data channel.
- Native input backends behind the existing `InputEvent` boundary:
  - Linux: `x11rb` XTEST, with a Wayland/libei path where available.
  - Windows: `SendInput` with scan-code based key injection.
  - macOS: `CGEvent` with layout-aware key codes.
- Layout-aware keyboard mapping instead of US-only physical keys.
- Relative mouse mode for games and remote-control tools.
- Reconnect without a page reload when the host restarts.

## M2 — Quality and control

Goal: make the stream adapt to the user and the network.

- Monitor picker and per-monitor capture on Windows, macOS, and X11.
- Hardware encoder preference (NVENC, VideoToolbox, VA-API, Media Foundation).
- Explicit codec preference and runtime renegotiation.
- Latency/quality presets (interactive, balanced, quality).
- Cursor shape and visibility controls.
- Audio device picker and mute state persisted in the client.
- Better stats: encoder latency, capture latency, dropped frames, and
  per-candidate ICE information.

## M3 — Packaging and operations

Goal: make it easy to install and run without a build toolchain.

- Signed Windows installer and portable zip.
- macOS `.app` bundle with the required entitlements and permission prompts.
- Linux packages (`.deb`, AppImage) and a systemd user unit.
- Optional multi-viewer with per-viewer input arbitration.
- Optional TURN relay for tailnets that cannot establish direct paths.
- Health/metrics endpoint suitable for a dashboard.

## Non-goals

- A native client. The browser is the client.
- An Electron wrapper.
- A public, unauthenticated relay.
- Replacing Tailscale with a bespoke VPN.
