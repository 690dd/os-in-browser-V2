# Building from source

The agent needs GStreamer **1.28.x** development headers and the Rust toolchain.
The client needs Node.js. The GitHub Actions workflows build all three
platforms; this document is the manual equivalent.

## Versions

| Component | Version |
| --- | --- |
| Rust | 1.93 or newer (edition 2024) |
| GStreamer | 1.28.x (1.28.9 bundles for Windows/macOS; distro packages on Linux) |
| `gstreamer-rs` | 0.25.4 |
| `gst-plugin-webrtc` | 0.15.4 |
| Node.js | 22.12 or newer |
| npm | 10 or newer |

The agent is pinned to `gstreamer-rs` 0.25, which corresponds to GStreamer 1.28.
Building against an older GStreamer fails at compile time because the crate
enables the `v1_28` API.

## Linux

Debian / Ubuntu:

```bash
sudo apt update
sudo apt install \
  build-essential pkg-config \
  libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
  libgstreamer-plugins-bad1.0-dev \
  gstreamer1.0-plugins-base gstreamer1.0-plugins-good \
  gstreamer1.0-plugins-bad gstreamer1.0-libav gstreamer1.0-x \
  gstreamer1.0-nice \
  libnice-dev libx11-dev libxkbcommon-dev
```

Fedora:

```bash
sudo dnf install \
  gcc gcc-c++ make pkgconf-pkg-config \
  gstreamer1-devel gstreamer1-plugins-base-devel \
  gstreamer1-plugins-good gstreamer1-plugins-bad-free \
  gstreamer1-plugins-bad-free-devel libnice-devel \
  libX11-devel libxkbcommon-devel
```

Capture uses `ximagesrc`, so the agent must run inside an X11 session. On a
Wayland desktop, run it under XWayland.

Build:

```bash
cargo build --release -p osib-agent
```

## Windows

1. Install the GStreamer **1.28 MSVC x86_64** installer from
   <https://gstreamer.freedesktop.org/download/>. Since 1.28 the installer is a
   single Inno Setup bundle; select the *Runtime and development headers*
   (`devel`) component. For an unattended install:

   ```powershell
   .\gstreamer-1.0-msvc-x86_64-1.28.9.exe /TYPE=devel /DIR=C:\gstreamer\1.0\msvc_x86_64
   ```

2. Open a new shell so the installer's environment variables are visible.
3. Verify the runtime:

   ```powershell
   gst-launch-1.0.exe --version
   ```

4. Install `pkg-config` (for example `choco install pkgconfiglite`) and make
   sure it can find the development files:

   ```powershell
   $env:PKG_CONFIG_PATH = "C:\gstreamer\1.0\msvc_x86_64\lib\pkgconfig"
   ```

5. Build with the MSVC toolchain:

   ```powershell
   cargo build --release -p osib-agent
   ```

If `d3d11screencapturesrc` or `d3d11download` is unavailable, the agent falls
back to `gdiscreencapsrc`. Both are part of the GStreamer Windows bundles.

## macOS

1. Install the GStreamer runtime and development packages:

   ```bash
   sudo installer -pkg gstreamer-1.0-1.28.9-universal.pkg -target /
   sudo installer -pkg gstreamer-1.0-devel-1.28.9-universal.pkg -target /
   ```

2. Export the build and runtime paths:

   ```bash
   export PKG_CONFIG_PATH="/Library/Frameworks/GStreamer.framework/Versions/1.0/lib/pkgconfig"
   export DYLD_FALLBACK_LIBRARY_PATH="/Library/Frameworks/GStreamer.framework/Versions/1.0/lib"
   export GST_PLUGIN_SYSTEM_PATH="/Library/Frameworks/GStreamer.framework/Versions/1.0/lib/gstreamer-1.0"
   ```

3. Build:

   ```bash
   cargo build --release -p osib-agent
   ```

4. Grant **Screen Recording** and **Accessibility** permissions to the terminal
   or the packaged app that launches the agent. Without them, capture is black
   and input is ignored.

5. The official installer ships `vtenc_h264`, `vtenc_h264_hw` and `x264enc`.
   Real Macs use VideoToolbox. In a VM where VideoToolbox cannot open a session
   demote both features with
   `GST_PLUGIN_FEATURE_RANK=vtenc_h264:0,vtenc_h264_hw:0` and start the agent
   with `--codecs h264`; `webrtcsink` then streams H.264 through `x264enc`.

## Client

```bash
npm --prefix web ci
npm --prefix web run typecheck
npm --prefix web test
npm --prefix web run build
```

The build output is `web/dist`. The agent serves it directly, or you can pass
`--web-root` to point at a different directory.

## Running from the repository

```bash
cargo run -p osib-agent -- --web-root web/dist
```

For client development, run Vite in a second terminal:

```bash
npm --prefix web run dev
```

Vite proxies `/api` and `/webrtc` to `http://127.0.0.1:8080`, so the agent must
already be running.

## GitHub Actions

`.github/workflows/ci.yml` runs:

- the client type check, unit tests, and production build on Ubuntu;
- the agent build on Ubuntu, Windows, and macOS;
- packaging of the binary with `web/dist` as a runnable archive.

Linux CI uses the distro GStreamer 1.28.x packages. Windows and macOS CI install
the official 1.28.9 bundles. The patch release difference is intentional: the
Linux distribution packages are the supported path, and the API level is the
same.

`.github/workflows/release.yml` runs on a tag and attaches the three archives to
a GitHub release.
