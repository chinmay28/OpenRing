/**
 * The Android shell's bridge (`MainActivity.Bridge`), present only when the
 * page runs in the app's WebView. Everything here is optional: in a desktop
 * browser the page simply has no shell to ask.
 */
export interface Native {
  /** Set the ring up again: another ring, or a new key. */
  openSetup(): void;
  /** The developer badge, full screen. */
  flashBadge(): void;
}

export function native(): Native | null {
  return (globalThis as { OpenRingNative?: Native }).OpenRingNative ?? null;
}
