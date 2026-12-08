export interface VideoInfo {
  capture_width: number;
  capture_height: number;
  reported_width: number;
  reported_height: number;
  screen_width: number;
  screen_height: number;
}

export interface HostInfo {
  name: string;
  hostname: string;
  version: string;
  os: string;
  arch: string;
  gstreamer: string;
  instance_id: string;
  uptime_seconds: number;
  input_enabled: boolean;
  video: VideoInfo;
}

export async function getHostInfo(signal?: AbortSignal): Promise<HostInfo> {
  const response = await fetch("/api/info", { signal });

  if (!response.ok) {
    throw new Error(`host info request failed with ${response.status}`);
  }

  return (await response.json()) as HostInfo;
}

/**
 * Tell the agent which resolution the browser is actually decoding.
 *
 * Input events arrive in video-frame pixels, which can differ from the
 * captured resolution when `webrtcsink` downscales under congestion control.
 */
export async function reportViewport(width: number, height: number): Promise<void> {
  if (width <= 0 || height <= 0) {
    return;
  }

  await fetch("/api/viewport", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ width, height }),
  });
}

/**
 * Tell the agent the browser window's size so it can pick a matching host
 * display mode.
 *
 * This is advisory: older agents do not expose `/api/window`, and the agent
 * may be unable to change the display at all. A 404 or 400 response is
 * therefore not an error.
 */
export async function reportWindow(
  width: number,
  height: number,
  dpr: number,
): Promise<void> {
  if (width <= 0 || height <= 0) {
    return;
  }

  const scale = Number.isFinite(dpr) && dpr > 0 ? dpr : 1;
  const response = await fetch("/api/window", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ width, height, dpr: scale }),
  });

  if (response.status === 404 || response.status === 400) {
    return;
  }
  if (!response.ok) {
    throw new Error(`window report failed with ${response.status}`);
  }
}
