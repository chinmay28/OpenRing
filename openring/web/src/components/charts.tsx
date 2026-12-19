/**
 * Small SVG charts, no library: a line over time, a hypnogram, and bars
 * against a baseline. Each takes plain numbers and a size; the geometry is
 * in pure functions (`scale`, `path`, `runs`) so it can be tested directly.
 */
import { AWAKE, DEEP, LIGHT, REM, type Point } from '../api.ts';

/** Map `v` in [lo, hi] onto [a, b]; a flat domain maps to the middle. */
export function scale(v: number, lo: number, hi: number, a: number, b: number): number {
  if (hi === lo) return (a + b) / 2;
  return a + ((v - lo) / (hi - lo)) * (b - a);
}

/** Min and max of some numbers, padded by `pad` of their range. */
export function extent(values: number[], pad = 0.08): [number, number] {
  if (values.length === 0) return [0, 1];
  let lo = Math.min(...values);
  let hi = Math.max(...values);
  const p = (hi - lo) * pad || 1;
  lo -= p;
  hi += p;
  return [lo, hi];
}

/**
 * An SVG path through the points, broken where two points are more than
 * `gap` seconds apart (the ring was off the finger, not a straight line).
 */
export function path(
  points: Point[],
  x: (t: number) => number,
  y: (v: number) => number,
  gap = 1200,
): string {
  let d = '';
  let last: number | null = null;
  for (const [t, v] of points) {
    const cmd = last === null || t - last > gap ? 'M' : 'L';
    d += `${cmd}${x(t).toFixed(1)},${y(v).toFixed(1)}`;
    last = t;
  }
  return d;
}

export interface Line { points: Point[]; color: string; label: string }

/** Lines over a shared time axis [from, to], each on its own vertical scale. */
export function TimeChart(props: {
  lines: Line[];
  from: number;
  to: number;
  width?: number;
  height?: number;
}) {
  const { lines, from, to, width = 320, height = 120 } = props;
  const x = (t: number) => scale(t, from, to, 0, width);
  return (
    <svg className="chart" viewBox={`0 0 ${width} ${height}`} role="img"
      aria-label={lines.map((l) => l.label).join(', ')}>
      {lines.map((l) => {
        const [lo, hi] = extent(l.points.map((p) => p[1]));
        const y = (v: number) => scale(v, lo, hi, height - 4, 4);
        return <path key={l.label} d={path(l.points, x, y)} fill="none" stroke={l.color}
          strokeWidth={2} strokeLinejoin="round" strokeLinecap="round" />;
      })}
    </svg>
  );
}

/** Consecutive equal codes as runs: [code, first index, length]. */
export function runs(codes: number[]): [code: number, start: number, length: number][] {
  const out: [number, number, number][] = [];
  codes.forEach((c, i) => {
    const last = out[out.length - 1];
    if (last && last[0] === c) last[2] += 1;
    else out.push([c, i, 1]);
  });
  return out;
}

/** Rows top to bottom, as sleep charts draw them. */
const ROW: Record<number, number> = { [AWAKE]: 0, [REM]: 1, [LIGHT]: 2, [DEEP]: 3 };
export const STAGE_COLOR: Record<number, string> = {
  [AWAKE]: 'var(--warm)', [REM]: 'var(--rem)', [LIGHT]: 'var(--light)', [DEEP]: 'var(--deep)',
};
export const STAGE_NAME: Record<number, string> = {
  [AWAKE]: 'Awake', [REM]: 'REM', [LIGHT]: 'Light', [DEEP]: 'Deep',
};

/**
 * Stages as rows, awake on top. Given the night's start and end, it labels
 * the rows and marks the hours beneath.
 */
export function Hypnogram(props: { codes: number[]; from?: number; to?: number; width?: number; height?: number }) {
  const { codes, from, to, width = 320, height = 96 } = props;
  const axis = from !== undefined && to !== undefined && to > from;
  const gutter = axis ? 42 : 0;
  const bottom = axis ? 16 : 0;
  const plot = width - gutter;
  const n = Math.max(codes.length, 1);
  const rh = height / 4;
  const hours: number[] = [];
  if (axis) {
    const first = new Date(from * 1000);
    first.setMinutes(0, 0, 0);
    // Every two hours, at even hours, inside the night.
    for (let t = first.getTime() / 1000 + 3600; t < to; t += 3600) {
      if (new Date(t * 1000).getHours() % 2 === 0) hours.push(t);
    }
  }
  const x = (t: number) => gutter + ((t - from!) / (to! - from!)) * plot;
  return (
    <svg className="chart" viewBox={`0 0 ${width} ${height + bottom}`} role="img" aria-label="Sleep stages">
      {axis && [AWAKE, REM, LIGHT, DEEP].map((c) => (
        <text key={c} x={0} y={(ROW[c] ?? 0) * rh + rh / 2 + 4} fontSize={11} fill="var(--muted)">{STAGE_NAME[c]}</text>
      ))}
      {hours.map((t) => (
        <g key={t}>
          <line x1={x(t)} x2={x(t)} y1={0} y2={height} stroke="var(--line)" strokeWidth={1} />
          <text x={x(t)} y={height + 12} fontSize={10} fill="var(--faint)" textAnchor="middle">
            {String(new Date(t * 1000).getHours()).padStart(2, '0')}
          </text>
        </g>
      ))}
      {runs(codes).map(([c, start, len]) => (
        <rect key={start} data-stage={STAGE_NAME[c]} x={gutter + (start / n) * plot}
          y={(ROW[c] ?? 0) * rh + 2} width={Math.max((len / n) * plot, 0.8)} height={rh - 4}
          rx={2} fill={STAGE_COLOR[c]} />
      ))}
    </svg>
  );
}

/** One bar per value, with a dashed baseline: trends over nights. */
export function Bars(props: {
  values: (number | null)[];
  baseline?: number | null;
  color: string;
  label: string;
  width?: number;
  height?: number;
  /** Bars from zero (amounts), not from the lowest value (levels). */
  fromZero?: boolean;
}) {
  const { values, baseline, color, label, width = 320, height = 72 } = props;
  const known = values.filter((v): v is number => v != null);
  const span = extent(baseline != null ? [...known, baseline] : known, 0.15);
  const [lo, hi] = props.fromZero ? [0, Math.max(span[1], 1)] : span;
  const n = Math.max(values.length, 1);
  const bw = width / n;
  const y = (v: number) => scale(v, lo, hi, height, 2);
  return (
    <svg className="chart" viewBox={`0 0 ${width} ${height}`} role="img" aria-label={label}>
      {values.map((v, i) => v == null ? null : (
        <rect key={i} x={i * bw + bw * 0.15} y={y(v)} width={Math.max(bw * 0.7, 1)}
          height={Math.max(height - y(v), 1)} rx={Math.min(3, bw * 0.3)} fill={color} opacity={0.85} />
      ))}
      {baseline != null && (
        <line x1={0} x2={width} y1={y(baseline)} y2={y(baseline)} stroke="var(--muted)"
          strokeDasharray="4 4" strokeWidth={1} />
      )}
    </svg>
  );
}
