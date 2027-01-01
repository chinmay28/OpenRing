/**
 * The engine's API, as the client sees it. The shapes are the engine's
 * (`engine/src/api.rs`, `nights.rs`, `live.rs`), pinned on that side by
 * `tests/api.rs` and `nights::tests::a_night_as_json`: change both together.
 *
 * The client holds no domain logic: nights, baselines and stages all come
 * computed from the engine.
 */

export type Point = [unix: number, value: number];
export interface Series { points: Point[] }

export interface Baseline { mean: number; nights: number }
export interface Baselines {
  hr_lowest: Baseline | null;
  hrv_average: Baseline | null;
  temperature: Baseline | null;
  total_sleep_s: Baseline | null;
}

/** A bedtime is a night, or a daytime nap (`engine/src/naps.rs`): short, its midpoint from 09:00 to 21:00. */
export type SleepKind = 'night' | 'nap';

export interface Summary {
  id: number;
  kind: SleepKind;
  /** `ring`: from the ring's records; `oura`: only Oura's export has it (`engine/src/oura`). */
  source: 'ring' | 'oura';
  start_unix: number;
  end_unix: number;
  time_in_bed_s: number;
  total_sleep_s: number | null;
  efficiency: number | null;
  /** Where the night's stages come from, when it has any. */
  stages_source: StageSource | null;
  deep_s: number | null;
  light_s: number | null;
  rem_s: number | null;
  awake_s: number | null;
  /** 0–100, Open Ring's (`engine/src/scores.rs`); null when it can't be scored. */
  sleep_score: number | null;
  readiness_score: number | null;
  hr_lowest: number | null;
  hr_average: number | null;
  hrv_average: number | null;
  temperature: number | null;
  temperature_deviation: number | null;
  spo2_average: number | null;
  /** Dips of 3 points or more in blood oxygen, per hour asleep: an estimate. */
  breathing_dips_per_hour: number | null;
  baselines: Baselines;
}

/** Stage codes, one per `epoch_s` from the night's start. */
export const DEEP = 0, LIGHT = 1, REM = 2, AWAKE = 3;

/**
 * `ring`: the ring's own hypnogram; `estimated`: staged from the night's
 * beats, motion and temperature; `oura`: Oura's, from its export.
 */
export type StageSource = 'ring' | 'estimated' | 'oura';

export interface Stages {
  source: StageSource;
  epoch_s: number;
  codes: number[];
  total_sleep_s: number;
  deep_s: number;
  light_s: number;
  rem_s: number;
  awake_s: number;
  onset_latency_s: number;
  wake_count: number;
  efficiency: number;
  /** Awake between falling asleep and the last waking. */
  waso_s: number;
  /** From falling asleep to the first REM; null without REM. */
  rem_latency_s: number | null;
  longest_deep_s: number;
}

/**
 * One part of a score. `value` is in the unit its key implies: hours for
 * `total_sleep`, `rem`, `deep`, `latency`, `timing` (from 03:00) and
 * `sleep_balance`; a 0–1 share for `efficiency`, `restfulness` (awake) and
 * `recovery`; bpm over usual for `resting_hr`; a ratio for `hrv_balance`;
 * °C for `temperature`; active MET-minutes for `previous_day` and
 * `activity_balance`; the sleep score for `previous_night`.
 */
export interface Contributor { key: string; weight: number; score: number | null; value: number | null }
export interface Score { score: number; contributors: Contributor[]; provisional: boolean }

/**
 * A night's blood oxygen (`engine/src/spo2.rs`). `percent`: the ring's own
 * percentages; `ratio`: converted from its red/infrared ratios with
 * upstream's calibration. `below_90` is a 0–1 share of the readings.
 */
export interface Spo2 {
  source: 'percent' | 'ratio';
  average: number;
  lowest: number;
  below_90: number;
  readings: number;
  dips: number;
  dips_per_hour: number;
  breathing: 'few' | 'some' | 'frequent';
}

/** Oura's own numbers for a night, from its export. The scores are the day's, on its longest sleep. */
export interface OuraReference {
  sleep_score: number | null;
  readiness_score: number | null;
  total_sleep_s: number | null;
  /** 0–1. */
  efficiency: number | null;
  deep_s: number | null;
  light_s: number | null;
  rem_s: number | null;
  awake_s: number | null;
  hr_lowest: number | null;
  hr_average: number | null;
  hrv_average: number | null;
  temperature_deviation: number | null;
  spo2_average: number | null;
}

export interface Night extends Summary {
  /** Oura's numbers for this night, when its export has it. */
  oura: OuraReference | null;
  stages: Stages | null;
  scores: { sleep: Score | null; readiness: Score | null };
  spo2: Spo2 | null;
  series: { hr: Series; hrv: Series; temperature: Series; spo2: Series };
}

export interface Available {
  stages: StageSource | 'pending';
  /** Nights whose stages are being estimated now. */
  estimating: number;
  hr: boolean;
  hrv: boolean;
  temperature: boolean;
  spo2: boolean;
}

/** One local day's sleep: the nights that ended on it and its naps. Asleep where staged, else in bed. */
export interface SleepDay {
  /** Local date, `YYYY-MM-DD`; `start` is its midnight. */
  date: string;
  start: number;
  /** Null when no night ended this day. */
  night_s: number | null;
  naps: number;
  nap_s: number;
  total_s: number;
}

export interface NightList {
  /** Oldest first. Never a nap. */
  nights: Summary[];
  /** Daytime naps, oldest first; their baselines are earlier naps'. */
  naps: Summary[];
  /** Only days with some sleep, oldest first. */
  days: SleepDay[];
  undated_nights: number;
  available: Available;
}

/** `GET /api/events` (`engine/src/events.rs`). */
export interface EventKind {
  tag: number;
  name: string;
  count: number;
  /** When the newest one happened; null when the ring's clock can't date it. */
  latest_unix: number | null;
}

export interface EventEntry {
  tag: number;
  name: string;
  unix: number | null;
  /** The decoder's fields. */
  data: unknown;
}

export interface EventLog {
  total: number;
  /** The most frequent first. */
  kinds: EventKind[];
  /** The newest (up to 100), newest first. */
  recent: EventEntry[];
}

/** `GET /api/activity`: quarter hours of the ring's MET levels, and workouts. */
export interface ActivityBucket {
  start: number; worn_s: number; light_s: number; moderate_s: number; vigorous_s: number;
  met_minutes: number; active_kcal: number | null;
}
export type LooksLike = 'running' | 'walking' | 'vigorous' | 'strength' | 'other';
export interface Workout {
  /** `health`: a workout Health Connect holds that the ring didn't catch (the numbers are still the ring's). */
  start: number; end: number; source: 'ring' | 'movement' | 'health'; looks_like: LooksLike;
  /** Health Connect's label for it (`strength_training`…), when it holds one: not a guess. */
  kind: string | null; title: string | null;
  mean_met: number | null; peak_met: number | null; hr_average: number | null; hr_peak: number | null;
  active_kcal: number | null;
}
/**
 * One hour of steps: each estimate the hour has (the ring's motion records,
 * the ring's MET levels, the phone's own count) and their mean. Estimates,
 * all of them: nothing reads a step count off the ring.
 */
export interface StepHour {
  start: number; motion: number | null; met: number | null; phone: number | null; steps: number;
  /** Metres: Health Connect's measurement when it has the hour, else the steps × 0.762. */
  distance_m: number; distance_measured: boolean;
}
export type StepSource = 'motion' | 'met' | 'phone';
export interface Steps {
  estimated: boolean;
  sources: StepSource[];
  /** Oldest first. */
  hours: StepHour[];
  /** The ring's own step events, kept for when a decoder can read them. */
  stored_events: number;
}
export interface Activity {
  bin_seconds: number;
  buckets: ActivityBucket[];
  /** Newest first. */
  sessions: Workout[];
  weight_kg: number | null;
  /** Where the weight came from: the ring's profile or Health Connect (measured). */
  weight_source: 'ring' | 'health' | null;
  steps: Steps;
  /** Active calories Health Connect holds (a watch's, the phone's), by the hour. */
  phone_kcal: { start: number; kcal: number }[];
  undated: number;
}

/** `GET /api/body`: weights over time. */
export interface Weight { time: number; kg: number }
/** A 15-minute slot's state: heart rate above usual and HRV below push it up. */
export type StressState = 'stressed' | 'engaged' | 'relaxed' | 'restored';

export interface StressSlot { start: number; state: StressState; z: number; hr: number; rmssd: number }

export interface StressDay {
  /** Local date, `YYYY-MM-DD`; `start` is its midnight. */
  date: string;
  start: number;
  stressed_s: number;
  engaged_s: number;
  relaxed_s: number;
  restored_s: number;
  measured_s: number;
  /** Null under an hour measured. */
  summary: 'stressful' | 'normal' | 'restored' | null;
  /** 0–1: the night that ended this day. */
  sleep_recovery: number | null;
  slots: StressSlot[];
}

export type ResilienceLevel = 'limited' | 'adequate' | 'solid' | 'strong' | 'exceptional';

export interface Resilience {
  level: ResilienceLevel;
  index: number;
  days: number;
  sleep_recovery: number;
  daytime_recovery: number | null;
  stress_load: number | null;
  provisional: boolean;
}

/** `GET /api/stress` (`engine/src/stress.rs`): Open Ring's own, from daytime heart rate and HRV. */
export interface Stress {
  /** Oldest first. */
  days: StressDay[];
  resilience: Resilience | null;
  baseline: { hr: number; rmssd: number; slots: number } | null;
  missing: 'no_daytime_hr' | 'baseline' | null;
  slots: number;
  slots_needed: number;
}

/** `GET /api/vo2max` (`engine/src/vo2max.rs`), ml/kg/min. */
export interface Vo2Reading { time: number; value: number }
export interface Vo2Max {
  /** A fresh measurement (Health Connect) when there is one, else the estimate. */
  current: { value: number; source: 'measured' | 'estimate'; time: number } | null;
  /** From resting heart rate and the ring profile's age. */
  estimate: { value: number; resting_hr: number; nights: number; hr_max: number; age: number } | null;
  /** The estimate night by night, oldest first. */
  estimates: Point[];
  measured: Vo2Reading[];
  /** The middle of the range for the profile's age (and sex). */
  typical: number | null;
  level: 'low' | 'below_average' | 'average' | 'above_average' | 'high' | null;
  /** Why there's no estimate. */
  missing: 'age' | 'nights' | null;
}

export interface Body {
  /** Measured (Health Connect), oldest first. */
  weights: Weight[];
  /** The ring profile's, and when it was set (0: unknown). */
  ring_weight: Weight | null;
}

/** `GET`/`PATCH /api/ring/features`: the ring's measurements, as last read. */
export interface Feature { id: number; name: string; mode: number | null; on: boolean | null }
export interface Features { read_unix: number | null; features: Feature[] }

/** `POST /api/data/export`. */
export interface Export { name: string; bytes: number }

/** `POST /api/data/import`: the events the database gained, and how many it holds now. */
export interface ImportReport { added: number; events: number }

/** `GET /api/data/oura`: what is kept of Oura's exports. `first` and `last` are days, `YYYY-MM-DD`. */
export interface OuraStatus { sleeps: number; days: number; first: string | null; last: string | null }
/** `POST /api/data/oura`: what an export added, and what is kept now. */
export interface OuraReport extends OuraStatus { added_sleeps: number; added_days: number }

export interface Health { version: string; upstream_rev: string; api_level: number }

export type JobState = 'idle' | 'running' | 'succeeded' | 'failed';
export interface SyncStatus {
  state: JobState;
  /** While running: where it is. */
  progress:
    | { phase: 'connecting' | 'authenticating' | 'preparing' | 'finishing' }
    | { phase: 'draining'; events_synced: number; bytes_left: number }
    | null;
  started_unix: number | null;
  finished_unix: number | null;
  error: string | null;
  last_success: { finished_unix: number; report: SyncReport } | null;
}
export interface SyncReport {
  serial: string;
  events_synced: number;
  inserted: number;
  next_cursor: number;
  battery_percent: number | null;
}

export interface RingSummary {
  configured: boolean;
  has_key: boolean;
  address: string | null;
  link: { kind: string; shell?: boolean; ring?: string };
  device: {
    serial: string;
    hardware_id: string;
    firmware: string;
    api_version: string;
    last_sync_unix: number;
    cursor: number;
  } | null;
  battery: { percent: number; captured_unix: number } | null;
  events: { total: number; decoded: number };
  sync: SyncStatus;
}

export type LiveState = 'idle' | 'waiting' | 'connecting' | 'streaming' | 'ended' | 'failed';
export interface LiveStatus { state: LiveState; message: string | null }
export interface Beat { bpm: number; ibi_ms: number; unix_ms: number }

export interface HomeApiConfig {
  url: string;
  category?: string;
  every_minutes?: number;
  backup_key?: boolean;
}
export interface PushReport { written: number; unchanged: number }
export interface HomeApiStatus {
  configured: boolean;
  /** The address, its password replaced. */
  url: string | null;
  category: string | null;
  every_minutes: number | null;
  backup_key: boolean;
  last_attempt_unix: number | null;
  last_success_unix: number | null;
  last_error: string | null;
  last_report: PushReport | null;
}

/** The API minimum this client needs (`version::API_LEVEL`). */
export const API_LEVEL = 15;

export class ApiError extends Error {
  constructor(readonly status: number, message: string) {
    super(message);
  }
}

export interface Api {
  health(): Promise<Health>;
  ring(): Promise<RingSummary>;
  syncStatus(): Promise<SyncStatus>;
  startSync(): Promise<SyncStatus>;
  nights(): Promise<NightList>;
  night(id: number): Promise<Night>;
  events(): Promise<EventLog>;
  exportData(): Promise<Export>;
  /** Add an export's records to the database; the file is the request's body. */
  importData(file: Blob): Promise<ImportReport>;
  oura(): Promise<OuraStatus>;
  /** Add Oura's account export (its zip, or one CSV file of it); the file is the request's body. */
  importOura(file: Blob): Promise<OuraReport>;
  clearOura(): Promise<void>;
  activity(): Promise<Activity>;
  body(): Promise<Body>;
  vo2max(): Promise<Vo2Max>;
  stress(): Promise<Stress>;
  features(): Promise<Features>;
  readFeatures(): Promise<Features>;
  setFeatures(changes: { id: number; on: boolean }[]): Promise<Features>;
  factoryReset(confirm: string): Promise<void>;
  redecode(): Promise<{ decoded: number; total: number }>;
  homeapi(): Promise<HomeApiStatus>;
  setHomeapi(config: HomeApiConfig): Promise<{ version: string }>;
  clearHomeapi(): Promise<void>;
  pushHomeapi(): Promise<PushReport>;
  /** Live heart rate; call the returned function to stop. */
  live(on: { status(s: LiveStatus): void; beat(b: Beat): void }): () => void;
}

type Fetch = (input: string, init?: RequestInit) => Promise<Response>;
type Source = (url: string) => Pick<EventSource, 'addEventListener' | 'close'>;

/** The engine at this page's origin (the cookie the shell set rides along). */
export function httpApi(
  fetcher: Fetch = (i, init) => fetch(i, init),
  source: Source = (url) => new EventSource(url),
): Api {
  async function call<T>(method: string, path: string, body?: unknown): Promise<T> {
    const init: RequestInit = { method, credentials: 'same-origin' };
    if (body instanceof Blob) {
      // A file goes as it is: the browser streams it, however large.
      init.body = body;
      init.headers = { 'Content-Type': 'application/octet-stream' };
    } else if (body !== undefined) {
      init.body = JSON.stringify(body);
      init.headers = { 'Content-Type': 'application/json' };
    }
    const res = await fetcher(path, init);
    const text = await res.text();
    const answer: unknown = text ? JSON.parse(text) : null;
    if (!res.ok) {
      const msg = (answer as { error?: string } | null)?.error ?? `${res.status}`;
      throw new ApiError(res.status, msg);
    }
    return answer as T;
  }
  return {
    health: () => call('GET', '/api/health'),
    ring: () => call('GET', '/api/ring'),
    syncStatus: () => call('GET', '/api/ring/sync'),
    startSync: () => call('POST', '/api/ring/sync'),
    nights: () => call('GET', '/api/nights'),
    night: (id) => call('GET', `/api/nights/${id}`),
    events: () => call('GET', '/api/events'),
    exportData: () => call('POST', '/api/data/export'),
    importData: (file) => call('POST', '/api/data/import', file),
    oura: () => call('GET', '/api/data/oura'),
    importOura: (file) => call('POST', '/api/data/oura', file),
    clearOura: () => call('DELETE', '/api/data/oura'),
    activity: () => call('GET', '/api/activity'),
    body: () => call('GET', '/api/body'),
    vo2max: () => call('GET', '/api/vo2max'),
    stress: () => call('GET', '/api/stress'),
    features: () => call('GET', '/api/ring/features'),
    readFeatures: () => call('POST', '/api/ring/features/read'),
    setFeatures: (changes) => call('PATCH', '/api/ring/features', { changes }),
    factoryReset: (confirm) => call('POST', '/api/ring/factory-reset', { confirm }),
    redecode: () => call('POST', '/api/data/redecode'),
    homeapi: () => call('GET', '/api/homeapi'),
    setHomeapi: (config) => call('PUT', '/api/homeapi', config),
    clearHomeapi: () => call('DELETE', '/api/homeapi'),
    pushHomeapi: () => call('POST', '/api/homeapi/push'),
    live(on) {
      const es = source('/api/live/hr');
      es.addEventListener('status', (e) => on.status(JSON.parse((e as MessageEvent).data)));
      es.addEventListener('beat', (e) => on.beat(JSON.parse((e as MessageEvent).data)));
      return () => es.close();
    },
  };
}
