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
  /** Metres: measured where Health Connect had the hour, else from the steps. */
  distance_m: number;
  /** Whether any of the day's distance was measured. */
  measured: boolean;
}

/** The engine's hours of steps added up into calendar days (this device's zone). */
export function stepsByDay(hours: StepHour[]): Map<string, DaySteps> {
  const out = new Map<string, DaySteps>();
  const add = (a: number | null, b: number | null) => (b == null ? a : (a ?? 0) + b);
  for (const h of hours) {
    const key = dayKey(h.start);
    const d = out.get(key) ?? { steps: 0, motion: null, met: null, phone: null, distance_m: 0, measured: false };
    d.steps += h.steps;
    d.distance_m += h.distance_m;
    d.measured ||= h.distance_measured;
    d.motion = add(d.motion, h.motion);
    d.met = add(d.met, h.met);
    d.phone = add(d.phone, h.phone);
    out.set(key, d);
  }
  return out;
}

/** Health Connect's active calories added up into calendar days. */
export function kcalByDay(hours: { start: number; kcal: number }[]): Map<string, number> {
  const out = new Map<string, number>();
  for (const h of hours) out.set(dayKey(h.start), (out.get(dayKey(h.start)) ?? 0) + h.kcal);
  return out;
}

/** Health Connect's exercise types, as people say them; others from their slug. */
const KINDS: Record<string, string> = {
  running: 'Run', running_treadmill: 'Treadmill run', walking: 'Walk', hiking: 'Hike',
  biking: 'Ride', biking_stationary: 'Indoor ride', strength_training: 'Strength training',
  weightlifting: 'Weightlifting', calisthenics: 'Calisthenics', yoga: 'Yoga', pilates: 'Pilates',
  swimming_pool: 'Pool swim', swimming_open_water: 'Open-water swim',
  high_intensity_interval_training: 'HIIT', elliptical: 'Elliptical', rowing_machine: 'Rowing machine',
  stair_climbing: 'Stairs', stair_climbing_machine: 'Stair machine', other_workout: 'Workout',
};

/** `ice_hockey` → `Ice hockey`. */
export function kindName(kind: string): string {
  return KINDS[kind] ?? (kind.charAt(0).toUpperCase() + kind.slice(1)).replaceAll('_', ' ');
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

/** What a workout is called: Health Connect's label when it has one, else the estimate. */
export function workoutName(w: Workout): string {
  return w.kind ? kindName(w.kind) : LOOKS[w.looks_like];
}

/** Where a workout came from, and who named it. */
export function workoutOrigin(w: Workout): string {
  if (w.source === 'health') return 'from Health Connect, with the ring’s numbers';
  const found = w.source === 'ring' ? 'detected by the ring' : 'found from movement';
  return w.kind ? `${found}, named by Health Connect` : found;
}

function WorkoutCard(props: { w: Workout }) {
  const { w } = props;
  return (
    <div className="workout">
      <div className="row">
        <span><b>{workoutName(w)}</b>{w.title && w.title !== workoutName(w) ? ` “${w.title}”` : ''} · {duration(w.end - w.start)}</span>
        <span>{clock(w.start)}–{clock(w.end)}</span>
      </div>
      <div className="note">
        {w.hr_average != null && <>avg {num(w.hr_average)} bpm · peak {num(w.hr_peak)} · </>}
        {w.mean_met != null && <>{num(w.mean_met, 1)} MET · </>}
        {w.active_kcal != null && <>{num(w.active_kcal)} kcal · </>}
        {workoutOrigin(w)}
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
  const stepDays = stepsByDay(a.steps.hours);
  const steps = stepDays.get(d.key);
  const phoneKcal = kcalByDay(a.phone_kcal).get(d.key);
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
          {a.weight_kg == null
            ? <em>needs your weight (ring or Health Connect)</em>
            : phoneKcal != null
              ? <em>phone/watch: {num(phoneKcal)} kcal</em>
              : <em>by the ring, at {num(a.weight_kg, 1)} kg{a.weight_source === 'health' ? ' (Health Connect)' : ''}</em>}</div>
        <div className="tile"><span>Distance</span><b>{steps ? `${num(steps.distance_m / 1000, 1)}` : '—'}<small>km</small></b>
          <em>{steps?.measured ? 'measured by the phone' : 'from steps'}</em></div>
        <div className="tile"><span>Steps</span><b>{steps ? `≈ ${count(steps.steps)}` : '—'}</b><em>an estimate</em></div>
      </div>
      <StepsCard s={steps} stored={a.steps.stored_events} />
      <div className="card">
        <h2><span>Workouts</span><span>{workouts.length || ''}</span></h2>
        {workouts.length === 0
          ? <p className="sub">None this day.</p>
          : workouts.map((w) => <WorkoutCard key={`${w.start}-${w.source}`} w={w} />)}
        <p className="note">
          A workout Health Connect holds (from a watch or a workout app) names the ring's at the same
          time, and one the ring missed is added with the ring's heart rate and effort. Otherwise the
          kind is a guess from how hard you moved and your heart rate: Oura names workouts with a model
          in its cloud, which Open Ring doesn't have. Turn on exercise heart rate (Ring) and the ring
          detects workouts itself.
        </p>
      </div>
      {stepDays.size > 0 && (
        <div className="card">
          <h2><span>Steps, last {week.length} day{week.length === 1 ? '' : 's'}</span></h2>
          <Bars values={week.map((w) => stepDays.get(w.key)?.steps ?? null)} color="var(--light)"
            label="Steps by day" fromZero />
        </div>
      )}
      <div className="card">
        <h2><span>Active time, last {week.length} day{week.length === 1 ? '' : 's'}</span></h2>
        <Bars values={week.map((w) => (w.moderate_s + w.vigorous_s) / 60)} color="var(--primary)"
          label="Active minutes by day" fromZero />
      </div>
    </Page>
  );
}
