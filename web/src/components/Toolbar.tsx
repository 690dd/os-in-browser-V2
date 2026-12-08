import { Show } from "solid-js";

import type { HostInfo } from "../lib/api";
import type { SessionStatus } from "../lib/session";

interface ToolbarProps {
  visible: boolean;
  status: SessionStatus;
  info: HostInfo | null;
  muted: boolean;
  statsOpen: boolean;
  ctrlAsCmd: boolean;
  ctrlAsCmdSupported: boolean;
  onToggleMute: () => void;
  onToggleStats: () => void;
  onToggleCtrlAsCmd: () => void;
  onReconnect: () => void;
  onFullscreen: () => void;
}

const STATUS_LABELS: Record<SessionStatus, string> = {
  connecting: "Connecting",
  waiting: "Waiting for host",
  streaming: "Live",
  error: "Disconnected",
};

export function Toolbar(props: ToolbarProps) {
  const hostLabel = () => {
    const info = props.info;
    if (!info) {
      return "OS in Browser";
    }

    return `${info.os} · ${info.arch} · ${info.gstreamer}`;
  };

  return (
    <header class={`toolbar ${props.visible ? "is-visible" : ""}`}>
      <div class={`status status-${props.status}`}>
        <span class="status-dot" />
        <span class="status-label">{STATUS_LABELS[props.status]}</span>
      </div>

      <div class="host" title={hostLabel()}>
        <Show when={props.info} fallback={<span>OS in Browser</span>}>
          {(info) => (
            <>
              <span class="host-name">{info().hostname}</span>
              <span class="host-meta">{hostLabel()}</span>
            </>
          )}
        </Show>
      </div>

      <div class="actions">
        <Show when={props.status === "error" || props.status === "waiting"}>
          <button type="button" class="icon-button" title="Reconnect" onClick={props.onReconnect}>
            <ReconnectIcon />
          </button>
        </Show>

        <button
          type="button"
          class="icon-button"
          title={props.muted ? "Unmute" : "Mute"}
          aria-pressed={props.muted ? "true" : "false"}
          onClick={props.onToggleMute}
        >
          <Show when={props.muted} fallback={<SoundOnIcon />}>
            <SoundOffIcon />
          </Show>
        </button>

        <button
          type="button"
          class={`icon-button ${props.statsOpen ? "is-active" : ""}`}
          title="Connection statistics"
          aria-pressed={props.statsOpen ? "true" : "false"}
          onClick={props.onToggleStats}
        >
          <StatsIcon />
        </button>

        <Show when={props.ctrlAsCmdSupported}>
          <button
            type="button"
            class={`icon-button ${props.ctrlAsCmd ? "is-active" : ""}`}
            title={
              props.ctrlAsCmd
                ? "Control sends Command (⌘). Click to send Control instead."
                : "Control sends Control. Click to send Command (⌘) instead."
            }
            aria-pressed={props.ctrlAsCmd ? "true" : "false"}
            onClick={props.onToggleCtrlAsCmd}
          >
            <CommandIcon />
          </button>
        </Show>

        <button type="button" class="icon-button" title="Fullscreen" onClick={props.onFullscreen}>
          <FullscreenIcon />
        </button>
      </div>
    </header>
  );
}

function ReconnectIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M20 11a8 8 0 1 0-2.3 6.7" />
      <path d="M20 5v6h-6" />
    </svg>
  );
}

function SoundOffIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M11 5 6 9H3v6h3l5 4V5Z" />
      <path d="m16 9 5 6" />
      <path d="m21 9-5 6" />
    </svg>
  );
}

function SoundOnIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M11 5 6 9H3v6h3l5 4V5Z" />
      <path d="M15.5 8.5a5 5 0 0 1 0 7" />
      <path d="M18.5 5.5a9 9 0 0 1 0 13" />
    </svg>
  );
}

function StatsIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M4 19V5" />
      <path d="M4 19h16" />
      <path d="m7 15 4-5 3 3 5-7" />
    </svg>
  );
}

function CommandIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M15 6v12a3 3 0 1 0 3-3H6a3 3 0 1 0 3 3V6a3 3 0 1 0-3 3h12a3 3 0 1 0-3-3" />
    </svg>
  );
}

function FullscreenIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M4 9V4h5" />
      <path d="M20 9V4h-5" />
      <path d="M4 15v5h5" />
      <path d="M20 15v5h-5" />
    </svg>
  );
}
