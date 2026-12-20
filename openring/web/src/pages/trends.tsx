import { useState } from 'react';
import type { Body, SleepDay, Summary, Vo2Max, Weight } from '../api.ts';
import { Page, Pending, useApi, useLoad } from '../app.tsx';
import { Bars, STAGE_COLOR, STAGE_NAME, TimeChart } from '../components/charts.tsx';
import { AWAKE, DEEP, LIGHT, REM } from '../api.ts';
import { stepsByDay } from './activity.tsx';
import { clock, day, duration, num, percent, signed } from '../format.ts';
import { NapsCard } from './night.tsx';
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
  { label: 'Night sleep', value: (n) => n.total_sleep_s ?? n.time_in_bed_s,
    baseline: (n) => n.baselines.total_sleep_s?.mean ?? null, show: duration, color: 'var(--light)' },
  { label: 'Blood oxygen', value: (n) => n.spo2_average, baseline: () => null, show: (v) => (v == null ? '—' : `${num(v, 1)}%`), color: 'var(--primary)' },
  { label: 'Breathing dips', value: (n) => n.breathing_dips_per_hour, baseline: () => null, show: (v) => (v == null ? '—' : `${num(v, 1)}/h`), color: 'var(--warm)' },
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

/** The last `days` calendar days that have sleep, counting back from the newest. */
export function lastSleepDays(all: SleepDay[], days: number): SleepDay[] {
  const newest = all[all.length - 1];
  if (!newest || !Number.isFinite(days)) return all;
  return all.filter((d) => d.start > newest.start - days * 86_400);
}

/** What the naps of a range add up to; null without one. */
export function napStats(naps: Summary[], days: SleepDay[]): {
  count: number; napDays: number; days: number; mean_s: number; perDay_s: number; usualStart: number;
} | null {
  const count = days.reduce((a, d) => a + d.naps, 0);
  if (count === 0 || days.length === 0) return null;
  const total = days.reduce((a, d) => a + d.nap_s, 0);
  // Naps are in the daytime, so the time of day never wraps: a plain mean.
  const ofDay = (unix: number) => { const d = new Date(unix * 1000); return d.getHours() * 3600 + d.getMinutes() * 60; };
  const starts = naps.map((n) => ofDay(n.start_unix));
  return {
    count,
    napDays: days.filter((d) => d.naps > 0).length,
    days: days.length,
    mean_s: total / count,
    perDay_s: total / days.length,
    usualStart: starts.length ? starts.reduce((a, b) => a + b, 0) / starts.length : 0,
  };
}

/** `14:05` from seconds into a day. */
function timeOfDay(seconds: number): string {
  const m = Math.round(seconds / 60);
  return `${String(Math.floor(m / 60)).padStart(2, '0')}:${String(m % 60).padStart(2, '0')}`;
}

/** Naps over the range: how often, how long, when; and the newest, each a link. */
function NapTrends(props: { naps: Summary[]; days: SleepDay[] }) {
  const from = props.days[0]?.start ?? Infinity;
  const naps = props.naps.filter((n) => n.end_unix >= from);
  const stats = napStats(naps, props.days);
  if (!stats) {
    return (
      <div className="card">
        <h2><span>Naps</span><span>none</span></h2>
        <p className="sub">No daytime naps in this range.</p>
      </div>
    );
  }
  return (
    <>
      <div className="card">
        <h2><span>Naps</span><span>{stats.count} on {stats.napDays} of {stats.days} days</span></h2>
        <Bars values={props.days.map((d) => d.nap_s)} color="var(--rem)" label="Nap time by day" fromZero />
        <dl className="facts" aria-label="Nap details">
          <div><dt>A nap lasts</dt><dd>{duration(stats.mean_s)}</dd></div>
          <div><dt>Usually starts</dt><dd>{naps.length ? timeOfDay(stats.usualStart) : '—'}</dd></div>
          <div><dt>Days with a nap</dt><dd>{percent(stats.napDays / stats.days)}</dd></div>
          <div><dt>Nap sleep a day</dt><dd>{duration(stats.perDay_s)}</dd></div>
        </dl>
        <div className="note">
          A nap is a sleep of under three hours in the daytime. Naps are kept out of the nights' numbers above.
        </div>
      </div>
      <div className="card">
        <h2><span>Sleep in a day</span><span>{duration(meanOf(props.days.map((d) => d.total_s)))}</span></h2>
        <Bars values={props.days.map((d) => d.total_s)} color="var(--light)" label="Sleep in a day" fromZero />
        <div className="note">{props.days.length} days · the night and that day's naps together</div>
      </div>
      <NapsCard naps={naps.slice(-5).reverse()} title={naps.length > 5 ? 'Latest naps' : 'Naps in this range'} />
    </>
  );
}

/** The weights of the last `days` days, counting back from the newest. */
export function recentWeights(weights: Weight[], days: number): Weight[] {
  const newest = weights[weights.length - 1];
  if (!newest || !Number.isFinite(days)) return weights;
  return weights.filter((w) => w.time > newest.time - days * 86_400);
}

export const VO2_LEVEL: Record<NonNullable<Vo2Max['level']>, string> = {
  low: 'Low', below_average: 'Below average', average: 'Average', above_average: 'Above average', high: 'High',
};

/** VO2 max: the current value, how it compares, and its trend over the range. */
export function Vo2Card(props: { vo2: Vo2Max; days: number }) {
  const v = props.vo2;
  const newest = v.estimates[v.estimates.length - 1]?.[0] ?? 0;
  const from = Number.isFinite(props.days) ? newest - props.days * 86_400 : -Infinity;
  const points = v.estimates.filter(([t]) => t > from);
  const measured = v.measured.filter((m) => m.time > from);
  return (
    <div className="card">
      <h2><span>VO2 max</span><span>{v.current ? `${num(v.current.value, 1)} ml/kg/min` : ''}</span></h2>
      {v.current ? (
        <p className="sub">
          {v.level ? `${VO2_LEVEL[v.level]} for your age` : ''}
          {v.typical != null ? ` (typical ${num(v.typical, 1)})` : ''}
          {v.current.source === 'measured' ? ` · measured ${day(v.current.time)}` : ' · estimated'}
        </p>
      ) : (
        <p className="sub">
          {v.missing === 'age'
            ? 'No estimate: the ring’s profile has no age. A watch’s measurement shows here once Health Connect shares it (Settings).'
            : 'No estimate yet: it needs three nights with a resting heart rate.'}
        </p>
      )}
      {points.length > 1 && (
        <TimeChart from={points[0]![0]} to={points[points.length - 1]![0]}
          lines={[{ points, color: 'var(--rem)', label: 'VO2 max estimate' },
            ...(measured.length ? [{ points: measured.map((m) => [m.time, m.value] as [number, number]), color: 'var(--primary)', label: 'VO2 max measured' }] : [])]} />
      )}
      {v.estimate && (
        <p className="note">
          Estimated from your resting heart rate ({num(v.estimate.resting_hr)} bpm, the median of {v.estimate.nights} nights)
          and the age in the ring’s profile ({num(v.estimate.age)}): 15.3 × maximum heart rate ({num(v.estimate.hr_max)}) ÷ resting.
          A population formula, often 10–15% off for one person: better for its trend than as one number.
          {v.current?.source === 'measured' ? ` The estimate is ${num(v.estimate.value, 1)}.` : ''}
        </p>
      )}
    </div>
  );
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
  const [vo2] = useLoad(() => api.vo2max(), []);
  if (list.state !== 'ready') return <Page title="Trends"><Pending loaded={list} /></Page>;
  const nights = lastDays(list.data.nights, range);
  const newest = nights[nights.length - 1];
  const sleepDays = lastSleepDays(list.data.days, range);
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
      {list.data.naps.length > 0 && <NapTrends naps={list.data.naps} days={sleepDays} />}
      <StepsCard days={range} />
      {vo2.state === 'ready' && <Vo2Card vo2={vo2.data} days={range} />}
      {body.state === 'ready' && <WeightCard body={body.data} days={range} />}
    </Page>
  );
}
