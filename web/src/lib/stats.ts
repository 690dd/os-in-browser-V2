export type CandidateType = "host" | "srflx" | "prflx" | "relay" | "unknown";
export type TransportProtocol = "udp" | "tcp" | "unknown";

/**
 * The ICE path the media actually takes, as reported by `getStats()`.
 *
 * WebRTC only sees the candidate pair it selected. When both peers are on a
 * Tailscale tailnet the pair is usually `host` → `host` over UDP even when
 * Tailscale relays the packets through DERP, because the relay is transparent
 * to WebRTC. A `relay` candidate means an actual TURN relay; a high round-trip
 * time on a host pair is the only WebRTC-visible hint that DERP is in use.
 */
export interface ConnectionPath {
  localCandidateType: CandidateType;
  remoteCandidateType: CandidateType;
  protocol: TransportProtocol;
  relayed: boolean;
  /** Congestion-controller estimate for the selected pair, in kbit/s. */
  availableOutgoingBitrateKbps: number;
}

export interface StreamStats {
  width: number;
  height: number;
  fps: number;
  bitrateKbps: number;
  packetLossPercent: number;
  jitterMs: number;
  rttMs: number;
  codec: string;
  path: ConnectionPath | null;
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
      path: describeConnectionPath(records),
    };
  }

  /**
   * Forget the previous bitrate sample.
   *
   * Byte counters restart at zero when the peer connection is replaced; keeping
   * the old baseline would otherwise report a nonsensical bitrate for one tick.
   */
  reset(): void {
    this.lastBytes = 0;
    this.lastTimestamp = 0;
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

function describeConnectionPath(records: Map<string, StatsRecord>): ConnectionPath | null {
  const pair = findSelectedCandidatePair(records);
  if (!pair) {
    return null;
  }

  const local = candidateRecord(records, pair.localCandidateId);
  const remote = candidateRecord(records, pair.remoteCandidateId);
  const localCandidateType = toCandidateType(local?.candidateType);
  const remoteCandidateType = toCandidateType(remote?.candidateType);

  return {
    localCandidateType,
    remoteCandidateType,
    protocol: toTransportProtocol(local?.protocol ?? remote?.protocol),
    relayed: localCandidateType === "relay" || remoteCandidateType === "relay",
    availableOutgoingBitrateKbps: Math.max(
      0,
      Math.round(toNumber(pair.availableOutgoingBitrate) / 1000),
    ),
  };
}

function findSelectedCandidatePair(records: Map<string, StatsRecord>): StatsRecord | undefined {
  for (const record of records.values()) {
    if (record.type !== "transport") {
      continue;
    }

    const selectedId =
      typeof record.selectedCandidatePairId === "string"
        ? record.selectedCandidatePairId
        : "";
    const pair = selectedId ? records.get(selectedId) : undefined;
    if (pair?.type === "candidate-pair") {
      return pair;
    }
  }

  // Fall back to the nominated pair carrying the most traffic.
  let best: StatsRecord | undefined;
  let bestScore = -1;

  for (const record of records.values()) {
    if (record.type !== "candidate-pair" || record.nominated !== true) {
      continue;
    }

    const score =
      toNumber(record.bytesReceived) +
      toNumber(record.bytesSent) +
      toNumber(record.packetsReceived);

    if (score > bestScore) {
      bestScore = score;
      best = record;
    }
  }

  return best;
}

function candidateRecord(records: Map<string, StatsRecord>, id: unknown): StatsRecord | undefined {
  if (typeof id !== "string" || !id) {
    return undefined;
  }

  const record = records.get(id);
  return record?.type === "local-candidate" || record?.type === "remote-candidate"
    ? record
    : undefined;
}

function toCandidateType(value: unknown): CandidateType {
  return value === "host" || value === "srflx" || value === "prflx" || value === "relay"
    ? value
    : "unknown";
}

function toTransportProtocol(value: unknown): TransportProtocol {
  const protocol = typeof value === "string" ? value.toLowerCase() : "";
  return protocol === "udp" || protocol === "tcp" ? protocol : "unknown";
}

function toNumber(value: unknown): number {
  return typeof value === "number" && Number.isFinite(value) ? value : 0;
}
