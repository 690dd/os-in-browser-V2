import { describe, expect, it } from "vitest";

import { StatsCollector } from "./stats";

function makeReport(records: Record<string, unknown>): RTCStatsReport {
  return {
    forEach(callback: (value: unknown, key: string, parent: RTCStatsReport) => void) {
      for (const [key, value] of Object.entries(records)) {
        callback(value, key, this as unknown as RTCStatsReport);
      }
    },
  } as unknown as RTCStatsReport;
}

function makePeerConnection(reports: RTCStatsReport[]): RTCPeerConnection {
  let index = 0;
  return {
    getStats: async () => {
      const report = reports[Math.min(index, reports.length - 1)];
      index += 1;
      return report;
    },
  } as unknown as RTCPeerConnection;
}

const inbound = (bytesReceived: number, timestamp: number) => ({
  id: "inbound-video",
  type: "inbound-rtp",
  kind: "video",
  timestamp,
  bytesReceived,
  packetsReceived: 990,
  packetsLost: 10,
  frameWidth: 1920,
  frameHeight: 1080,
  framesPerSecond: 59.9,
  jitter: 0.004,
  codecId: "codec-h264",
});

const codec = {
  id: "codec-h264",
  type: "codec",
  mimeType: "video/H264",
};

const candidatePair = {
  id: "pair",
  type: "candidate-pair",
  state: "succeeded",
  nominated: true,
  currentRoundTripTime: 0.012,
};

describe("StatsCollector", () => {
  it("derives bitrate from consecutive samples", async () => {
    const collector = new StatsCollector();
    const peerConnection = makePeerConnection([
      makeReport({
        "inbound-video": inbound(1_000_000, 1_000),
        "codec-h264": codec,
        pair: candidatePair,
      }),
      makeReport({
        "inbound-video": inbound(1_125_000, 2_000),
        "codec-h264": codec,
        pair: candidatePair,
      }),
    ]);

    const first = await collector.sample(peerConnection);
    expect(first?.bitrateKbps).toBe(0);

    const second = await collector.sample(peerConnection);
    expect(second).toMatchObject({
      width: 1920,
      height: 1080,
      bitrateKbps: 1000,
      packetLossPercent: 1,
      rttMs: 12,
      codec: "H264",
    });
    expect(second?.jitterMs).toBeCloseTo(4);
  });

  it("returns null when no inbound video record exists", async () => {
    const collector = new StatsCollector();
    const peerConnection = makePeerConnection([makeReport({ pair: candidatePair })]);
    expect(await collector.sample(peerConnection)).toBeNull();
  });

  it("reports the selected candidate pair, not a stale nominated one", async () => {
    const collector = new StatsCollector();
    const peerConnection = makePeerConnection([
      makeReport({
        "inbound-video": inbound(1_000_000, 1_000),
        "codec-h264": codec,
        // Stale pair from an ICE check with a much worse round trip.
        "pair-stale": {
          id: "pair-stale",
          type: "candidate-pair",
          state: "succeeded",
          nominated: true,
          currentRoundTripTime: 0.78,
          bytesReceived: 10,
          bytesSent: 10,
          packetsReceived: 1,
        },
        "pair-selected": {
          ...candidatePair,
          id: "pair-selected",
          currentRoundTripTime: 0.226,
          bytesReceived: 90_000,
          bytesSent: 4_000,
          packetsReceived: 180,
        },
        transport: {
          id: "transport",
          type: "transport",
          selectedCandidatePairId: "pair-selected",
        },
      }),
    ]);

    expect((await collector.sample(peerConnection))?.rttMs).toBeCloseTo(226);
  });

  it("describes the media path from the selected candidate pair", async () => {
    const collector = new StatsCollector();
    const peerConnection = makePeerConnection([
      makeReport({
        "inbound-video": inbound(1_000_000, 1_000),
        "codec-h264": codec,
        "pair-selected": {
          ...candidatePair,
          id: "pair-selected",
          localCandidateId: "local",
          remoteCandidateId: "remote",
          availableOutgoingBitrate: 2_400_000,
        },
        "local": {
          id: "local",
          type: "local-candidate",
          candidateType: "host",
          protocol: "udp",
        },
        "remote": {
          id: "remote",
          type: "remote-candidate",
          candidateType: "srflx",
          protocol: "udp",
        },
        transport: {
          id: "transport",
          type: "transport",
          selectedCandidatePairId: "pair-selected",
        },
      }),
    ]);

    expect((await collector.sample(peerConnection))?.path).toEqual({
      localCandidateType: "host",
      remoteCandidateType: "srflx",
      protocol: "udp",
      relayed: false,
      availableOutgoingBitrateKbps: 2400,
    });
  });

  it("flags a relayed path and unknown candidates", async () => {
    const collector = new StatsCollector();
    const peerConnection = makePeerConnection([
      makeReport({
        "inbound-video": inbound(1_000_000, 1_000),
        "codec-h264": codec,
        "pair-selected": {
          ...candidatePair,
          id: "pair-selected",
          localCandidateId: "local",
          remoteCandidateId: "remote",
        },
        "local": {
          id: "local",
          type: "local-candidate",
          candidateType: "relay",
          protocol: "tcp",
        },
        "remote": {
          id: "remote",
          type: "remote-candidate",
          candidateType: "bogus",
        },
        transport: {
          id: "transport",
          type: "transport",
          selectedCandidatePairId: "pair-selected",
        },
      }),
    ]);

    expect((await collector.sample(peerConnection))?.path).toMatchObject({
      localCandidateType: "relay",
      remoteCandidateType: "unknown",
      protocol: "tcp",
      relayed: true,
      availableOutgoingBitrateKbps: 0,
    });
  });
});
