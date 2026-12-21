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
  /**
   * Share an export (`POST /api/data/export`'s `name`) through Android's
   * share sheet. Absent in shells older than the feature: newer methods are
   * always optional, so a page never breaks on an older shell.
   */
  shareExport?(name: string): void;
  /**
   * Save an export to a place the owner picks on the phone (Android's own
   * "save to" screen); the shell says when it is saved.
   */
  saveExport?(name: string): void;
  /** Where the app runs: its own engine (`phone`) or a server's pages (`server`). */
  appMode?(): string;
  /** Switch between the phone and the server (asks for a server if none is saved). */
  switchMode?(): void;
  /**
   * Whether the phone's step count is shared from Health Connect:
   * `unavailable` (no Health Connect), `off` or `on`.
   */
  phoneSteps?(): string;
  /**
   * Share it (asks Health Connect's permission first) or stop. The shell
   * fires `openring-native` on `window` once it has changed.
   */
  setPhoneSteps?(on: boolean): void;
  /**
   * What Health Connect allows, as JSON: `{"steps":true,"workouts":false,…}`
   * (keys: steps, workouts, weight, distance, calories). Absent in a shell
   * that reads only steps.
   */
  healthAccess?(): string;
  /** Ask Health Connect for whatever isn't allowed yet; fires `openring-native` after. */
  askHealth?(): void;
}

/** The event the shell fires on `window` when something it holds changed. */
export const NATIVE_EVENT = 'openring-native';

export function native(): Native | null {
  return (globalThis as { OpenRingNative?: Native }).OpenRingNative ?? null;
}

/** Whether the page is a server's, shown by the app as a thin client. */
export function onServer(): boolean {
  return native()?.appMode?.() === 'server';
}

/** The shell, when the page is the phone's own engine (not a server's). */
export function phoneShell(): Native | null {
  return onServer() ? null : native();
}
