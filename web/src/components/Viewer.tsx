import { createEffect, createSignal, onSettled, Show } from "solid-js";

import { reportViewport, reportWindow } from "../lib/api";
import type { RemoteControllerLike } from "../lib/types";

interface ViewerProps {
  stream: MediaStream | null;
  controller: RemoteControllerLike | null;
  muted: boolean;
}

export function Viewer(props: ViewerProps) {
  const [video, setVideo] = createSignal<HTMLVideoElement | null>(null);
  const [ready, setReady] = createSignal(false);

  createEffect(
    () => ({ video: video(), stream: props.stream }),
    ({ video, stream }) => {
      if (!video) {
        return;
      }

      video.srcObject = stream;

      if (stream) {
        void video.play().catch(() => {
          // Autoplay may be blocked until the user interacts with the page.
        });
      }

      return () => {
        if (video.srcObject === stream) {
          video.srcObject = null;
        }
      };
    },
  );

  createEffect(
    () => ({ video: video(), controller: props.controller }),
    ({ video, controller }) => {
      if (!video || !controller) {
        return;
      }

      controller.attachVideoElement(video);

      return () => {
        controller.attachVideoElement(null);
      };
    },
  );

  createEffect(
    () => ({ video: video(), muted: props.muted }),
    ({ video, muted }) => {
      if (!video) {
        return;
      }

      video.muted = muted;

      if (!muted) {
        void video.play().catch(() => {
          // The user gesture that unmuted the stream should allow playback.
        });
      }
    },
  );

  onSettled(() => {
    const element = video();
    if (!element) {
      return;
    }

    // The decoded size is not fixed: `webrtcsink` can downscale or grow it
    // while congestion control adapts, and navigation events arrive in those
    // decoded pixels. A stale report makes every pointer event land too far
    // right or down, so also watch the frames instead of relying on `resize`
    // alone.
    let reportedWidth = 0;
    let reportedHeight = 0;
    const reportDecodedSize = () => {
      const { videoWidth, videoHeight } = element;
      if (videoWidth <= 0 || videoHeight <= 0) {
        return;
      }
      if (videoWidth === reportedWidth && videoHeight === reportedHeight) {
        return;
      }

      reportedWidth = videoWidth;
      reportedHeight = videoHeight;
      void reportViewport(videoWidth, videoHeight).catch(() => {
        // The agent may not be reachable yet; the next frame retries.
      });
    };

    const report = () => {
      setReady(element.videoWidth > 0 && element.videoHeight > 0);
      reportDecodedSize();
    };

    let frameHandle: number | undefined;
    const watchFrame = () => {
      reportDecodedSize();
      frameHandle = element.requestVideoFrameCallback(watchFrame);
    };
    if ("requestVideoFrameCallback" in element) {
      frameHandle = element.requestVideoFrameCallback(watchFrame);
    }

    let resizeTimer: number | undefined;

    const reportWindowSize = () => {
      void reportWindow(window.innerWidth, window.innerHeight, window.devicePixelRatio).catch(
        () => {
          // Older agents do not implement /api/window; this is best effort.
        },
      );
    };

    const scheduleWindowReport = () => {
      if (resizeTimer !== undefined) {
        window.clearTimeout(resizeTimer);
      }

      resizeTimer = window.setTimeout(reportWindowSize, 150);
    };

    element.addEventListener("loadedmetadata", report);
    element.addEventListener("resize", report);
    window.addEventListener("resize", scheduleWindowReport);
    report();
    reportWindowSize();

    return () => {
      element.removeEventListener("loadedmetadata", report);
      element.removeEventListener("resize", report);
      window.removeEventListener("resize", scheduleWindowReport);

      if (resizeTimer !== undefined) {
        window.clearTimeout(resizeTimer);
      }
      if (frameHandle !== undefined) {
        element.cancelVideoFrameCallback(frameHandle);
      }
    };
  });

  return (
    <div class="stage">
      <video ref={setVideo} class="screen" autoplay playsinline />
      <Show when={!props.stream || !ready()}>
        <div class="stage-message">
          <span class="pulse" />
          <span>{props.stream ? "Starting video…" : "Connecting to the host…"}</span>
        </div>
      </Show>
    </div>
  );
}
