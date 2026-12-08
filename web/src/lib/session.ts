import GstWebRTCAPI from "gstwebrtc-api";
import { createSignal } from "solid-js";

import { reportWindow } from "./api";

import {
  SessionState,
  type ConsumerSessionLike,
  type GstWebRTCAPILike,
  type GstWebRTCConfigLike,
  type RemoteControllerLike,
} from "./types";

export type SessionStatus = "connecting" | "waiting" | "streaming" | "error";

/**
 * How long the receiver may hold a decoded frame before playing it out.
 *
 * The browser default is adaptive and tends to grow, which adds latency on top
 * of an already relayed path. The measured network jitter on the target
 * deployment is ~15 ms, so 60 ms absorbs a burst or two without the underruns
 * a zero target would cause. `playoutDelayHint` is the Chrome-specific
 * predecessor and is expressed in seconds.
 */
const JITTER_BUFFER_TARGET_MS = 60;

type ReceiverWithLatencyHints = RTCRtpReceiver & {
  jitterBufferTarget?: number | null;
  playoutDelayHint?: number | null;
};

/**
 * Ask the receiver to play frames out as soon as they are decoded.
 *
 * The first frame and every subsequent input round trip are gated by this
 * buffer, so lowering it is the cheapest client-side latency win. It is
 * applied to every receiver because the track arrives after the peer
 * connection is created.
 */
function preferLowLatencyPlayback(peerConnection: RTCPeerConnection) {
  const tune = () => {
    for (const receiver of peerConnection.getReceivers()) {
      const hinted = receiver as ReceiverWithLatencyHints;
      hinted.jitterBufferTarget = JITTER_BUFFER_TARGET_MS;
      hinted.playoutDelayHint = 0;
    }
  };

  peerConnection.addEventListener("track", tune);
  tune();
}

export interface Session {
  readonly status: () => SessionStatus;
  readonly stream: () => MediaStream | null;
  readonly controller: () => RemoteControllerLike | null;
  readonly peerConnection: () => RTCPeerConnection | null;
  readonly error: () => string | null;
  start(): void;
  stop(): void;
  reconnect(): void;
}

export function createSession(): Session {
  const [status, setStatus] = createSignal<SessionStatus>("connecting");
  const [stream, setStream] = createSignal<MediaStream | null>(null);
  const [controller, setController] = createSignal<RemoteControllerLike | null>(null);
  const [peerConnection, setPeerConnection] = createSignal<RTCPeerConnection | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  const [producerId, setProducerId] = createSignal<string | null>(null);

  let api: GstWebRTCAPILike | null = null;
  let session: ConsumerSessionLike | null = null;
  let disposed = false;
  let starting = false;

  function signalingUrl(): string {
    const protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
    return `${protocol}//${window.location.host}/webrtc`;
  }

  function clearSession() {
    const current = session;
    session = null;

    if (current) {
      try {
        current.close();
      } catch {
        // The session may already be closed.
      }
    }

    setStream(null);
    setController(null);
    setPeerConnection(null);
  }

  function connectTo(id: string) {
    if (!api || disposed) {
      return;
    }

    clearSession();

    let created: ConsumerSessionLike | null = null;
    let tuned = false;
    try {
      created = api.createConsumerSession(id);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "could not create a consumer session");
      setStatus("error");
      return;
    }

    if (!created) {
      setStatus("waiting");
      return;
    }

    session = created;
    setProducerId(id);
    setError(null);
    setStatus("connecting");

    created.addEventListener("stateChanged", () => {
      if (created.state === SessionState.streaming) {
        setStatus("streaming");
      }
    });

    created.addEventListener("streamsChanged", () => {
      const first = created.streams[0];
      if (first) {
        setStream(first);
        setStatus("streaming");
      }
    });

    created.addEventListener("remoteControllerChanged", () => {
      setController(created.remoteController ?? null);
    });

    created.addEventListener("rtcPeerConnectionChanged", () => {
      const peerConnection = created.rtcPeerConnection ?? null;
      setPeerConnection(peerConnection);

      if (peerConnection && !tuned) {
        tuned = true;
        preferLowLatencyPlayback(peerConnection);
      }
    });

    created.addEventListener("error", (event) => {
      const message = (event as ErrorEvent).message || "WebRTC session failed";
      setError(message);
      setStatus("error");
    });

    created.addEventListener("closed", () => {
      if (session !== created) {
        return;
      }

      session = null;
      setStream(null);
      setController(null);
      setPeerConnection(null);
      setStatus("waiting");
    });

    if (!created.connect()) {
      setError("could not start the WebRTC session");
      setStatus("error");
    }
  }

  function connectFirstProducer() {
    const producer = api?.getAvailableProducers()[0];
    if (producer) {
      connectTo(producer.id);
    }
  }

  function start() {
    if (api || starting) {
      return;
    }

    disposed = false;
    starting = true;

    // The agent matches the host display to this window before the first
    // frame. Wait for that one-shot switch to settle: a mode change racing the
    // first offer can leave the consumer at the old resolution for the whole
    // session, because the browser has no reason to renegotiate later.
    const reported = reportWindow(
      window.innerWidth,
      window.innerHeight,
      window.devicePixelRatio,
    ).catch(() => {
      // Older agents do not implement /api/window; connect anyway.
    });

    void Promise.race([
      reported,
      new Promise<void>((resolve) => window.setTimeout(resolve, 3000)),
    ]).finally(() => {
      starting = false;
      if (!disposed) {
        openSignalling();
      }
    });
  }

  function openSignalling() {
    if (api || disposed) {
      return;
    }

    const config: GstWebRTCConfigLike = {
      meta: { name: `osib-browser-${Date.now()}` },
      signalingServerUrl: signalingUrl(),
      reconnectionTimeout: 2500,
      // Tailscale already provides NAT traversal, so public STUN servers only
      // add startup latency and leak the client's address to third parties.
      // Pre-gather the host candidates so ICE can start as soon as the answer
      // arrives instead of after the first trickle.
      webrtcConfig: { iceServers: [], bundlePolicy: "max-bundle", iceCandidatePoolSize: 4 },
    };

    try {
      api = new GstWebRTCAPI(config) as unknown as GstWebRTCAPILike;
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "could not start the signalling client");
      setStatus("error");
      return;
    }

    api.registerConnectionListener({
      connected() {
        setStatus((current) => (current === "streaming" ? current : "waiting"));
        if (!session) {
          connectFirstProducer();
        }
      },
      disconnected() {
        setStatus("connecting");
      },
    });

    api.registerPeerListener({
      producerAdded(producer) {
        if (!session) {
          connectTo(producer.id);
        }
      },
      producerRemoved(producer) {
        if (producer.id === producerId()) {
          clearSession();
          setStatus("waiting");
        }
      },
    });
  }

  function stop() {
    disposed = true;
    clearSession();
    api?.unregisterAllConnectionListeners();
    api?.unregisterAllPeerListeners();
    api = null;
  }

  function reconnect() {
    clearSession();
    setStatus("waiting");
    connectFirstProducer();
  }

  return { status, stream, controller, peerConnection, error, start, stop, reconnect };
}
