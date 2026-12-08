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

## Shortcuts, display matching and latency knobs (0.2.x)

Measurements below come from the Windows stream (`osib-48013722800`, agent
0.2.0, defaults unchanged: retransmission on, FEC off, encoder keyframe
default) decoded by headless Brave 158 on the same machine that ran the earlier
macOS baseline. The desktop was a static maximized Notepad, so the bitrate is a
worst-case-for-throughput, best-case-for-bytes workload.

| Sample | Resolution | Frame rate | Bitrate | Round trip | Jitter | Loss |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | 1152×720 | 49 fps | 90 kbit/s | 268 ms | 26 ms | 0.00 % |
| 2 | 1152×720 | 60 fps | 114 kbit/s | 217 ms | 14 ms | 0.00 % |
| 3 | 1152×720 | 60 fps | 112 kbit/s | 150 ms | 13 ms | 0.00 % |
| 4 | 1152×720 | 60 fps | 121 kbit/s | 236 ms | 15 ms | 0.00 % |
| 5 | 1152×720 | 60 fps | 128 kbit/s | 275 ms | 12 ms | 0.00 % |
| 6 | 1152×720 | 60 fps | 128 kbit/s | 283 ms | 14 ms | 0.00 % |
| 7 | 1152×720 | 60 fps | 126 kbit/s | 186 ms | 14 ms | 0.00 % |
| 8 | 1152×720 | 60 fps | 128 kbit/s | 220 ms | 15 ms | 0.00 % |

One earlier sample reported 722 ms; the tailnet relay in use (`DERP(nyc)`)
varies by minute. `1152×720` is the congestion controller's 0.8 downscale of the
1440×900 capture, not a display mode.

Conclusions from these numbers:

- The round trip is 150–283 ms with zero packet loss. That is the DERP relay
  path, and it is the same order as the 175–315 ms macOS baseline. No encoder
  or WebRTC setting can remove a relay round trip.
- Because loss is zero, FEC and RTP retransmission cannot improve latency here.
  FEC would add bandwidth and duplicate packets; retransmission only acts after
  loss. Both remain tunable (`--fec`, `--retransmission=false`) for networks
  where loss does occur.
- `--key-int-max` shortens decoder recovery after loss but does not affect the
  first frame (the sink requests a keyframe for every new consumer) and
  increases bitrate. It is off by default for that reason.
- The user-visible latency of input is bounded by the same relay round trip:
  clicks and keypresses take roughly one RTT to reach the host and another
  fraction to be encoded, which matches the 0.1.x results. The honest fix for
  lower latency is a tailnet path with working UDP (direct connection), not a
  code change in the agent.

The viewer-window display matching changes the capture size when the platform
offers a suitable mode. On the Dec 2026 `windows-latest` image, a 1600×900
viewport switched the capture from 1440×900 to 1600×900: `GET /api/display`
reported `switched to 1600x900` and `/api/info` then reported 1600×900 for the
capture, the screen and the browser. `macos-latest` boots at 1024×768 and
advertises 4:3 and 16:9 modes (800×600 through 1920×1080) but no 16:10 mode, so
a 1600×1000 window correctly reports `Unchanged` with
`no 1.612:1 mode fits` instead of pretending to match, while a 16:9 window
switches to 1600×900. That switch used to leave the macOS capture at 1024×768
because `avfvideosrc` fixes its output size at start; the agent now restarts the
capture element, and a rebuilt agent reported 1600×900 for the capture, the
screen and the decoded stream, with the displayed desktop filling the viewer
without letterboxing. The restart costs one short renegotiation hiccup at
connect time.

A 0.2.2 verification run exposed a race instead: the client connected while the
mode switch was in flight, and the consumer kept decoding 1024×768 while
`/api/info` already reported a 1600×900 capture. Renegotiation after the first
offer did not reach that browser. The client now reports its window and waits
for `/api/window` to answer before it starts negotiating, and the agent answers
only once the switch and the macOS capture restart are finished.

Verified on 0.2.3 with the packaged release: the Windows and macOS e2e runs both
report `decoded 1600×900` and `last_change: switched to 1600x900`, and the macOS
log shows the capture restart 580 ms after the mode change. In Brave, typing,
`Ctrl+A`, `Ctrl+Z`, `Ctrl+C`/`Ctrl+V` and `Cmd+K` all work at 1600×900 on the
same builds.

A 0.2.3 verification run exposed a macOS input regression that invalidated
clicks at the same sizes the display-matching test used. Pointer moves were
correct, but the button press landed roughly 350 px below the pointer and a
drag selected to the bottom of the Terminal. The cause was the `enigo` 0.6
macOS button path: it derives the event location from `NSEvent::mouseLocation`
(points) and subtracts `CGDisplayPixelsHigh` (pixels). Before a display-mode
change the two scales happened to agree; afterwards they did not, so the press
and release were posted at a different Y than the cursor the agent had just
moved. The macOS backend now posts `CGEvent` buttons itself at the coordinates
it already mapped, keeps a click counter for double and triple clicks, and
rebuilds the backend after a successful mode switch. The browser also reports
the decoded size from `requestVideoFrameCallback`, not only `resize`, so a
congestion-control downscale cannot leave the agent scaling pointers for the
previous resolution.

Verified on 0.2.4 source builds: the e2e runs on macOS and Windows assert that
the host cursor is within 4 px of the mapped click point, after a move to the
same point. In Brave at a 1325×698 viewer (1600×900 stream, pillarboxed),
clicking the macOS Terminal prompt and typing produced the command at the aimed
line, and a 320 px drag selected only the target line instead of running to the
bottom of the screen. On Windows the Tailscale window's Close button responded
and typing landed in Notepad (`Ln 1, Col 9`).
