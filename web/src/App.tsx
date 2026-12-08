import { createSignal, onSettled, Show } from "solid-js";

import { StatsPanel } from "./components/StatsPanel";
import { Toolbar } from "./components/Toolbar";
import { Viewer } from "./components/Viewer";
import { getHostInfo, setKeyboardPreference, type HostInfo } from "./lib/api";
import {
  initialCtrlAsCmd,
  isAppleClient,
  readStoredCtrlAsCmd,
  storeCtrlAsCmd,
} from "./lib/keyboard";
import { createSession } from "./lib/session";

const CHROME_TIMEOUT_MS = 3000;

export default function App() {
  const session = createSession();
  const [info, setInfo] = createSignal<HostInfo | null>(null);
  const [statsOpen, setStatsOpen] = createSignal(false);
  const [muted, setMuted] = createSignal(true);
  const [chromeVisible, setChromeVisible] = createSignal(true);
  const [ctrlAsCmd, setCtrlAsCmd] = createSignal(false);
  const [ctrlAsCmdSupported, setCtrlAsCmdSupported] = createSignal(false);

  let hideTimer: number | undefined;

  const revealChrome = () => {
    setChromeVisible(true);

    if (hideTimer !== undefined) {
      window.clearTimeout(hideTimer);
    }

    hideTimer = window.setTimeout(() => {
      setChromeVisible(false);
    }, CHROME_TIMEOUT_MS);
  };

  onSettled(() => {
    session.start();

    const request = new AbortController();
    void getHostInfo(request.signal)
      .then((next) => {
        setInfo(next);

        // The agent defaults the remap to on for macOS hosts. Tell it when
        // this viewer prefers the opposite (an Apple keyboard already has
        // Command, or the preference was changed earlier).
        const supported = next.keyboard?.ctrl_as_cmd_supported ?? false;
        setCtrlAsCmdSupported(supported);
        if (!supported) {
          return;
        }

        const desired = initialCtrlAsCmd(readStoredCtrlAsCmd(), isAppleClient());
        setCtrlAsCmd(desired);

        if (desired !== Boolean(next.keyboard?.ctrl_as_cmd)) {
          void setKeyboardPreference(desired).catch(() => {
            // The toggle still applies locally; a failed request only means
            // the host keeps its previous mapping.
          });
        }
      })
      .catch(() => {
        // Host details are optional; the stream works without them.
      });

    window.addEventListener("pointermove", revealChrome, { passive: true });
    window.addEventListener("pointerdown", revealChrome, { passive: true });
    revealChrome();

    return () => {
      request.abort();
      session.stop();

      window.removeEventListener("pointermove", revealChrome);
      window.removeEventListener("pointerdown", revealChrome);

      if (hideTimer !== undefined) {
        window.clearTimeout(hideTimer);
      }
    };
  });

  const toggleCtrlAsCmd = () => {
    const next = !ctrlAsCmd();
    setCtrlAsCmd(next);
    storeCtrlAsCmd(next);
    void setKeyboardPreference(next).catch(() => {
      // Keep the local choice; the next connection retries the request.
    });
  };

  const toggleFullscreen = () => {
    if (document.fullscreenElement) {
      void document.exitFullscreen();
    } else {
      void document.documentElement.requestFullscreen();
    }
  };

  return (
    <div class="app">
      <Viewer
        stream={session.stream()}
        controller={session.controller()}
        muted={muted()}
      />

      <Toolbar
        visible={chromeVisible()}
        status={session.status()}
        info={info()}
        muted={muted()}
        statsOpen={statsOpen()}
        ctrlAsCmd={ctrlAsCmd()}
        ctrlAsCmdSupported={ctrlAsCmdSupported()}
        onToggleMute={() => setMuted((value) => !value)}
        onToggleStats={() => setStatsOpen((value) => !value)}
        onToggleCtrlAsCmd={toggleCtrlAsCmd}
        onReconnect={() => session.reconnect()}
        onFullscreen={toggleFullscreen}
      />

      <Show when={statsOpen()}>
        <StatsPanel peerConnection={session.peerConnection()} />
      </Show>

      <Show when={session.error()}>
        <div class="error-banner">{session.error()}</div>
      </Show>
    </div>
  );
}
