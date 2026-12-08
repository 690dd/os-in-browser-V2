# Measured performance

These are numbers from GitHub-hosted runners, not a workstation. Each row comes
from a `stream-*.yml` dispatch: the job installs GStreamer, downloads the
released agent, joins the tailnet, obtains a certificate, starts `tailscale
serve`, launches the agent, and then opens the served HTTPS client in Brave
(Chromium 158) on a separate machine. "Ready" is wall-clock seconds from job
start to a successful `/healthz`, which is the moment the stream URL starts
working.

The browser machine's tailnet traffic is relayed by DERP (`tailscale netcheck`
reports `UDP: false`), so these round trips include a DERP round trip even
though the selected WebRTC candidate pair is a direct `prflx → host` UDP pair
inside the tailnet. A direct path on the same LAN, or a tailnet with working UDP,
is faster on both counts.

| Runner | Ready | Codec | Resolution | Frame rate | Bitrate | Round trip |
| --- | --- | --- | --- | --- | --- | --- |
| `ubuntu-26.04` | 30 s | H.264 (`openh264enc`) | 1440×900 | 60–68 fps | not recorded | 226 ms |
| `windows-latest` | 95–116 s | H.264 | 1024×768 | 60 fps | 0.2–0.5 Mbit/s | 245–314 ms |
| `macos-latest` (arm64) | 65–69 s | H.264 (`x264enc`) | 1024×768 | 60 fps | 0.2–1.3 Mbit/s | 175–315 ms |

Client-side details:

- Linux: 3.5 s from navigation to first frame cold, 2.8 s on a warm reload, 0
  dropped frames and 0 % packet loss at 1440×900/68 fps. Enter reached the
  rendered frame 368 ms after the browser dispatched it.
- Windows: Notepad typing arrived letter by letter at 60 fps, about 0.5 Mbit/s
  while typing and 0.16 Mbit/s on a static desktop.
- macOS: the pointer and `clear; echo osib-macos-h264 input ok; uname -sm`
  reached Terminal and the output appeared in the stream. On a static desktop
  the encoder settles at ~0.5 Mbit/s; moving the pointer pushed it to
  ~1.3 Mbit/s.

## Where the boot time goes

Linux is the fastest because the image already has GStreamer 1.28 and the job
downloads one small tarball. Windows spends most of its budget in the GStreamer
MSI, the release download and tailnet join; macOS adds the universal GStreamer
package install. `tailscale cert` takes about 37 s on macOS.

The workflows deliberately keep the agent, the HTTPS self-check, the e2e client
and the keep-alive in a single long step, because GitHub reaps background
processes when a step ends.

## Encoder notes

`webrtcsink` negotiates H.264 constrained baseline, which every browser decodes
in hardware or software. The agent pins the profile where an encoder needs help:

- macOS: the package ships `vtenc_h264`, `vtenc_h264_hw` and `x264enc`.
  VideoToolbox cannot open a session in the hosted VM, so the workflow demotes
  both hardware variants and `x264enc` encodes with CABAC disabled, which makes
  it emit constrained baseline.
- Windows and Linux use `d3d11screencapturesrc`/`ximagesrc` output through
  `videoconvert` into the sink's default encoder (`openh264enc` on Linux).

Statically registered plugins (`gst-plugin-webrtc`, `gst-plugin-rtp`) keep the
release binary self-contained, so a runner needs only the GStreamer runtime, not
the Rust toolchain.
