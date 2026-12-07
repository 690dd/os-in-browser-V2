import { createSignal, onSettled, Show } from "solid-js";

import { StatsCollector, type StreamStats } from "../lib/stats";

interface StatsPanelProps {
  peerConnection: RTCPeerConnection | null;
}

/** Above this round-trip time the path is almost certainly a relayed one. */
const HIGH_LATENCY_MS = 150;

interface ConnectionWarning {
  level: "warn";
  text: string;
}

export function StatsPanel(props: StatsPanelProps) {
  const [stats, setStats] = createSignal<StreamStats | null>(null);

  onSettled(() => {
    let collector = new StatsCollector();
    let current: RTCPeerConnection | null = null;
    let sampling = false;
    let cancelled = false;

    const tick = async () => {
      const peerConnection = props.peerConnection;
      if (!peerConnection || peerConnection.connectionState === "closed" || sampling) {
        return;
      }

      if (peerConnection !== current) {
        // A reconnect replaces the peer connection and resets its counters.
        current = peerConnection;
        collector = new StatsCollector();
        collector.reset();
      }

      sampling = true;
      try {
        const next = await collector.sample(peerConnection);
        if (!cancelled && next) {
          setStats(next);
        }
      } catch {
        // `getStats` can reject while the connection is tearing down.
      } finally {
        sampling = false;
      }
    };

    void tick();
    const timer = window.setInterval(tick, 1000);

    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  });

  const value = (read: (stats: StreamStats) => string, fallback = "—") => {
    const current = stats();
    return current ? read(current) : fallback;
  };

  const pathLabel = () => {
    const path = stats()?.path;
    if (!path) {
      return "—";
    }

    const protocol = path.protocol === "unknown" ? "" : ` · ${path.protocol.toUpperCase()}`;
    return `${path.localCandidateType} → ${path.remoteCandidateType}${protocol}`;
  };

  const capacityLabel = () => {
    const kbps = stats()?.path?.availableOutgoingBitrateKbps ?? 0;
    return kbps > 0 ? `${kbps} kbit/s` : "—";
  };

  const warning = (): ConnectionWarning | null => {
    const current = stats();
    if (!current) {
      return null;
    }

    if (current.path?.relayed) {
      return {
        level: "warn",
        text: "Media is relayed through a TURN server; every input event costs an extra round trip.",
      };
    }

    if (current.rttMs >= HIGH_LATENCY_MS) {
      return {
        level: "warn",
        text:
          `High-latency path (${current.rttMs.toFixed(0)} ms). If the peers are not on the ` +
          "same network, Tailscale is relaying media over DERP, so clicks and keypresses " +
          "lag by about one round trip.",
      };
    }

    return null;
  };

  return (
    <aside class="stats">
      <div class="stats-row">
        <span class="stats-key">Resolution</span>
        <span class="stats-value">
          {value((s) => `${s.width}×${s.height}`)}
        </span>
      </div>
      <div class="stats-row">
        <span class="stats-key">Frame rate</span>
        <span class="stats-value">{value((s) => `${s.fps.toFixed(0)} fps`)}</span>
      </div>
      <div class="stats-row">
        <span class="stats-key">Bitrate</span>
        <span class="stats-value">{value((s) => `${s.bitrateKbps} kbit/s`)}</span>
      </div>
      <div class="stats-row">
        <span class="stats-key">Round trip</span>
        <span class="stats-value">{value((s) => `${s.rttMs.toFixed(1)} ms`)}</span>
      </div>
      <div class="stats-row">
        <span class="stats-key">Jitter</span>
        <span class="stats-value">{value((s) => `${s.jitterMs.toFixed(1)} ms`)}</span>
      </div>
      <div class="stats-row">
        <span class="stats-key">Packet loss</span>
        <span class="stats-value">{value((s) => `${s.packetLossPercent.toFixed(2)} %`)}</span>
      </div>
      <div class="stats-row">
        <span class="stats-key">Codec</span>
        <span class="stats-value">{value((s) => s.codec || "unknown", "—")}</span>
      </div>
      <div class="stats-row">
        <span class="stats-key">Path</span>
        <span class="stats-value">{value(pathLabel)}</span>
      </div>
      <div class="stats-row">
        <span class="stats-key">Capacity</span>
        <span class="stats-value">{value(capacityLabel)}</span>
      </div>
      <Show when={warning()}>
        {(message) => <p class={`stats-note stats-note-${message().level}`}>{message().text}</p>}
      </Show>
    </aside>
  );
}
