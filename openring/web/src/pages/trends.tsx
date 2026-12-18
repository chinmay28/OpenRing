import { useState } from 'react';
import type { Summary } from '../api.ts';
import { Page, Pending, useApi, useLoad } from '../app.tsx';
import { Bars } from '../components/charts.tsx';
import { duration, num, signed } from '../format.ts';
import { tempDelta, tempLabel } from '../units.ts';

export const RANGES = [
  ['7', 7],
  ['30', 30],
  ['90', 90],
  ['All', Infinity],
] as const;

/** The nights of the last `days` days, counting back from the newest. */
export function lastDays(nights: Summary[], days: number): Summary[] {
  const newest = nights[nights.length - 1];
  if (!newest || !Number.isFinite(days)) return nights;
  const from = newest.start_unix - days * 86400;
  return nights.filter((n) => n.start_unix > from);
}

/** The mean of the known values, or null. */
export function meanOf(values: (number | null)[]): number | null {
  const known = values.filter((v): v is number => v != null);
  return known.length ? known.reduce((a, b) => a + b, 0) / known.length : null;
}

interface Metric {
  label: string;
  value: (n: Summary) => number | null;
  baseline: (n: Summary) => number | null;
  show: (v: number | null) => string;
  color: string;
}

const METRICS: Metric[] = [
  { label: 'Lowest heart rate', value: (n) => n.hr_lowest, baseline: (n) => n.baselines.hr_lowest?.mean ?? null,
    show: (v) => `${num(v)} bpm`, color: 'var(--heart)' },
  { label: 'HRV', value: (n) => n.hrv_average, baseline: (n) => n.baselines.hrv_average?.mean ?? null,
    show: (v) => `${num(v)} ms`, color: 'var(--primary)' },
  { label: 'Temperature vs usual', value: (n) => n.temperature_deviation, baseline: () => 0,
    show: (v) => `${signed(v == null ? null : tempDelta(v))} ${tempLabel()}`, color: 'var(--warm)' },
  { label: 'Sleep', value: (n) => n.total_sleep_s ?? n.time_in_bed_s,
    baseline: (n) => n.baselines.total_sleep_s?.mean ?? null, show: duration, color: 'var(--light)' },
];

export function TrendsPage() {
  const api = useApi();
  const [list] = useLoad(() => api.nights(), []);
  const [range, setRange] = useState<number>(30);
  if (list.state !== 'ready') return <Page title="Trends"><Pending loaded={list} /></Page>;
  const nights = lastDays(list.data.nights, range);
  const newest = nights[nights.length - 1];
  return (
    <Page title="Trends">
      <div className="seg" role="tablist">
        {RANGES.map(([label, days]) => (
          <button key={label} role="tab" aria-selected={days === range}
            className={days === range ? 'on' : ''} onClick={() => setRange(days)}>
            {label === 'All' ? 'All' : `${label} d`}
          </button>
        ))}
      </div>
      {nights.length === 0 ? <p className="sub">No nights yet.</p> : METRICS.map((m) => {
        const values = nights.map(m.value);
        const avg = meanOf(values);
        return (
          <div className="card" key={m.label}>
            <h2><span>{m.label}</span><span>{m.show(avg)}</span></h2>
            <Bars values={values} baseline={newest ? m.baseline(newest) : null} color={m.color} label={m.label} />
            <div className="note">{values.filter((v) => v != null).length} of {nights.length} nights · dashed: your usual</div>
          </div>
        );
      })}
    </Page>
  );
}
