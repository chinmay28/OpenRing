/** Presentation only: turning the engine's numbers into text. */

/** `7h 42m`, `45m`; `—` when unknown. */
export function duration(seconds: number | null | undefined): string {
  if (seconds == null || !Number.isFinite(seconds)) return '—';
  const m = Math.round(seconds / 60);
  const h = Math.floor(m / 60);
  return h > 0 ? `${h}h ${String(m % 60).padStart(2, '0')}m` : `${m}m`;
}

/** `23:14` in the device's time zone. */
export function clock(unix: number): string {
  const d = new Date(unix * 1000);
  return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
}

const DAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

/** `Thu 17 Dec`. */
export function day(unix: number): string {
  const d = new Date(unix * 1000);
  return `${DAYS[d.getDay()]} ${d.getDate()} ${MONTHS[d.getMonth()]}`;
}

/** A night's title: `Wed 16 → Thu 17 Dec`, or one day if it never crossed midnight. */
export function nightTitle(start: number, end: number): string {
  const a = new Date(start * 1000);
  const b = new Date(end * 1000);
  if (a.toDateString() === b.toDateString()) return day(start);
  const first = a.getMonth() === b.getMonth() ? `${DAYS[a.getDay()]} ${a.getDate()}` : day(start);
  return `${first} → ${day(end)}`;
}

/** A number with fixed decimals, or `—`. */
export function num(v: number | null | undefined, decimals = 0): string {
  return v == null || !Number.isFinite(v) ? '—' : v.toFixed(decimals);
}

/** A whole count with thousands grouped: `12,345`. */
export function count(v: number | null | undefined): string {
  return v == null || !Number.isFinite(v) ? '—' : Math.round(v).toLocaleString('en-US');
}

/** `+0.3`, `−0.2`, `±0.0`: a signed difference (true minus sign). */
export function signed(v: number | null | undefined, decimals = 1): string {
  if (v == null || !Number.isFinite(v)) return '—';
  const r = Number(v.toFixed(decimals));
  if (r === 0) return `±${(0).toFixed(decimals)}`;
  return `${r > 0 ? '+' : '−'}${Math.abs(r).toFixed(decimals)}`;
}

/** `92%` from a 0..1 or 0..100 efficiency. */
export function percent(v: number | null | undefined): string {
  if (v == null || !Number.isFinite(v)) return '—';
  return `${Math.round(v <= 1 ? v * 100 : v)}%`;
}

/** How a value compares with its baseline: the difference and whether it is higher. */
export function versus(
  value: number | null,
  baseline: { mean: number } | null,
): { delta: number; higher: boolean } | null {
  if (value == null || baseline == null) return null;
  const delta = value - baseline.mean;
  return { delta, higher: delta > 0 };
}

/** `just now`, `5 min ago`, `3 h ago`, `2 days ago`. */
export function ago(unix: number, now: number = Date.now() / 1000): string {
  const s = Math.max(0, now - unix);
  if (s < 60) return 'just now';
  if (s < 3600) return `${Math.floor(s / 60)} min ago`;
  if (s < 86400) return `${Math.floor(s / 3600)} h ago`;
  const d = Math.floor(s / 86400);
  return `${d} day${d === 1 ? '' : 's'} ago`;
}
