import GstWebRTCAPI from "gstwebrtc-api";
import { createSignal } from "solid-js";

import {
  SessionState,
  type ConsumerSessionLike,
  type GstWebRTCAPILike,
  type GstWebRTCConfigLike,
  type RemoteControllerLike,
} from "./types";

export type SessionStatus = "connecting" | "waiting" | "streaming" | "error";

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
      setPeerConnection(created.rtcPeerConnection ?? null);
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
    if (api) {
      return;
    }

    disposed = false;

    const config: GstWebRTCConfigLike = {
      meta: { name: `osib-browser-${Date.now()}` },
      signalingServerUrl: signalingUrl(),
      reconnectionTimeout: 2500,
      // Tailscale already provides NAT traversal, so public STUN servers only
      // add startup latency and leak the client's address to third parties.
      webrtcConfig: { iceServers: [], bundlePolicy: "max-bundle" },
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
