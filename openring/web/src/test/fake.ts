/** An in-memory engine for page tests: fixtures plus a record of calls. */
import type { Activity, Api, SleepDay, Body, Stress, StressDay, StressState, Vo2Max, Beat, EventLog, Features, Export, ImportReport, OuraReport, OuraStatus, HomeApiConfig, HomeApiStatus, LiveStatus, Night, NightList, RingSummary, Summary, SyncStatus } from '../api.ts';
import { ApiError } from '../api.ts';

/** 1 Dec 2025, 23:00 UTC. */
export const T0 = 1_764_630_000;
const DAY = 86_400;

export function summary(i: number, over: Partial<Summary> = {}): Summary {
  const start = T0 + i * DAY;
  return {
    id: start, kind: 'night', source: 'ring', start_unix: start, end_unix: start + 8 * 3600, time_in_bed_s: 8 * 3600,
    total_sleep_s: 7 * 3600 + 30 * 60, efficiency: 0.94,
    stages_source: 'ring', deep_s: 5400, light_s: 13_500, rem_s: 7 * 3600 + 30 * 60 - 5400 - 13_500, awake_s: 1800,
    sleep_score: 84, readiness_score: 79,
    hr_lowest: 48, hr_average: 53.2,
    hrv_average: 61.5, temperature: 35.4, temperature_deviation: 0.3, spo2_average: 96.5, breathing_dips_per_hour: 1.2,
    baselines: {
      hr_lowest: i > 0 ? { mean: 50, nights: i } : null,
      hrv_average: i > 0 ? { mean: 55, nights: i } : null,
      temperature: i > 0 ? { mean: 35.1, nights: i } : null,
      total_sleep_s: i > 0 ? { mean: 7 * 3600, nights: i } : null,
    },
    ...over,
  };
}

/** A 45-minute nap at 14:00 UTC on the day night `i` ended, as the engine sends one: no scores. */
export function nap(i: number, over: Partial<Summary> = {}): Summary {
  const start = T0 + i * DAY + 15 * 3600;
  return summary(i, {
    id: start, kind: 'nap', start_unix: start, end_unix: start + 45 * 60, time_in_bed_s: 45 * 60,
    total_sleep_s: 40 * 60, efficiency: 0.89, deep_s: 0, light_s: 40 * 60, rem_s: 0, awake_s: 5 * 60,
    sleep_score: null, readiness_score: null, hr_lowest: 58, hr_average: 61, hrv_average: 45,
    temperature_deviation: null, spo2_average: null, breathing_dips_per_hour: null,
    baselines: { hr_lowest: null, hrv_average: null, temperature: null, total_sleep_s: null },
    ...over,
  });
}

/** The engine's `days` for these nights and naps (UTC days, by where each ends). */
export function sleepDays(nights: Summary[], naps: Summary[]): SleepDay[] {
  const days = new Map<number, SleepDay>();
  const dayOf = (s: Summary) => {
    const start = Math.floor(s.end_unix / DAY) * DAY;
    let d = days.get(start);
    if (!d) {
      d = { date: new Date(start * 1000).toISOString().slice(0, 10), start, night_s: null, naps: 0, nap_s: 0, total_s: 0 };
      days.set(start, d);
    }
    return d;
  };
  const asleep = (s: Summary) => s.total_sleep_s ?? s.time_in_bed_s;
  for (const n of nights) { const d = dayOf(n); d.night_s = (d.night_s ?? 0) + asleep(n); }
  for (const n of naps) { const d = dayOf(n); d.naps += 1; d.nap_s += asleep(n); }
  return [...days.values()].sort((a, b) => a.start - b.start)
    .map((d) => ({ ...d, total_s: (d.night_s ?? 0) + d.nap_s }));
}

export function night(s: Summary, over: Partial<Night> = {}): Night {
  const codes = [...Array(120).fill(1), ...Array(240).fill(0), ...Array(240).fill(2), ...Array(360).fill(1)];
  return {
    ...s,
    oura: null,
    stages: {
      source: 'ring', epoch_s: 30, codes, total_sleep_s: 28_800, deep_s: 7200, light_s: 14_400,
      rem_s: 7200, awake_s: 0, onset_latency_s: 0, wake_count: 0, efficiency: 1,
      waso_s: 0, rem_latency_s: 7200, longest_deep_s: 7200,
    },
    scores: {
      sleep: { score: s.sleep_score ?? 84, provisional: false, contributors: [
        { key: 'total_sleep', weight: 35, score: 89, value: 7.5 },
        { key: 'restfulness', weight: 15, score: 80, value: 0.04 },
        { key: 'efficiency', weight: 10, score: 100, value: 0.94 },
        { key: 'rem', weight: 10, score: 95, value: 1.6 },
        { key: 'deep', weight: 10, score: 85, value: 1.0 },
        { key: 'latency', weight: 10, score: 100, value: 0.2 },
        { key: 'timing', weight: 10, score: 60, value: 2.8 },
      ] },
      readiness: { score: s.readiness_score ?? 79, provisional: true, contributors: [
        { key: 'resting_hr', weight: 17, score: 95, value: -2 },
        { key: 'previous_night', weight: 15, score: 84, value: 84 },
        { key: 'hrv_balance', weight: 15, score: 80, value: 0.95 },
        { key: 'temperature', weight: 13, score: 95, value: 0.3 },
        { key: 'sleep_balance', weight: 12, score: 75, value: 7 },
        { key: 'previous_day', weight: 10, score: null, value: null },
        { key: 'recovery', weight: 10, score: 100, value: 0.35 },
        { key: 'activity_balance', weight: 8, score: null, value: null },
      ] },
    },
    spo2: { source: 'ratio', average: 96.5, lowest: 89.4, below_90: 0.004, readings: 900, dips: 9, dips_per_hour: 1.2, breathing: 'few' },
    series: {
      hr: { points: [[s.start_unix, 55], [s.start_unix + 300, 50], [s.start_unix + 600, 48]] },
      hrv: { points: [[s.start_unix, 50], [s.start_unix + 300, 62]] },
      temperature: { points: [[s.start_unix, 35.3], [s.start_unix + 3600, 35.5]] },
      spo2: { points: [[s.start_unix, 96.8], [s.start_unix + 300, 96.1]] },
    },
    ...over,
  };
}

export function syncIdle(over: Partial<SyncStatus> = {}): SyncStatus {
  return { state: 'idle', progress: null, started_unix: null, finished_unix: null, error: null, last_success: null, ...over };
}

export function ring(over: Partial<RingSummary> = {}): RingSummary {
  return {
    configured: true, has_key: true, address: 'A0:38:F8:00:11:22',
    link: { kind: 'relay', shell: true, ring: 'disconnected' },
    device: { serial: 'RNGTEST1', hardware_id: 'x', firmware: '3.4.3', api_version: '1.0', last_sync_unix: T0, cursor: 3 },
    battery: { percent: 72, captured_unix: T0 },
    events: { total: 2, decoded: 2 },
    sync: syncIdle(),
    ...over,
  };
}

/** A day with a morning walk the ring caught and an evening run found from movement. */
export function activity(over: Partial<Activity> = {}): Activity {
  const day = T0 + 9 * 3600; // 2 Dec 2025, 08:00 UTC
  const buckets = Array.from({ length: 8 }, (_, i) => ({
    start: day + i * 900, worn_s: 900, light_s: 300, moderate_s: i < 2 ? 600 : 0, vigorous_s: i === 7 ? 600 : 0,
    met_minutes: 40, active_kcal: 25,
  }));
  return {
    bin_seconds: 60, buckets,
    sessions: [
      { start: day + 6300, end: day + 8100, source: 'movement', looks_like: 'running', mean_met: 9.1, peak_met: 11,
        hr_average: 152, hr_peak: 171, active_kcal: 310, kind: null, title: null },
      { start: day, end: day + 1800, source: 'ring', looks_like: 'walking', mean_met: 3.8, peak_met: 4.4,
        hr_average: 101, hr_peak: 118, active_kcal: 95, kind: null, title: null },
    ],
    weight_kg: 75, undated: 0,
    steps: { estimated: true, sources: ['motion', 'met', 'phone'], stored_events: 12, hours: [
      { start: day, motion: 2400, met: 3000, phone: 3300, steps: 2900, distance_m: 2400, distance_measured: true },
      { start: day + 3600, motion: 300, met: 0, phone: null, steps: 150, distance_m: 114, distance_measured: false },
    ] },
    weight_source: 'ring',
    phone_kcal: [{ start: day, kcal: 140 }, { start: day + 3600, kcal: 35.5 }],
    ...over,
  };
}

export function features(): Features {
  return { read_unix: T0, features: [
    { id: 2, name: 'Daytime heart rate', mode: 1, on: true },
    { id: 11, name: 'Step motion (real steps)', mode: 0, on: false },
    { id: 3, name: 'Exercise heart rate', mode: 0, on: false },
    { id: 4, name: 'Blood oxygen (SpO2)', mode: 1, on: true },
    { id: 8, name: 'Resting heart rate', mode: null, on: null },
  ] };
}

export class FakeApi implements Api {
  list: NightList = { nights: [summary(0), summary(1), summary(2)], naps: [],
    days: sleepDays([summary(0), summary(1), summary(2)], []), undated_nights: 0,
    available: { stages: 'ring', estimating: 0, hr: true, hrv: true, temperature: true, spo2: true } };
  details = new Map<number, Night>();
  ringState: RingSummary = ring();
  syncs: SyncStatus[] = [];
  calls: string[] = [];
  apiLevel = 15;
  log: EventLog = { total: 0, kinds: [], recent: [] };
  home: HomeApiStatus = { configured: false, url: null, category: null, every_minutes: null, backup_key: false,
    last_attempt_unix: null, last_success_unix: null, last_error: null, last_report: null };
  homeSet: HomeApiConfig[] = [];
  homeRefuse: string | null = null;
  listener: { status(s: LiveStatus): void; beat(b: Beat): void } | null = null;
  liveStops = 0;

  async health() { this.calls.push('health'); return { version: 'v0.0.0', upstream_rev: 'ef5d6c3', api_level: this.apiLevel }; }
  async ring() { this.calls.push('ring'); return this.ringState; }
  async syncStatus() { this.calls.push('syncStatus'); return this.syncs.shift() ?? syncIdle({ state: 'succeeded' }); }
  async startSync() { this.calls.push('startSync'); return syncIdle({ state: 'running' }); }
  async nights() { this.calls.push('nights'); return this.list; }
  async night(id: number) {
    this.calls.push(`night ${id}`);
    const s = [...this.list.nights, ...this.list.naps].find((n) => n.id === id);
    if (!s) throw new ApiError(404, 'no such night');
    return this.details.get(id) ?? (s.kind === 'nap' ? night(s, { scores: { sleep: null, readiness: null }, spo2: null }) : night(s));
  }
  exported: Export | null = { name: 'openring-2026-12-18.sqlite', bytes: 73728 };
  async exportData() {
    this.calls.push('exportData');
    if (!this.exported) throw new ApiError(404, 'nothing to export yet: sync the ring first');
    return this.exported;
  }
  imported: Blob[] = [];
  importRefuse: string | null = null;
  importReport: ImportReport = { added: 1200, events: 4800 };
  async importData(file: Blob) {
    this.calls.push('importData');
    this.imported.push(file);
    if (this.importRefuse) throw new ApiError(400, this.importRefuse);
    return this.importReport;
  }
  ouraKept: OuraStatus = { sleeps: 0, days: 0, first: null, last: null };
  ouraUploads: Blob[] = [];
  ouraRefuse: string | null = null;
  ouraReport: OuraReport = { added_sleeps: 31, added_days: 30, sleeps: 412, days: 400, first: '2025-11-01', last: '2026-12-30' };
  async oura() { this.calls.push('oura'); return this.ouraKept; }
  async importOura(file: Blob) {
    this.calls.push('importOura');
    this.ouraUploads.push(file);
    if (this.ouraRefuse) throw new ApiError(400, this.ouraRefuse);
    const { added_sleeps: _s, added_days: _d, ...kept } = this.ouraReport;
    this.ouraKept = kept;
    return this.ouraReport;
  }
  async clearOura() {
    this.calls.push('clearOura');
    this.ouraKept = { sleeps: 0, days: 0, first: null, last: null };
  }
  act: Activity = activity();
  async activity() { this.calls.push('activity'); return this.act; }
  bodyData: Body = { weights: [], ring_weight: null };
  async body() { this.calls.push('body'); return this.bodyData; }
  vo2: Vo2Max = {
    current: { value: 48.2, source: 'estimate', time: T0 + 2 * DAY },
    estimate: { value: 48.2, resting_hr: 52, nights: 3, hr_max: 180, age: 40 },
    estimates: [[T0 + 2 * DAY, 48.2]],
    measured: [],
    typical: 38.5,
    level: 'high',
    missing: null,
  };
  async vo2max() { this.calls.push('vo2max'); return this.vo2; }
  stressData: Stress = stressFixture();
  async stress() { this.calls.push('stress'); return this.stressData; }
  feats: Features = { read_unix: null, features: [] };
  onRing: Features = features();
  async features() { this.calls.push('features'); return this.feats; }
  async readFeatures() { this.calls.push('readFeatures'); this.feats = this.onRing; return this.feats; }
  async setFeatures(changes: { id: number; on: boolean }[]) {
    this.calls.push(`setFeatures ${changes.map((c) => `${c.id}=${c.on}`).join(',')}`);
    this.onRing = { ...this.onRing, features: this.onRing.features.map((f) => {
      const c = changes.find((x) => x.id === f.id);
      return c ? { ...f, on: c.on, mode: c.on ? 1 : 0 } : f;
    }) };
    this.feats = this.onRing;
    return this.feats;
  }
  resets: string[] = [];
  async factoryReset(confirm: string) {
    this.resets.push(confirm);
    if (confirm.toUpperCase() !== 'RNGTEST1' && !'RNGTEST1'.endsWith(confirm.toUpperCase())) {
      throw new ApiError(400, "type the ring's serial (RNGTEST1) to confirm");
    }
  }
  async redecode() { this.calls.push('redecode'); return { decoded: 838, total: 840 }; }
  async events() { this.calls.push('events'); return this.log; }
  async homeapi() { this.calls.push('homeapi'); return this.home; }
  async setHomeapi(c: HomeApiConfig) {
    this.homeSet.push(c);
    if (this.homeRefuse) throw new ApiError(502, this.homeRefuse);
    this.home = { ...this.home, configured: true, url: c.url.replace(/:[^:@/]*@/, ':•••@'), category: c.category ?? 'openring',
      every_minutes: c.every_minutes ?? 60, backup_key: c.backup_key ?? false };
    return { version: 'v2026.12.99' };
  }
  async clearHomeapi() { this.calls.push('clearHomeapi'); this.home = { ...this.home, configured: false, url: null }; }
  async pushHomeapi() {
    this.calls.push('pushHomeapi');
    this.home = { ...this.home, last_attempt_unix: 1, last_success_unix: 1, last_report: { written: 3, unchanged: 0 } };
    return { written: 3, unchanged: 0 };
  }
  live(on: { status(s: LiveStatus): void; beat(b: Beat): void }) {
    this.listener = on;
    return () => { this.liveStops += 1; this.listener = null; };
  }
}

/** A day of slots, 09:00–17:00 local, from a list of states. */
export function stressDay(start: number, states: StressState[], over: Partial<StressDay> = {}): StressDay {
  const total = (s: StressState) => states.filter((x) => x === s).length * 900;
  return {
    date: new Date(start * 1000).toISOString().slice(0, 10), start,
    stressed_s: total('stressed'), engaged_s: total('engaged'), relaxed_s: total('relaxed'), restored_s: total('restored'),
    measured_s: states.length * 900, summary: 'normal', sleep_recovery: 0.82,
    slots: states.map((state, i) => ({ start: start + 9 * 3600 + i * 900, state, z: 0, hr: 72, rmssd: 38 })),
    ...over,
  };
}

export function stressFixture(): Stress {
  const midnight = new Date(2025, 11, 4).getTime() / 1000;
  const week = ['stressed', 'stressed', 'engaged', 'engaged', 'relaxed', 'restored', 'restored', 'restored'] as StressState[];
  return {
    days: [
      stressDay(midnight - 86_400, ['engaged', 'relaxed', 'restored', 'restored'], { summary: null }),
      stressDay(midnight, week, { summary: 'normal' }),
    ],
    resilience: { level: 'solid', index: 0.62, days: 9, sleep_recovery: 0.8, daytime_recovery: 0.44, stress_load: 0.21, provisional: false },
    baseline: { hr: 71.5, rmssd: 39.2, slots: 120 },
    missing: null, slots: 120, slots_needed: 24,
  };
}
