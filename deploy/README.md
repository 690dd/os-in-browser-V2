# Deployment helpers

## Linux: systemd user service

1. Install the binary and the web client:

   ```bash
   install -Dm755 target/release/osib-agent ~/.local/bin/osib-agent
   mkdir -p ~/.local/share/osib
   cp -r web/dist ~/.local/share/osib/web
   ```

2. Install the unit:

   ```bash
   install -Dm644 deploy/osib-agent.service ~/.config/systemd/user/osib-agent.service
   systemctl --user daemon-reload
   systemctl --user enable --now osib-agent.service
   ```

3. Check the logs:

   ```bash
   journalctl --user -u osib-agent -f
   ```

4. Publish it to the tailnet:

   ```bash
   tailscale serve --bg --https=443 http://127.0.0.1:8080
   ```

The unit assumes an X11 session (`DISPLAY=:0`). Adjust `DISPLAY` and
`XAUTHORITY` if your session uses different values. On a Wayland desktop the
agent still needs XWayland for `ximagesrc` and for the `enigo` X11 backend.

## Windows

Run the agent from a shell where `gst-launch-1.0.exe --version` works:

```powershell
.\osib-agent.exe --web-root .\web
```

To start it automatically, create a Task Scheduler entry that runs at logon in
the interactive session. A Windows service runs in session 0 and cannot capture
the interactive desktop.

## macOS

Run the agent from a terminal, or wrap it in a minimal `.app` bundle so that
Screen Recording and Accessibility permissions can be granted to a stable
bundle identifier. A plain binary launched from a terminal inherits the
terminal's permissions.

```bash
./osib-agent --web-root ./web
```
