import { useState } from 'react';
import type { Body, Summary, Weight } from '../api.ts';
import { Page, Pending, useApi, useLoad } from '../app.tsx';
import { Bars, STAGE_COLOR, STAGE_NAME, TimeChart } from '../components/charts.tsx';
import { AWAKE, DEEP, LIGHT, REM } from '../api.ts';
import { stepsByDay } from './activity.tsx';
import { duration, num, percent, signed } from '../format.ts';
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
  { label: 'Readiness score', value: (n) => n.readiness_score, baseline: () => null, show: (v) => num(v), color: 'var(--rem)' },
  { label: 'Sleep score', value: (n) => n.sleep_score, baseline: () => null, show: (v) => num(v), color: 'var(--primary)' },
  { label: 'Lowest heart rate', value: (n) => n.hr_lowest, baseline: (n) => n.baselines.hr_lowest?.mean ?? null,
    show: (v) => `${num(v)} bpm`, color: 'var(--heart)' },
  { label: 'HRV', value: (n) => n.hrv_average, baseline: (n) => n.baselines.hrv_average?.mean ?? null,
    show: (v) => `${num(v)} ms`, color: 'var(--primary)' },
  { label: 'Temperature vs usual', value: (n) => n.temperature_deviation, baseline: () => 0,
    show: (v) => `${signed(v == null ? null : tempDelta(v))} ${tempLabel()}`, color: 'var(--warm)' },
  { label: 'Sleep', value: (n) => n.total_sleep_s ?? n.time_in_bed_s,
    baseline: (n) => n.baselines.total_sleep_s?.mean ?? null, show: duration, color: 'var(--light)' },
  { label: 'Deep sleep', value: (n) => n.deep_s, baseline: () => null, show: duration, color: 'var(--deep)' },
  { label: 'REM sleep', value: (n) => n.rem_s, baseline: () => null, show: duration, color: 'var(--rem)' },
];

/** The mean time in each stage over the nights that have stages, and how many do. */
export function stageMix(nights: Summary[]): { nights: number; estimated: number; mean: Record<number, number> } | null {
  const staged = nights.filter((n) => n.stages_source != null);
  if (staged.length === 0) return null;
  const avg = (f: (n: Summary) => number | null) => meanOf(staged.map(f)) ?? 0;
  return {
    nights: staged.length,
    estimated: staged.filter((n) => n.stages_source === 'estimated').length,
    mean: { [DEEP]: avg((n) => n.deep_s), [LIGHT]: avg((n) => n.light_s), [REM]: avg((n) => n.rem_s), [AWAKE]: avg((n) => n.awake_s) },
  };
}

/** A typical night of the range: the mean time in each stage, as one bar. */
function StageMixCard(props: { nights: Summary[] }) {
  const mix = stageMix(props.nights);
  if (!mix) return null;
  const order = [DEEP, LIGHT, REM, AWAKE];
  const total = order.reduce((a, c) => a + (mix.mean[c] ?? 0), 0) || 1;
  return (
    <div className="card">
      <h2><span>Sleep stages</span><span>a typical night</span></h2>
      <div className="mix" role="img" aria-label="Average time in each stage">
        {order.map((c) => <b key={c} style={{ width: `${((mix.mean[c] ?? 0) / total) * 100}%`, background: STAGE_COLOR[c] }} />)}
      </div>
      <div className="legend">
        {order.map((c) => (
          <span key={c}><i style={{ background: STAGE_COLOR[c] }} />{STAGE_NAME[c]} {duration(mix.mean[c] ?? 0)} · {percent((mix.mean[c] ?? 0) / total)}</span>
        ))}
      </div>
      <div className="note">
        {mix.nights} of {props.nights.length} nights with stages
        {mix.estimated > 0 && ` · ${mix.estimated === mix.nights ? 'all' : mix.estimated} estimated`}
      </div>
    </div>
  );
}

/** The weights of the last `days` days, counting back from the newest. */
export function recentWeights(weights: Weight[], days: number): Weight[] {
  const newest = weights[weights.length - 1];
  if (!newest || !Number.isFinite(days)) return weights;
  return weights.filter((w) => w.time > newest.time - days * 86_400);
}

/** Weight over the range: Health Connect's measurements; the ring profile's beside them. */
function WeightCard(props: { body: Body; days: number }) {
  const ws = recentWeights(props.body.weights, props.days);
  const ring = props.body.ring_weight;
  if (ws.length === 0 && !ring) return null;
  const first = ws[0], last = ws[ws.length - 1];
  return (
    <div className="card">
      <h2><span>Weight</span><span>{last ? `${num(last.kg, 1)} kg` : ''}</span></h2>
      {ws.length > 1 && first && last && (
        <>
          <TimeChart lines={[{ label: 'Weight', color: 'var(--primary)', points: ws.map((w) => [w.time, w.kg]) }]}
            from={first.time} to={last.time} />
          <div className="note">{ws.length} weighings · {signed(last.kg - first.kg, 1)} kg over the range</div>
        </>
      )}
      {ws.length === 0 && <p className="sub">Measured weights come from Health Connect (Settings).</p>}
      {ring && (
        <p className="note">
          The ring's profile says {num(ring.kg, 1)} kg
          {last && Math.abs(ring.kg - last.kg) >= 2
            ? '; calories use the newer of the two, so update it in the ring’s profile if it is old.'
            : '.'}
        </p>
      )}
    </div>
  );
}

/** Steps per day over the range, from Activity's hourly estimates. */
function StepsCard(props: { days: number }) {
  const api = useApi();
  const [loaded] = useLoad(() => api.activity(), []);
  if (loaded.state !== 'ready') return null;
  const all = [...stepsByDay(loaded.data.steps.hours).values()];
  const days = Number.isFinite(props.days) ? all.slice(-props.days) : all;
  if (days.length === 0) return null;
  const values = days.map((d) => d.steps);
  return (
    <div className="card">
      <h2><span>Steps</span><span>≈ {num(meanOf(values))} a day</span></h2>
      <Bars values={values} color="var(--light)" label="Steps" fromZero />
      <div className="note">{days.length} days · estimates (Activity says how)</div>
    </div>
  );
}

export function TrendsPage() {
  const api = useApi();
  const [list] = useLoad(() => api.nights(), []);
  const [range, setRange] = useState<number>(30);
  const [body] = useLoad(() => api.body(), []);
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
      {nights.length === 0 && <p className="sub">No nights yet.</p>}
      <StageMixCard nights={nights} />
      {METRICS.map((m) => {
        if (nights.length === 0) return null;
        const values = nights.map(m.value);
        if (values.every((v) => v == null)) return null;
        const avg = meanOf(values);
        return (
          <div className="card" key={m.label}>
            <h2><span>{m.label}</span><span>{m.show(avg)}</span></h2>
            <Bars values={values} baseline={newest ? m.baseline(newest) : null} color={m.color} label={m.label} />
            <div className="note">{values.filter((v) => v != null).length} of {nights.length} nights · dashed: your usual</div>
          </div>
        );
      })}
      <StepsCard days={range} />
      {body.state === 'ready' && <WeightCard body={body.data} days={range} />}
    </Page>
  );
}
