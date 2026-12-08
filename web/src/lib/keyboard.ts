const STORAGE_KEY = "osib.ctrlAsCmd";

/**
 * Whether this browser runs on Apple hardware.
 *
 * A macOS viewer already has a Command key, so it should not get the
 * Control-as-Command remap by default. Linux and Windows viewers have no
 * Command key, so they do.
 */
export function isAppleClient(): boolean {
  const nav = navigator as Navigator & {
    userAgentData?: { platform?: string };
  };
  const platform = nav.userAgentData?.platform ?? navigator.platform ?? "";

  return /mac|iphone|ipad|ipod/i.test(platform);
}

/**
 * Resolve the initial Control-as-Command state.
 *
 * A stored preference always wins. Otherwise the remap is on for every
 * non-Apple viewer, because that is the only way a Linux or Windows keyboard
 * can produce the host's clipboard and menu shortcuts on macOS.
 */
export function initialCtrlAsCmd(
  stored: string | null,
  appleClient: boolean,
): boolean {
  if (stored === "true") {
    return true;
  }
  if (stored === "false") {
    return false;
  }

  return !appleClient;
}

export function readStoredCtrlAsCmd(): string | null {
  try {
    return window.localStorage.getItem(STORAGE_KEY);
  } catch {
    return null;
  }
}

export function storeCtrlAsCmd(enabled: boolean): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, String(enabled));
  } catch {
    // Private mode or a blocked storage partition; the in-memory state still
    // applies for this session.
  }
}
