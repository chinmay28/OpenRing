/** An in-memory engine for page tests: fixtures plus a record of calls. */
import type { Api, Beat, EventLog, Export, HomeApiConfig, HomeApiStatus, LiveStatus, Night, NightList, RingSummary, Summary, SyncStatus } from '../api.ts';
import { ApiError } from '../api.ts';

/** 1 Dec 2025, 23:00 UTC. */
export const T0 = 1_764_630_000;
const DAY = 86_400;

export function summary(i: number, over: Partial<Summary> = {}): Summary {
  const start = T0 + i * DAY;
  return {
    id: start, start_unix: start, end_unix: start + 8 * 3600, time_in_bed_s: 8 * 3600,
    total_sleep_s: 7 * 3600 + 30 * 60, efficiency: 0.94, hr_lowest: 48, hr_average: 53.2,
    hrv_average: 61.5, temperature: 35.4, temperature_deviation: 0.3, spo2_average: 96.5,
    baselines: {
      hr_lowest: i > 0 ? { mean: 50, nights: i } : null,
      hrv_average: i > 0 ? { mean: 55, nights: i } : null,
      temperature: i > 0 ? { mean: 35.1, nights: i } : null,
      total_sleep_s: i > 0 ? { mean: 7 * 3600, nights: i } : null,
    },
    ...over,
  };
}

export function night(s: Summary, over: Partial<Night> = {}): Night {
  const codes = [...Array(120).fill(1), ...Array(240).fill(0), ...Array(240).fill(2), ...Array(360).fill(1)];
  return {
    ...s,
    stages: {
      source: 'ring', epoch_s: 30, codes, total_sleep_s: 28_800, deep_s: 7200, light_s: 14_400,
      rem_s: 7200, awake_s: 0, onset_latency_s: 0, wake_count: 0, efficiency: 1,
    },
    series: {
      hr: { points: [[s.start_unix, 55], [s.start_unix + 300, 50], [s.start_unix + 600, 48]] },
      hrv: { points: [[s.start_unix, 50], [s.start_unix + 300, 62]] },
      temperature: { points: [[s.start_unix, 35.3], [s.start_unix + 3600, 35.5]] },
      spo2: { points: [] },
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

export class FakeApi implements Api {
  list: NightList = { nights: [summary(0), summary(1), summary(2)], undated_nights: 0,
    available: { stages: 'ring', hr: true, hrv: true, temperature: true, spo2: true } };
  details = new Map<number, Night>();
  ringState: RingSummary = ring();
  syncs: SyncStatus[] = [];
  calls: string[] = [];
  apiLevel = 3;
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
    const s = this.list.nights.find((n) => n.id === id);
    if (!s) throw new ApiError(404, 'no such night');
    return this.details.get(id) ?? night(s);
  }
  exported: Export | null = { name: 'openring-2026-12-18.sqlite', bytes: 73728 };
  async exportData() {
    this.calls.push('exportData');
    if (!this.exported) throw new ApiError(404, 'nothing to export yet: sync the ring first');
    return this.exported;
  }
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
