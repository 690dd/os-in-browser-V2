# Tailscale deployment

OS in Browser is designed to be reachable only from your own tailnet. The agent
listens on loopback; Tailscale Serve terminates TLS and proxies to it.

## Prerequisites

- Tailscale installed and logged in on the host.
- Tailscale installed and logged in on every device that will open the client.
- HTTPS certificates enabled for the tailnet (admin console → DNS → Enable
  HTTPS, the default on new tailnets). Serve cannot issue a certificate
  otherwise, and the browser needs a secure context for WebCodecs.

## Streaming a GitHub Actions runner

The primary target is a runner, not a workstation. `.github/workflows/stream.yml`
does the whole deployment on `workflow_dispatch`:

1. installs the display and GStreamer runtime packages,
2. downloads the Linux release asset (or builds from source if none exists),
3. starts `Xvfb`, `openbox` and a terminal,
4. starts the agent on `:99`,
5. joins the tailnet as an ephemeral `osib-<run id>` node,
6. runs `tailscale serve --bg --https=443 http://127.0.0.1:8080`,
7. prints the `https://…ts.net/` URL in the step summary.

Requirements and behaviour:

- One credential, stored as repository secrets:
  - `TS_OAUTH_CLIENT_ID` and `TS_OAUTH_SECRET` for a Tailscale **OAuth client**
    with the writable `auth_keys` scope, or
  - `TS_AUTHKEY` with an **ephemeral** auth key.

  Either way, give it `tag:osib-runner` and add that tag to `tagOwners` in the
  policy file, so the nodes it creates are tagged and an ACL can scope them.
- Nodes created by the action are ephemeral and preapproved: the node
  disappears from the tailnet when the job ends, so a stale machine list cannot
  accumulate.
- The join step passes `statedir: /tmp/tailscale-state`. The action's default
  is in-memory state, whose daemon has no var root and refuses to issue HTTPS
  certificates (`500: no TailscaleVarRoot`).
- HTTPS certificates must be enabled for the tailnet, otherwise `tailscale
  cert` reports `your Tailscale account does not support getting TLS certs` and
  `tailscale serve --https` waits for a certificate that never arrives.
- `dry_run: true` runs steps 1–4 only, which is how the boot time is measured
  without touching the tailnet.
- The job stops after `minutes` (default 60). Re-dispatch to get a new runner.

Scope access with a grant such as:

```jsonc
{
  "grants": [
    { "src": ["autogroup:member"], "dst": ["tag:osib-runner"], "ip": ["tcp:443"] }
  ]
}
```

## Start the agent

```bash
./osib-agent --web-root web/dist
```

By default it listens on `127.0.0.1:8080`. Verify it locally:

```bash
curl -fsS http://127.0.0.1:8080/healthz
```

## Publish it with Tailscale Serve

```bash
tailscale serve --bg --https=443 http://127.0.0.1:8080
tailscale serve status
```

Open the printed `https://<host>.<your-tailnet>.ts.net/` URL from another
device on the tailnet.

`--bg` keeps the rule active after the command exits. `tailscale serve` stores
the configuration on the host; it does not need a separate service.

### Use a different port

If something else already owns 443:

```bash
tailscale serve --bg --https=8443 http://127.0.0.1:8080
```

Then open `https://<host>.<your-tailnet>.ts.net:8443/`.

### Stop serving

```bash
tailscale serve --https=443 off
```

## Access control

Tailscale Serve inherits the tailnet's access rules. To limit the desktop to a
specific user or device tag, add a grant in your tailnet policy file. For
example, to allow only devices tagged `tag:desktop-viewers` to reach the host
tagged `tag:desktop-host` on 443:

```jsonc
{
  "grants": [
    {
      "src": ["tag:desktop-viewers"],
      "dst": ["tag:desktop-host"],
      "ip": ["tcp:443"]
    }
  ]
}
```

The agent itself has no application-level authentication in v1. Treat the
tailnet policy as the authentication boundary.

## Why not Funnel?

Tailscale Funnel publishes a service to the public internet. That would expose
an unauthenticated remote-desktop endpoint to anyone with the URL. Do not use
Funnel for this project unless you add authentication in front of it.

## Troubleshooting

### The page loads but the video never starts

- Check `tailscale serve status` and confirm the rule points at the right port.
- Open the browser console; a failed `/webrtc` WebSocket usually means the agent
  is not running or the proxy target is wrong.
- Confirm the agent logs show `HTTP server listening` and no pipeline error.

### `tailscale serve` reports a certificate error

HTTPS certificates must be enabled for the tailnet. Run `tailscale cert` once
for the host to provision the certificate, or enable HTTPS in the admin console.

### The connection works locally but not from another device

- Confirm both devices are on the same tailnet: `tailscale status`.
- Check that the tailnet policy allows the connection.
- Confirm the URL uses the `ts.net` name, not `localhost`.

### Video is black on Linux

`ximagesrc` captures the contents of mapped windows, not the root background
pixmap. A bare `Xvfb` screen with only `xsetroot` therefore streams black. Start
a window manager and at least one client window before the agent, as
`stream.yml` does (`openbox` + `xterm`).

### Video is black on macOS

Grant Screen Recording permission to the terminal or packaged app that runs the
agent, then restart it. macOS does not apply the permission to an already
running process.

### Input is ignored on macOS

Grant Accessibility permission to the same process. Without it, `enigo` cannot
post keyboard or mouse events.
