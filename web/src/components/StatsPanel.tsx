import { createSignal, onSettled } from "solid-js";

import { StatsCollector, type StreamStats } from "../lib/stats";

interface StatsPanelProps {
  peerConnection: RTCPeerConnection | null;
}

export function StatsPanel(props: StatsPanelProps) {
  const [stats, setStats] = createSignal<StreamStats | null>(null);

  onSettled(() => {
    const collector = new StatsCollector();
    let cancelled = false;

    const tick = async () => {
      const peerConnection = props.peerConnection;
      if (!peerConnection || peerConnection.connectionState === "closed") {
        return;
      }

      try {
        const next = await collector.sample(peerConnection);
        if (!cancelled && next) {
          setStats(next);
        }
      } catch {
        // `getStats` can reject while the connection is tearing down.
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
    </aside>
  );
}
