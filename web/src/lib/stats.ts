export interface StreamStats {
  width: number;
  height: number;
  fps: number;
  bitrateKbps: number;
  packetLossPercent: number;
  jitterMs: number;
  rttMs: number;
  codec: string;
}

type StatsRecord = Record<string, unknown>;

/**
 * Turns `RTCPeerConnection.getStats()` output into the small set of numbers
 * shown in the stats panel. Bitrate is derived from the delta between samples.
 */
export class StatsCollector {
  private lastBytes = 0;
  private lastTimestamp = 0;

  async sample(peerConnection: RTCPeerConnection): Promise<StreamStats | null> {
    const report = await peerConnection.getStats();
    const records = new Map<string, StatsRecord>();

    report.forEach((value) => {
      const record = value as StatsRecord;
      if (typeof record.id === "string") {
        records.set(record.id, record);
      }
    });

    let inbound: StatsRecord | undefined;
    for (const record of records.values()) {
      if (record.type === "inbound-rtp" && record.kind === "video") {
        inbound = record;
        break;
      }
    }

    if (!inbound) {
      return null;
    }

    const timestamp = toNumber(inbound.timestamp);
    const bytesReceived = toNumber(inbound.bytesReceived);

    let bitrateKbps = 0;
    if (
      this.lastTimestamp > 0 &&
      timestamp > this.lastTimestamp &&
      bytesReceived >= this.lastBytes
    ) {
      const elapsedSeconds = (timestamp - this.lastTimestamp) / 1000;
      bitrateKbps = ((bytesReceived - this.lastBytes) * 8) / 1000 / elapsedSeconds;
    }

    this.lastTimestamp = timestamp;
    this.lastBytes = bytesReceived;

    const packetsReceived = toNumber(inbound.packetsReceived);
    const packetsLost = toNumber(inbound.packetsLost);
    const totalPackets = packetsReceived + packetsLost;
    const packetLossPercent = totalPackets > 0 ? (packetsLost / totalPackets) * 100 : 0;

    const codecId = typeof inbound.codecId === "string" ? inbound.codecId : "";
    const mimeType = codecId ? records.get(codecId)?.mimeType : undefined;

    return {
      width: toNumber(inbound.frameWidth),
      height: toNumber(inbound.frameHeight),
      fps: toNumber(inbound.framesPerSecond),
      bitrateKbps: Math.max(0, Math.round(bitrateKbps)),
      packetLossPercent: Math.max(0, packetLossPercent),
      jitterMs: toNumber(inbound.jitter) * 1000,
      rttMs: findRoundTripTime(records) * 1000,
      codec: typeof mimeType === "string" ? mimeType.replace(/^video\//i, "").toUpperCase() : "",
    };
  }
}

function findRoundTripTime(records: Map<string, StatsRecord>): number {
  // Prefer the pair the transport actually selected; other candidate pairs can
  // still report a round-trip time from ICE checks, and picking one of those
  // shows a stale, otherwise meaningless number.
  for (const record of records.values()) {
    if (record.type !== "transport") {
      continue;
    }

    const selectedId =
      typeof record.selectedCandidatePairId === "string"
        ? record.selectedCandidatePairId
        : "";
    if (!selectedId) {
      continue;
    }

    const rtt = toNumber(records.get(selectedId)?.currentRoundTripTime);
    if (rtt > 0) {
      return rtt;
    }
  }

  // Fall back to the nominated pair carrying the most traffic.
  let best = 0;
  let bestScore = -1;

  for (const record of records.values()) {
    if (record.type !== "candidate-pair" || record.nominated !== true) {
      continue;
    }

    const rtt = toNumber(record.currentRoundTripTime);
    if (rtt <= 0) {
      continue;
    }

    const score =
      toNumber(record.bytesReceived) +
      toNumber(record.bytesSent) +
      toNumber(record.packetsReceived);

    if (score > bestScore) {
      bestScore = score;
      best = rtt;
    }
  }

  return best;
}

function toNumber(value: unknown): number {
  return typeof value === "number" && Number.isFinite(value) ? value : 0;
}
