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
