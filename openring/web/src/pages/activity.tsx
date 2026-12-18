import { useState } from 'react';
import type { Activity, ActivityBucket, LooksLike, StepHour, StepSource, Workout } from '../api.ts';
import { Page, Pending, useApi, useLoad } from '../app.tsx';
import { Bars } from '../components/charts.tsx';
import { clock, count, day, duration, num } from '../format.ts';
import { phoneShell } from '../native.ts';

/** One calendar day (this device's zone) of the engine's quarter hours. */
export interface Day {
  key: string;
  start: number;
  worn_s: number;
  light_s: number;
  moderate_s: number;
  vigorous_s: number;
  kcal: number | null;
  /** Active (moderate + vigorous) seconds in each hour of the day. */
  hours: number[];
  /** Light seconds in each hour of the day. */
  lightHours: number[];
}

/** `2025-12-02` in this device's zone. */
export function dayKey(unix: number): string {
  const d = new Date(unix * 1000);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
}

/** The quarter hours added up into calendar days, oldest first. */
export function byDay(buckets: ActivityBucket[]): Day[] {
  const days = new Map<string, Day>();
  for (const b of buckets) {
    const key = dayKey(b.start);
    let d = days.get(key);
    if (!d) {
      const midnight = new Date(b.start * 1000);
      midnight.setHours(0, 0, 0, 0);
      d = { key, start: midnight.getTime() / 1000, worn_s: 0, light_s: 0, moderate_s: 0, vigorous_s: 0,
        kcal: null, hours: Array(24).fill(0), lightHours: Array(24).fill(0) };
      days.set(key, d);
    }
    d.worn_s += b.worn_s;
    d.light_s += b.light_s;
    d.moderate_s += b.moderate_s;
    d.vigorous_s += b.vigorous_s;
    if (b.active_kcal != null) d.kcal = (d.kcal ?? 0) + b.active_kcal;
    const h = new Date(b.start * 1000).getHours();
    d.hours[h] = (d.hours[h] ?? 0) + b.moderate_s + b.vigorous_s;
    d.lightHours[h] = (d.lightHours[h] ?? 0) + b.light_s;
  }
  return [...days.values()].sort((a, b) => a.start - b.start);
}

/** One day's steps: the averaged estimate, and what each source said. */
export interface DaySteps {
  steps: number;
  /** Each source's total over the hours it covered (absent: none that day). */
  motion: number | null;
  met: number | null;
  phone: number | null;
}

/** The engine's hours of steps added up into calendar days (this device's zone). */
export function stepsByDay(hours: StepHour[]): Map<string, DaySteps> {
  const out = new Map<string, DaySteps>();
  const add = (a: number | null, b: number | null) => (b == null ? a : (a ?? 0) + b);
  for (const h of hours) {
    const key = dayKey(h.start);
    const d = out.get(key) ?? { steps: 0, motion: null, met: null, phone: null };
    d.steps += h.steps;
    d.motion = add(d.motion, h.motion);
    d.met = add(d.met, h.met);
    d.phone = add(d.phone, h.phone);
    out.set(key, d);
  }
  return out;
}

const SOURCES: Record<StepSource, string> = {
  motion: 'Ring motion',
  met: 'Ring intensity',
  phone: 'Phone (Health Connect)',
};

/** The day's steps, each source's estimate, and how they make the number. */
function StepsCard(props: { s: DaySteps | undefined; stored: number }) {
  const { s } = props;
  const sources = (['motion', 'met', 'phone'] as StepSource[]).filter((k) => s?.[k] != null);
  const canAddPhone = !sources.includes('phone') && phoneShell()?.phoneSteps != null;
  return (
    <div className="card">
      <h2><span>Steps</span><span>{s ? `≈ ${count(s.steps)}` : ''}</span></h2>
      {sources.length === 0
        ? <p className="sub">No estimate for this day.</p>
        : sources.map((k) => (
          <div className="row" key={k}><span>{SOURCES[k]}</span><span>{count(s![k])}</span></div>
        ))}
      <p className="note">
        An estimate: each hour is the average of the estimates it has. The ring's motion records (rhythmic
        gait) and its intensity each give one; your phone's own count is the third, when you share it.
        Nothing can read the ring's step count itself yet
        {props.stored > 0 ? ` (its ${props.stored} step events are kept for when it can)` : ''}.
        {canAddPhone && ' Add your phone\'s count in Settings.'}
      </p>
    </div>
  );
}

const LOOKS: Record<LooksLike, string> = {
  running: 'Run',
  walking: 'Walk',
  vigorous: 'Vigorous workout',
  strength: 'Strength workout',
  other: 'Workout',
};

/** What a workout is called: an estimate, so the page says "looks like". */
export function workoutName(w: Workout): string {
  return LOOKS[w.looks_like];
}

function WorkoutCard(props: { w: Workout }) {
  const { w } = props;
  return (
    <div className="workout">
      <div className="row">
        <span><b>{workoutName(w)}</b> · {duration(w.end - w.start)}</span>
        <span>{clock(w.start)}–{clock(w.end)}</span>
      </div>
      <div className="note">
        {w.hr_average != null && <>avg {num(w.hr_average)} bpm · peak {num(w.hr_peak)} · </>}
        {w.mean_met != null && <>{num(w.mean_met, 1)} MET · </>}
        {w.active_kcal != null && <>{num(w.active_kcal)} kcal · </>}
        {w.source === 'ring' ? 'detected by the ring' : 'found from movement'}
      </div>
    </div>
  );
}

function Hours(props: { d: Day }) {
  const width = 320, height = 64, bw = width / 24;
  const max = Math.max(3600, ...props.d.hours.map((a, i) => a + (props.d.lightHours[i] ?? 0)));
  const h = (s: number) => (s / max) * (height - 2);
  return (
    <svg className="chart" viewBox={`0 0 ${width} ${height}`} role="img" aria-label="Activity by hour">
      {props.d.hours.map((active, i) => {
        const light = props.d.lightHours[i] ?? 0;
        return (
          <g key={i}>
            <rect x={i * bw + 1} y={height - h(light) - h(active)} width={bw - 2} height={h(light)}
              rx={2} fill="var(--light)" opacity={0.45} />
            <rect x={i * bw + 1} y={height - h(active)} width={bw - 2} height={h(active)} rx={2} fill="var(--primary)" />
          </g>
        );
      })}
    </svg>
  );
}

export function ActivityPage() {
  const api = useApi();
  const [loaded] = useLoad(() => api.activity(), []);
  const [picked, setPicked] = useState<string | null>(null);
  if (loaded.state !== 'ready') return <Page title="Activity"><Pending loaded={loaded} /></Page>;
  const a: Activity = loaded.data;
  const days = byDay(a.buckets);
  if (days.length === 0) {
    return (
      <Page title="Activity">
        <p className="sub">No activity yet. The ring records how much you move all day; it shows here after a sync.</p>
      </Page>
    );
  }
  const index = picked ? Math.max(0, days.findIndex((d) => d.key === picked)) : days.length - 1;
  const d = days[index]!;
  const workouts = a.sessions.filter((w) => dayKey(w.start) === d.key);
  const week = days.slice(Math.max(0, index - 6), index + 1);
  const steps = stepsByDay(a.steps.hours).get(d.key);
  return (
    <Page title="Activity">
      <div className="card">
        <h2>
          {index > 0 ? <button className="link" aria-label="Earlier day" onClick={() => setPicked(days[index - 1]!.key)}>‹</button> : <span />}
          <span>{day(d.start)}</span>
          {index < days.length - 1 ? <button className="link" aria-label="Later day" onClick={() => setPicked(days[index + 1]!.key)}>›</button> : <span />}
        </h2>
        <Hours d={d} />
        <div className="legend"><span><i style={{ background: 'var(--primary)' }} />Active</span>
          <span><i style={{ background: 'var(--light)', opacity: 0.6 }} />Light</span></div>
      </div>
      <div className="tiles">
        <div className="tile"><span>Active time</span><b>{duration(d.moderate_s + d.vigorous_s)}</b>
          <em>{duration(d.vigorous_s)} vigorous</em></div>
        <div className="tile"><span>Light activity</span><b>{duration(d.light_s)}</b></div>
        <div className="tile"><span>Active calories</span><b>{num(d.kcal)}<small>kcal</small></b>
          {a.weight_kg == null && <em>needs your weight on the ring</em>}</div>
        <div className="tile"><span>Steps</span><b>{steps ? `≈ ${count(steps.steps)}` : '—'}</b><em>an estimate</em></div>
      </div>
      <StepsCard s={steps} stored={a.steps.stored_events} />
      <div className="card">
        <h2><span>Workouts</span><span>{workouts.length || ''}</span></h2>
        {workouts.length === 0
          ? <p className="sub">None this day.</p>
          : workouts.map((w) => <WorkoutCard key={`${w.start}-${w.source}`} w={w} />)}
        <p className="note">
          The kind of workout is a guess from how hard you moved and your heart rate. Oura names workouts
          with a model in its cloud, which Open Ring doesn't have. Turn on exercise heart rate (Ring) and
          the ring detects workouts itself.
        </p>
      </div>
      <div className="card">
        <h2><span>Active time, last {week.length} day{week.length === 1 ? '' : 's'}</span></h2>
        <Bars values={week.map((w) => (w.moderate_s + w.vigorous_s) / 60)} color="var(--primary)"
          label="Active minutes by day" fromZero />
      </div>
    </Page>
  );
}
