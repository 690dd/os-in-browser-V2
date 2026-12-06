/**
 * Minimal structural types for the parts of `gstwebrtc-api` this client uses.
 *
 * The package ships JSDoc-derived declarations with a very small public
 * surface, so the shapes are declared here instead of reaching into package
 * internals.
 */

export interface PeerLike {
  id: string;
  meta: Record<string, unknown>;
}

export interface RemoteControllerLike {
  attachVideoElement(element: HTMLVideoElement | null): void;
  close(): void;
}

export interface ConsumerSessionLike extends EventTarget {
  readonly state: number;
  readonly streams: MediaStream[];
  readonly remoteController: RemoteControllerLike | null;
  readonly rtcPeerConnection: RTCPeerConnection | undefined;
  connect(): boolean;
  close(): void;
}

export interface ConnectionListenerLike {
  connected(clientId: string): void;
  disconnected(): void;
}

export interface PeerListenerLike {
  producerAdded?(producer: PeerLike): void;
  producerRemoved?(producer: PeerLike): void;
}

export interface GstWebRTCAPILike {
  registerConnectionListener(listener: ConnectionListenerLike): boolean;
  unregisterAllConnectionListeners(): void;
  registerPeerListener(listener: PeerListenerLike): boolean;
  unregisterAllPeerListeners(): void;
  getAvailableProducers(): PeerLike[];
  createConsumerSession(producerId: string): ConsumerSessionLike | null;
}

export interface GstWebRTCConfigLike {
  meta: Record<string, unknown>;
  signalingServerUrl: string;
  reconnectionTimeout: number;
  webrtcConfig: RTCConfiguration;
}

/** Mirrors `SessionState` from `gstwebrtc-api`. */
export const SessionState = {
  idle: 0,
  connecting: 1,
  streaming: 2,
  closed: 3,
} as const;
