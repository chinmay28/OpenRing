import { describe, expect, it, vi } from 'vitest';
import { act, cleanup as cleanupNative, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router-dom';
import { App } from '../app.tsx';
import { FakeApi, T0, activity, nap, night, sleepDays, stressFixture, summary, syncIdle } from '../test/fake.ts';
import { byDay, dayKey, kcalByDay, kindName, stepsByDay, workoutName, workoutOrigin } from './activity.tsx';
import { temp, tempDelta } from '../units.ts';
import { lastDays, lastSleepDays, meanOf, napStats, recentWeights, stageMix } from './trends.tsx';
import { ESTIMATING_POLL_MS, compared, napsAfter, ouraScored, stageShares } from './night.tsx';
import { exportDay, ouraAdded, ouraKept } from './oura.tsx';
import { scoreWord } from '../components/scores.tsx';
import { parseAccess } from './phonesteps.tsx';
import { keepRecent } from './live.tsx';
import { syncText } from './ring.tsx';
import { fields, when } from './events.tsx';
import { size } from './data.tsx';
import { pushText } from './homeapi.tsx';

function show(api: FakeApi, path = '/') {
  return render(<MemoryRouter initialEntries={[path]}><App api={api} /></MemoryRouter>);
}

describe('Night', () => {
  it('shows the latest night with its stages and how it compares', async () => {
    const api = new FakeApi();
    show(api);
    expect(await screen.findByRole('heading', { name: 'Last night' })).toBeInTheDocument();
    expect(await screen.findByText('Wed 3 → Thu 4 Dec')).toBeInTheDocument();
    expect(api.calls).toContain(`night ${T0 + 2 * 86_400}`);
    expect(document.querySelector('.big')).toHaveTextContent('7h 30m');
    expect(screen.getByRole('img', { name: 'Sleep stages' })).toBeInTheDocument();
    // 48 against a usual 50: lower resting heart rate reads as good.
    const tile = screen.getByText('Lowest HR').closest('.tile') as HTMLElement;
    expect(within(tile).getByText('−2 vs usual')).toHaveClass('up');
    expect(screen.getByLabelText('Earlier night')).toHaveAttribute('href', `/night/${T0 + 86_400}`);
    expect(screen.queryByLabelText('Later night')).toBeNull();
  });

  it('opens an earlier night', async () => {
    const api = new FakeApi();
    show(api, `/night/${T0}`);
    expect(await screen.findByText('Mon 1 → Tue 2 Dec')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Night' })).toBeInTheDocument();
    expect(screen.getByLabelText('Later night')).toBeInTheDocument();
  });

  it('shows the time in each stage and the details', async () => {
    show(new FakeApi());
    const list = await screen.findByRole('list', { name: 'Time in each stage' });
    const deep = within(list).getAllByRole('listitem')[0]!;
    expect(deep).toHaveTextContent('Deep2h 00m25%');
    expect(within(list).getAllByRole('listitem')[3]).toHaveTextContent(/^Awake0m$/);
    expect(screen.getByText('from the ring')).toBeInTheDocument();
    const facts = document.querySelector('dl.facts') as HTMLElement;
    expect(within(facts).getByText('First REM after').parentElement).toHaveTextContent('2h 00m');
    expect(within(facts).getByText('Woke up').parentElement).toHaveTextContent('0 times');
    expect(within(facts).getByText('Efficiency').parentElement).toHaveTextContent('100%');
    // The header holds time in bed; no tile repeats it.
    expect(document.querySelector('.card .sub')).toHaveTextContent('asleep · 8h 00m in bed');
    expect(screen.queryByText('Time in bed')).toBeNull();
  });

  it('shows the scores and what made them', async () => {
    show(new FakeApi());
    expect(await screen.findByText('Readiness')).toBeInTheDocument();
    expect(screen.getByText('84')).toBeInTheDocument();
    expect(screen.getByText('Good · provisional')).toBeInTheDocument();
    await userEvent.click(screen.getByText('Sleep'));
    const sleep = screen.getByRole('list', { name: 'Sleep contributors' });
    expect(within(sleep).getAllByRole('listitem')).toHaveLength(7);
    // Values the page shows elsewhere are rated, not repeated; the rest say both.
    expect(within(sleep).getByText('Total sleep').parentElement).toHaveTextContent(/^Total sleepOptimal$/);
    expect(within(sleep).queryByText('7h 30m')).toBeNull();
    expect(within(sleep).getByText('Timing').parentElement).toHaveTextContent('Fair · midpoint 2h 48m from 3:00');
    const readiness = screen.getByRole('list', { name: 'Readiness contributors', hidden: true });
    expect(within(readiness).getAllByText('not yet', { exact: true })).toHaveLength(2);
    expect(within(readiness).getByText('Resting heart rate').parentElement).toHaveTextContent(/^Resting heart rateOptimal$/);
    expect(within(readiness).getByText('Sleep balance').parentElement).toHaveTextContent('Good · 7h 00m a night');
    expect(screen.getByText(/Open Ring's own scores/)).toBeInTheDocument();
  });

  it('shows no scores for a night without them', async () => {
    const api = new FakeApi();
    const last = api.list.nights[2]!;
    api.details.set(last.id, night(last, { stages: null, scores: { sleep: null, readiness: null } }));
    show(api);
    expect(await screen.findByText(/No sleep stages/)).toBeInTheDocument();
    expect(screen.queryByText('Readiness')).toBeNull();
    expect(screen.queryByText(/Open Ring's own scores/)).toBeNull();
  });

  it('shows the night\'s blood oxygen and breathing dips', async () => {
    show(new FakeApi());
    const card = (await screen.findByText('Blood oxygen')).closest('.card') as HTMLElement;
    expect(card).toHaveTextContent('96.5% average');
    expect(within(card).getByText('Lowest').closest('.tile')).toHaveTextContent('89.4%');
    expect(within(card).getByText('Under 90%').closest('.tile')).toHaveTextContent('0.4%');
    expect(within(card).getByText('Dips').closest('.tile')).toHaveTextContent('1.2/hfew');
    expect(within(card).getByText(/light ratios: an estimate/)).toBeInTheDocument();
    expect(within(card).getByText(/can't diagnose sleep apnea/)).toBeInTheDocument();
  });

  it('keeps the oxygen tile when a night has no details', async () => {
    const api = new FakeApi();
    const last = api.list.nights[2]!;
    api.details.set(last.id, night(last, { spo2: null }));
    show(api);
    const tile = (await screen.findByText('Blood oxygen')).closest('.tile') as HTMLElement;
    expect(tile).toHaveTextContent('97%');
  });

  it('says why a night has no blood oxygen, and where to switch it on', async () => {
    const api = new FakeApi();
    const last = api.list.nights[2]!;
    api.details.set(last.id, night(last, { spo2: null, spo2_average: null }));
    api.feats = { read_unix: 1, features: [{ id: 4, name: 'Blood oxygen (SpO2)', mode: 0, on: false }] };
    show(api);
    const card = (await screen.findByText(/switched off on the ring/)).closest('.card') as HTMLElement;
    expect(within(card).getByRole('link', { name: /Measurements on the ring/ })).toHaveAttribute('href', '/ring');
  });

  it('does not guess that blood oxygen is off when the ring was never asked', async () => {
    const api = new FakeApi();
    const last = api.list.nights[2]!;
    api.details.set(last.id, night(last, { spo2: null, spo2_average: null }));
    show(api);
    expect(await screen.findByText(/only when the measurement is switched on/)).toBeInTheDocument();
    expect(screen.queryByText(/switched off on the ring/)).toBeNull();
  });

  it('reads a score as a word', () => {
    expect([90, 75, 62, 40].map(scoreWord)).toEqual(['Optimal', 'Good', 'Fair', 'Pay attention']);
  });

  it('says when stages are estimated', async () => {
    const api = new FakeApi();
    const last = api.list.nights[2]!;
    api.details.set(last.id, night(last, { stages: { ...night(last).stages!, source: 'estimated' } }));
    show(api);
    expect(await screen.findByText(/Sleep stages are estimated by Open Ring/)).toBeInTheDocument();
    expect(screen.getByText('estimated')).toHaveClass('tag');
  });

  it('says why a night has no stages', async () => {
    const api = new FakeApi();
    const last = api.list.nights[2]!;
    api.details.set(last.id, night(last, { stages: null }));
    show(api);
    expect(await screen.findByText(/No sleep stages for this night/)).toBeInTheDocument();
    expect(screen.queryByText('Longest deep sleep')).toBeNull();
  });

  it('shows the stages once they are estimated', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const api = new FakeApi();
      const last = api.list.nights[2]!;
      api.list = { ...api.list, available: { ...api.list.available, estimating: 2 } };
      api.details.set(last.id, night(last, { stages: null }));
      show(api);
      expect(await screen.findByText(/2 nights to go/)).toBeInTheDocument();
      // The engine finishes: the next look finds the stages.
      api.list = { ...api.list, available: { ...api.list.available, estimating: 0 } };
      api.details.delete(last.id);
      await act(async () => { await vi.advanceTimersByTimeAsync(ESTIMATING_POLL_MS); });
      expect(await screen.findByRole('list', { name: 'Time in each stage' })).toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it('shares the sleep stages of the time asleep; awake has no share', () => {
    const s = { ...night(summary(0)).stages!, deep_s: 3600, light_s: 3600, rem_s: 0, awake_s: 2400, total_sleep_s: 7200 };
    expect(stageShares(s).map((x) => x.share == null ? null : Math.round(x.share * 100))).toEqual([50, 50, 0, null]);
  });

  it('explains an empty database', async () => {
    const api = new FakeApi();
    api.list = { ...api.list, nights: [], undated_nights: 2 };
    show(api);
    expect(await screen.findByText('No nights yet')).toBeInTheDocument();
    expect(screen.getByText(/2 nights could not be placed/)).toBeInTheDocument();
  });

  it('reports an unknown night', async () => {
    show(new FakeApi(), '/night/42');
    expect(await screen.findByRole('alert')).toHaveTextContent('No such night.');
  });
});

/** Three nights, and a nap on the afternoons after the second and the third. */
function withNaps(): FakeApi {
  const api = new FakeApi();
  const naps = [nap(1), nap(2)];
  api.list = { ...api.list, naps, days: sleepDays(api.list.nights, naps) };
  return api;
}

describe('Naps', () => {
  it('belong to the day of the night before them', () => {
    const nights = [summary(0), summary(1), summary(2)];
    const naps = [nap(-1), nap(0), nap(1), nap(1, { id: 7, start_unix: summary(1).end_unix + 60 }), nap(2)];
    expect(napsAfter(naps, nights, 0).map((n) => n.id)).toEqual([nap(0).id]);
    expect(napsAfter(naps, nights, 1).map((n) => n.id)).toEqual([nap(1).id, 7]);
    expect(napsAfter(naps, nights, 2).map((n) => n.id)).toEqual([nap(2).id]);
    expect(napsAfter(naps, nights, 5)).toEqual([]);
  });

  it('are listed under the night, never shown as one', async () => {
    const api = withNaps();
    show(api);
    // The newest sleep is a nap, and last night is still the night.
    expect(await screen.findByText('Wed 3 → Thu 4 Dec')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Last night' })).toBeInTheDocument();
    const card = screen.getByText('Naps that day').closest('.card') as HTMLElement;
    const links = within(card).getAllByRole('link');
    expect(links).toHaveLength(1);
    expect(links[0]).toHaveAttribute('href', `/night/${nap(2).id}`);
    expect(links[0]).toHaveTextContent('Thu 4 Dec · 14:00 – 14:45');
    expect(links[0]).toHaveTextContent('40m asleep');
    // The arrows stay among the nights.
    expect(screen.getByLabelText('Earlier night')).toHaveAttribute('href', `/night/${T0 + 86_400}`);
  });

  it('open on a page of their own, without scores', async () => {
    const api = withNaps();
    show(api, `/night/${nap(2).id}`);
    expect(await screen.findByRole('heading', { name: 'Nap' })).toBeInTheDocument();
    expect(await screen.findByText('Thu 4 Dec')).toBeInTheDocument();
    expect(document.querySelector('.big')).toHaveTextContent('40m');
    expect(screen.getByText(/45m in bed · 14:00 – 14:45/)).toBeInTheDocument();
    expect(screen.queryByText('Readiness')).toBeNull();
    expect(screen.queryByText('Naps that day')).toBeNull();
    expect(screen.getByText(/kept apart from your nights/)).toBeInTheDocument();
    // The arrows go from nap to nap.
    expect(screen.getByLabelText('Earlier nap')).toHaveAttribute('href', `/night/${nap(1).id}`);
    expect(screen.queryByLabelText('Later nap')).toBeNull();
    expect(screen.queryByLabelText('Earlier night')).toBeNull();
  });

  it('show even before the first night', async () => {
    const api = new FakeApi();
    api.list = { ...api.list, nights: [], naps: [nap(0)], days: sleepDays([], [nap(0)]) };
    show(api);
    expect(await screen.findByText('No nights yet')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /Tue 2 Dec · 14:00 – 14:45/ })).toHaveAttribute('href', `/night/${nap(0).id}`);
  });

  it('add up over a range', () => {
    const nights = [summary(0), summary(1), summary(2)];
    const naps = [nap(0), nap(2), nap(2, { id: 9, start_unix: nap(2).start_unix + 2 * 3600, end_unix: nap(2).start_unix + 3 * 3600, total_sleep_s: null, time_in_bed_s: 3600 })];
    const days = sleepDays(nights, naps);
    expect(days.map((d) => [d.date, d.naps, d.nap_s])).toEqual([['2025-12-02', 1, 2400], ['2025-12-03', 0, 0], ['2025-12-04', 2, 6000]]);
    expect(napStats(naps, days)).toEqual({
      count: 3, napDays: 2, days: 3, mean_s: 2800, perDay_s: 2800,
      usualStart: (14 * 3600 + 14 * 3600 + 16 * 3600) / 3,
    });
    expect(napStats([], sleepDays(nights, []))).toBeNull();
    expect(napStats([], [])).toBeNull();
    expect(lastSleepDays(days, 2).map((d) => d.date)).toEqual(['2025-12-03', '2025-12-04']);
    expect(lastSleepDays(days, Infinity)).toHaveLength(3);
    expect(lastSleepDays([], 7)).toEqual([]);
  });

  it('have their own trends, beside the nights\'', async () => {
    const api = withNaps();
    show(api, '/trends');
    expect(await screen.findByRole('img', { name: 'Nap time by day' })).toBeInTheDocument();
    expect(screen.getByText('2 on 2 of 3 days')).toBeInTheDocument();
    const facts = screen.getByLabelText('Nap details');
    expect(within(facts).getByText('A nap lasts').nextSibling).toHaveTextContent('40m');
    expect(within(facts).getByText('Usually starts').nextSibling).toHaveTextContent('14:00');
    expect(within(facts).getByText('Days with a nap').nextSibling).toHaveTextContent('67%');
    expect(within(facts).getByText('Nap sleep a day').nextSibling).toHaveTextContent('27m');
    // A day's sleep is its night and its naps: (7h30 × 3 + 40m × 2) / 3.
    expect(screen.getByText('Sleep in a day').parentElement).toHaveTextContent('7h 57m');
    expect(screen.getByRole('img', { name: 'Sleep in a day' })).toBeInTheDocument();
    expect(within(screen.getByText('Naps in this range').closest('.card') as HTMLElement).getAllByRole('link')).toHaveLength(2);
    // The nights' own numbers never count a nap.
    expect(screen.getByText('Night sleep').parentElement).toHaveTextContent('7h 30m');
    expect(screen.getAllByText(/3 of 3 nights/).length).toBeGreaterThan(0);
  });

  it('say so when a range has none, and stay out of the way of who never naps', async () => {
    const api = new FakeApi();
    const old = nap(-30);
    api.list = { ...api.list, naps: [old], days: sleepDays(api.list.nights, [old]) };
    show(api, '/trends');
    expect(await screen.findByText('No daytime naps in this range.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: 'All' }));
    expect(screen.getByText('1 on 1 of 4 days')).toBeInTheDocument();
    cleanupNative();
    show(new FakeApi(), '/trends');
    expect(await screen.findByRole('img', { name: 'Night sleep' })).toBeInTheDocument();
    expect(screen.queryByText('Naps')).toBeNull();
    expect(screen.queryByText('Sleep in a day')).toBeNull();
  });
});

describe('Stress', () => {
  it('shows the day, its states and resilience', async () => {
    show(new FakeApi(), '/stress');
    expect(await screen.findByText('A normal day')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: /Stress through the day: Stressed 30m, Restored 45m/ })).toBeInTheDocument();
    const stressed = screen.getAllByText('Stressed').map((e) => e.closest('.tile')).find(Boolean) as HTMLElement;
    expect(stressed).toHaveTextContent('30m25% of measured');
    expect(screen.getByText('Solid')).toBeInTheDocument();
    expect(screen.getByText('Sleep recovery').closest('.tile')).toHaveTextContent('80%');
    expect(screen.getByText('Daytime recovery').closest('.tile')).toHaveTextContent('44%');
    expect(screen.getByText('Stressed 21% of the measured time.')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Hours stressed by day' })).toBeInTheDocument();
    expect(screen.getByText(/Oura's own stress model isn't available/)).toBeInTheDocument();
  });

  it('steps back a day', async () => {
    show(new FakeApi(), '/stress');
    await userEvent.click(await screen.findByLabelText('Earlier day'));
    expect(screen.getByText('Not enough measured yet')).toBeInTheDocument();
    expect(screen.queryByLabelText('Earlier day')).toBeNull();
  });

  it('says what it is waiting for', async () => {
    const api = new FakeApi();
    api.stressData = { ...stressFixture(), days: [], resilience: null, missing: 'baseline', slots: 9 };
    show(api, '/stress');
    expect(await screen.findByText(/9 of 24 quarter hours measured/)).toBeInTheDocument();
    cleanupNative();
    api.stressData = { ...api.stressData, missing: 'no_daytime_hr', slots: 0 };
    show(api, '/stress');
    expect(await screen.findByText(/daytime heart rate is on \(Ring → Measurements\)/)).toBeInTheDocument();
  });

  it('marks resilience from sleep alone', async () => {
    const api = new FakeApi();
    const r = stressFixture().resilience!;
    api.stressData = { ...stressFixture(), resilience: { ...r, daytime_recovery: null, stress_load: null, provisional: true } };
    show(api, '/stress');
    expect(await screen.findByText(/From sleep alone/)).toBeInTheDocument();
    expect(screen.getByText('needs three measured days')).toBeInTheDocument();
  });
});

describe('Trends', () => {
  it('shows VO2 max, estimated or measured', async () => {
    const api = new FakeApi();
    show(api, '/trends');
    expect(await screen.findByText('48.2 ml/kg/min')).toBeInTheDocument();
    expect(screen.getByText(/High for your age \(typical 38.5\) · estimated/)).toBeInTheDocument();
    expect(screen.getByText(/median of 3 nights/)).toBeInTheDocument();
    cleanupNative();
    api.vo2 = { ...api.vo2, current: { value: 51, source: 'measured', time: T0 } };
    show(api, '/trends');
    expect(await screen.findByText(/· measured/)).toBeInTheDocument();
    expect(screen.getByText(/The estimate is 48.2/)).toBeInTheDocument();
  });

  it('says why there is no VO2 max', async () => {
    const api = new FakeApi();
    api.vo2 = { ...api.vo2, current: null, estimate: null, estimates: [], typical: null, level: null, missing: 'age' };
    show(api, '/trends');
    expect(await screen.findByText(/profile has no age/)).toBeInTheDocument();
  });

  it('averages the stages of the nights that have them', () => {
    const none = summary(2, { stages_source: null, deep_s: null, light_s: null, rem_s: null, awake_s: null });
    const est = summary(1, { stages_source: 'estimated', deep_s: 3600, light_s: 3600, rem_s: 3600, awake_s: 0 });
    const mix = stageMix([summary(0), est, none])!;
    expect(mix.nights).toBe(2);
    expect(mix.estimated).toBe(1);
    expect(mix.mean[0]).toBe((5400 + 3600) / 2);
    expect(stageMix([none])).toBeNull();
  });

  it('picks the last days from the newest night', () => {
    const nights = [summary(0), summary(10), summary(20), summary(25)];
    expect(lastDays(nights, 7).map((n) => n.id)).toEqual([summary(20).id, summary(25).id]);
    expect(lastDays(nights, Infinity)).toHaveLength(4);
    expect(lastDays([], 7)).toEqual([]);
    expect(meanOf([1, null, 3])).toBe(2);
    expect(meanOf([null])).toBeNull();
  });

  it('charts every metric and switches range', async () => {
    const api = new FakeApi();
    api.list = { ...api.list, nights: [summary(0, { hr_lowest: 60 }), ...Array.from({ length: 5 }, (_, i) => summary(20 + i))] };
    show(api, '/trends');
    expect(await screen.findByRole('img', { name: 'Lowest heart rate' })).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'HRV' })).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Deep sleep' })).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Average time in each stage' })).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Readiness score' })).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Breathing dips' })).toBeInTheDocument();
    // Ten metrics and the stage mix.
    expect(screen.getAllByText(/6 of 6 nights/)).toHaveLength(11);
    await userEvent.click(screen.getByRole('tab', { name: '7 d' }));
    expect(screen.getAllByText(/5 of 5 nights/)).toHaveLength(11);
    expect(screen.getByRole('tab', { name: '7 d' })).toHaveAttribute('aria-selected', 'true');
  });
});

describe('Live', () => {
  it('keeps a minute of beats', () => {
    const b = (s: number) => ({ bpm: 60, ibi_ms: 1000, unix_ms: s * 1000 });
    expect(keepRecent([b(0), b(30), b(59)], b(61)).map((x) => x.unix_ms)).toEqual([30_000, 59_000, 61_000]);
  });

  it('shows the stream and lets go of it on leaving', async () => {
    const api = new FakeApi();
    const { unmount } = show(api, '/live');
    await waitFor(() => expect(api.listener).not.toBeNull());
    act(() => {
      api.listener!.status({ state: 'streaming', message: null });
      api.listener!.beat({ bpm: 81, ibi_ms: 733, unix_ms: 1_000 });
      api.listener!.beat({ bpm: 79, ibi_ms: 760, unix_ms: 2_000 });
    });
    expect(screen.getByLabelText('Current heart rate')).toHaveTextContent('79');
    expect(screen.getByRole('status')).toHaveTextContent('Streaming');
    expect(screen.getByText('760')).toBeInTheDocument();
    unmount();
    expect(api.liveStops).toBe(1);
  });

  it('offers to start again once the stream ends', async () => {
    const api = new FakeApi();
    show(api, '/live');
    await waitFor(() => expect(api.listener).not.toBeNull());
    act(() => api.listener!.status({ state: 'ended', message: 'the stream reached its time limit' }));
    expect(screen.getByText('the stream reached its time limit')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Start again' }));
    expect(api.liveStops).toBe(1);
    expect(api.listener).not.toBeNull();
  });
});

describe('Ring', () => {
  it('describes a sync in words', () => {
    expect(syncText(syncIdle())).toBe('Never synced');
    expect(syncText(syncIdle({ state: 'running', progress: { phase: 'draining', events_synced: 40, bytes_left: 9 } })))
      .toBe('Reading history: 40 events');
    expect(syncText(syncIdle({ state: 'running', progress: { phase: 'connecting' } }))).toBe('Connecting…');
    expect(syncText(syncIdle({ state: 'failed', error: 'no shell' }))).toBe('Failed: no shell');
    const done = { finished_unix: 1000, report: { serial: 'R', events_synced: 1, inserted: 1, next_cursor: 1, battery_percent: 70 } };
    expect(syncText(syncIdle({ state: 'succeeded', last_success: done }), 1300)).toBe('Synced 5 min ago');
  });

  it('shows the ring and runs a sync to its end', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const api = new FakeApi();
      api.syncs = [syncIdle({ state: 'running', progress: { phase: 'authenticating' } })];
      show(api, '/ring');
      expect(await screen.findByText('RNGTEST1')).toBeInTheDocument();
      expect(screen.getByLabelText('Battery 72%')).toBeInTheDocument();
      expect(screen.getByText('through the app (disconnected)')).toBeInTheDocument();
      await userEvent.click(screen.getByRole('button', { name: 'Sync now' }));
      expect(await screen.findByRole('button', { name: 'Syncing…' })).toBeDisabled();
      await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
      expect(screen.getByText('Authenticating…')).toBeInTheDocument();
      await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
      await waitFor(() => expect(screen.getByRole('button', { name: 'Sync now' })).toBeEnabled());
      expect(api.calls.filter((c) => c === 'ring')).toHaveLength(2);
    } finally {
      vi.useRealTimers();
    }
  });

  it('cannot sync without a key', async () => {
    const api = new FakeApi();
    api.ringState = { ...api.ringState, has_key: false };
    show(api, '/ring');
    expect(await screen.findByRole('button', { name: 'Sync now' })).toBeDisabled();
    expect(screen.getByText(/pair it in the app/)).toBeInTheDocument();
  });
});

describe('Events', () => {
  it('summarises an event in one line', () => {
    expect(fields({ temp_c: 34.734, ibi: [800, 810], flags: { a: 1 }, ok: true })).toBe('temp_c 34.73 · ibi [2] · flags {…} · ok true');
    expect(fields({ a: 1, b: 2, c: 3, d: 4, e: 5, f: 6 })).toBe('a 1 · b 2 · c 3 · d 4 · +2');
    expect(fields(null)).toBe('');
    expect(when(null)).toBe('undated');
  });

  it('is reached from the ring and lists kinds and the newest', async () => {
    const api = new FakeApi();
    api.log = {
      total: 3,
      kinds: [{ tag: 0x46, name: 'temp_event', count: 2, latest_unix: null }, { tag: 0x60, name: 'ibi_event', count: 1, latest_unix: null }],
      recent: [{ tag: 0x60, name: 'ibi_event', unix: null, data: { ibi: [800] } }],
    };
    show(api, '/ring');
    await userEvent.click(await screen.findByRole('link', { name: '2 ›' }));
    expect(await screen.findByText('By kind')).toBeInTheDocument();
    expect(screen.getByText('temp_event')).toBeInTheDocument();
    expect(screen.getAllByText('ibi_event')).toHaveLength(2);
    expect(screen.getByText('ibi [1]')).toBeInTheDocument();
  });

  it('says how to get some', async () => {
    show(new FakeApi(), '/ring/events');
    expect(await screen.findByText(/sync the ring/)).toBeInTheDocument();
  });
});

describe('Your data', () => {
  it('sizes a file', () => {
    expect(size(512)).toBe('512 B');
    expect(size(73728)).toBe('73.7 kB');
    expect(size(2_100_000)).toBe('2.1 MB');
  });

  it('exports through the share sheet in the app', async () => {
    const shared: string[] = [];
    (globalThis as Record<string, unknown>).OpenRingNative = {
      openSetup() {}, flashBadge() {}, shareExport: (n: string) => shared.push(n),
    };
    try {
      const api = new FakeApi();
      show(api, '/settings');
      await userEvent.click(await screen.findByRole('button', { name: 'Export the database' }));
      expect(await screen.findByText('openring-2026-12-18.sqlite (73.7 kB) shared.')).toBeInTheDocument();
      expect(shared).toEqual(['openring-2026-12-18.sqlite']);
    } finally {
      delete (globalThis as Record<string, unknown>).OpenRingNative;
    }
  });

  it('saves to the phone where the app can, and still shares', async () => {
    const calls: string[] = [];
    (globalThis as Record<string, unknown>).OpenRingNative = {
      openSetup() {}, flashBadge() {},
      shareExport: (n: string) => calls.push(`share ${n}`),
      saveExport: (n: string) => calls.push(`save ${n}`),
    };
    try {
      show(new FakeApi(), '/settings');
      await userEvent.click(await screen.findByRole('button', { name: 'Export the database' }));
      expect(await screen.findByText('openring-2026-12-18.sqlite (73.7 kB) is ready: choose where to save it.')).toBeInTheDocument();
      await userEvent.click(screen.getByRole('button', { name: 'Share a copy' }));
      expect(await screen.findByText('openring-2026-12-18.sqlite (73.7 kB) shared.')).toBeInTheDocument();
      expect(calls).toEqual(['save openring-2026-12-18.sqlite', 'share openring-2026-12-18.sqlite']);
    } finally {
      delete (globalThis as Record<string, unknown>).OpenRingNative;
    }
  });

  it('has no second button where there is one way out', async () => {
    show(new FakeApi(), '/settings');
    await screen.findByRole('button', { name: 'Export the database' });
    expect(screen.queryByRole('button', { name: 'Share a copy' })).toBeNull();
  });

  it('restores from an export', async () => {
    const api = new FakeApi();
    show(api, '/settings');
    const file = new File(['SQLite format 3'], 'openring-2026-12-18.sqlite');
    await userEvent.upload(await screen.findByLabelText('An exported database'), file);
    expect(await screen.findByText('Restored: 1,200 records added, 4,800 in all. Its nights appear as they are worked out.')).toBeInTheDocument();
    expect(api.imported).toEqual([file]);

    api.importReport = { added: 0, events: 4800 };
    await userEvent.upload(screen.getByLabelText('An exported database'), file);
    expect(await screen.findByText('Nothing new in that file: all of it is already here (4,800 records).')).toBeInTheDocument();
    expect(api.imported).toHaveLength(2);
  });

  it('says why a file was not restored', async () => {
    const api = new FakeApi();
    api.importRefuse = "that file isn't an Open Ring database export (not a SQLite database)";
    show(api, '/settings');
    await userEvent.upload(await screen.findByLabelText('An exported database'), new File(['words'], 'notes.txt'));
    expect(await screen.findByRole('alert')).toHaveTextContent("isn't an Open Ring database export");
    expect(screen.getByRole('button', { name: 'Restore from an export' })).toBeEnabled();
  });

  it('says when there is nothing to export', async () => {
    const api = new FakeApi();
    api.exported = null;
    show(api, '/settings');
    await userEvent.click(await screen.findByRole('button', { name: 'Export the database' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('sync the ring first');
  });
});

describe('the Android shell', () => {
  it('offers setup and the badge only inside the app', async () => {
    const calls: string[] = [];
    show(new FakeApi(), '/ring');
    await screen.findByText('RNGTEST1');
    expect(screen.queryByRole('button', { name: 'Set up the ring again' })).toBeNull();
    cleanupNative();
    (globalThis as Record<string, unknown>).OpenRingNative = {
      openSetup: () => calls.push('setup'),
      flashBadge: () => calls.push('badge'),
    };
    try {
      show(new FakeApi(), '/ring');
      await userEvent.click(await screen.findByRole('button', { name: 'Set up the ring again' }));
      await userEvent.click(screen.getByRole('button', { name: 'Developer badge' }));
      expect(calls).toEqual(['setup', 'badge']);
    } finally {
      delete (globalThis as Record<string, unknown>).OpenRingNative;
    }
  });
});

describe('Runs on (phone or server)', () => {
  const withShell = async (shell: Record<string, unknown>, body: () => Promise<void>) => {
    (globalThis as Record<string, unknown>).OpenRingNative = { openSetup() {}, flashBadge() {}, ...shell };
    try {
      await body();
    } finally {
      delete (globalThis as Record<string, unknown>).OpenRingNative;
    }
  };

  it('is absent in a browser and in an app that cannot switch', async () => {
    show(new FakeApi(), '/settings');
    await screen.findByRole('button', { name: 'Export the database' });
    expect(screen.queryByRole('heading', { name: 'Runs on' })).toBeNull();
    cleanupNative();
    await withShell({}, async () => {
      show(new FakeApi(), '/settings');
      await screen.findByRole('button', { name: 'Export the database' });
      expect(screen.queryByRole('heading', { name: 'Runs on' })).toBeNull();
    });
  });

  it('switches from the phone to a server in one tap', async () => {
    const calls: string[] = [];
    await withShell({ appMode: () => 'phone', switchMode: () => calls.push('switch') }, async () => {
      show(new FakeApi(), '/settings');
      expect(await screen.findByText('This phone')).toBeInTheDocument();
      await userEvent.click(screen.getByRole('button', { name: 'Use a server' }));
      expect(calls).toEqual(['switch']);
    });
  });

  it('on a server: back to the phone, no ring setup, exports downloaded', async () => {
    const calls: string[] = [];
    await withShell({
      appMode: () => 'server',
      switchMode: () => calls.push('switch'),
      shareExport: () => calls.push('share'),
    }, async () => {
      show(new FakeApi(), '/settings');
      expect(await screen.findByText('A server')).toBeInTheDocument();
      // jsdom can't follow the download link; it only has to be the route taken.
      const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => { calls.push('download'); });
      await userEvent.click(screen.getByRole('button', { name: 'Export the database' }));
      expect(await screen.findByText('openring-2026-12-18.sqlite (73.7 kB) downloaded.')).toBeInTheDocument();
      click.mockRestore();
      await userEvent.click(screen.getByRole('button', { name: 'Use this phone' }));
      expect(calls).toEqual(['download', 'switch']);
      cleanupNative();
      show(new FakeApi(), '/ring');
      await screen.findByText('RNGTEST1');
      expect(screen.queryByRole('button', { name: 'Set up the ring again' })).toBeNull();
    });
  });
});

describe('Settings', () => {
  it('names the build and warns about an older engine', async () => {
    const api = new FakeApi();
    api.apiLevel = 1;
    show(api, '/settings');
    expect(await screen.findByText('ef5d6c3')).toBeInTheDocument();
    expect(screen.getByText('v0.0.0')).toBeInTheDocument();
    expect(screen.getByRole('alert')).toHaveTextContent('older than this page expects');
    expect(screen.getByRole('link', { name: 'Source code' })).toHaveAttribute('href', 'https://github.com/chinmay28/OpenRing');
    expect(screen.getByRole('link', { name: 'Third-party notices' })).toHaveAttribute('href', '/third-party-notices.txt');
  });
});

describe('HomeAPI', () => {
  it('describes the last copy', () => {
    const base = new FakeApi().home;
    expect(pushText(base)).toBe('Not copied yet');
    expect(pushText({ ...base, last_success_unix: 1000, last_report: { written: 0, unchanged: 5 } }, 1030))
      .toBe('Copied just now: nothing new');
    expect(pushText({ ...base, last_success_unix: 1000, last_report: { written: 1, unchanged: 5 } }, 1030))
      .toBe('Copied just now: 1 entry written');
    expect(pushText({ ...base, last_success_unix: 1000, last_error: 'refused' })).toBe('Last copy failed: refused');
  });

  it('sets up a copy, runs one, and stops', async () => {
    const api = new FakeApi();
    show(api, '/settings');
    await userEvent.type(await screen.findByLabelText('Server address'), 'http://me:pw@nas.local:9999');
    await userEvent.selectOptions(screen.getByLabelText('How often'), 'Every 6 hours');
    await userEvent.click(screen.getByRole('checkbox'));
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(api.homeSet).toEqual([{ url: 'http://me:pw@nas.local:9999', category: 'openring', every_minutes: 360, backup_key: true }]);
    expect(await screen.findByText('http://me:•••@nas.local:9999')).toBeInTheDocument();
    expect(screen.getByText('Every 6 hours, and after each sync')).toBeInTheDocument();
    expect(screen.getByText('Copied')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Copy now' }));
    expect(await screen.findByText(/3 entries written/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Stop copying' }));
    expect(await screen.findByLabelText('Server address')).toHaveValue('');
  });

  it('shows why a server was refused', async () => {
    const api = new FakeApi();
    api.homeRefuse = "http://nas:9999 doesn't answer like a HomeAPI (status 404)";
    show(api, '/settings');
    await userEvent.type(await screen.findByLabelText('Server address'), 'http://nas:9999');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByRole('alert')).toHaveTextContent("doesn't answer like a HomeAPI");
  });
});

describe('navigation', () => {
  it('marks the current tab, Night for any night', async () => {
    show(new FakeApi(), `/night/${T0}`);
    await screen.findByText('Mon 1 → Tue 2 Dec');
    const nav = screen.getByRole('navigation');
    expect(within(nav).getByText('Night').closest('a')).toHaveClass('on');
    expect(within(nav).getByText('Trends').closest('a')).not.toHaveClass('on');
  });
});

describe('Activity', () => {
  it('adds quarter hours up into calendar days', () => {
    const days = byDay(activity().buckets);
    expect(days).toHaveLength(1);
    const d = days[0]!;
    expect(d.key).toBe('2025-12-02');
    expect(d.moderate_s + d.vigorous_s).toBe(1800);
    expect(d.light_s).toBe(8 * 300);
    expect(d.kcal).toBe(200);
    expect(d.hours[8]).toBe(1200);
    expect(d.hours[9]).toBe(600);
    expect(dayKey(T0)).toBe('2025-12-01');
  });

  it('names workouts as the guesses they are', () => {
    const [run, walk] = activity().sessions;
    expect(workoutName(run!)).toBe('Run');
    expect(workoutName(walk!)).toBe('Walk');
  });

  it('shows the day, its workouts, and why steps are missing', async () => {
    show(new FakeApi(), '/activity');
    expect(await screen.findByText('Tue 2 Dec')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Activity by hour' })).toBeInTheDocument();
    expect(screen.getByText('30m', { selector: 'b' })).toBeInTheDocument();
    expect(screen.getByText('Run')).toBeInTheDocument();
    expect(screen.getByText('Walk')).toBeInTheDocument();
    expect(screen.getByText(/detected by the ring/)).toBeInTheDocument();
    expect(screen.getByText(/found from movement/)).toBeInTheDocument();
    expect(screen.getByText(/its 12 step events are kept/)).toBeInTheDocument();
    // Steps: the averaged hours, and what each source said.
    expect(screen.getAllByText('≈ 3,050')).toHaveLength(2);
    expect(screen.getByText('Ring motion').nextSibling).toHaveTextContent('2,700');
    expect(screen.getByText('Ring intensity').nextSibling).toHaveTextContent('3,000');
    expect(screen.getByText('Phone (Health Connect)').nextSibling).toHaveTextContent('3,300');
  });

  it('adds up hours of steps into days, each source apart', () => {
    const [a, b] = activity().steps.hours;
    const late = { start: a!.start + 86_400, motion: null, met: 10, phone: null, steps: 10, distance_m: 8, distance_measured: false };
    const days = stepsByDay([a!, b!, late]);
    expect(days.get('2025-12-02')).toEqual({ steps: 3050, motion: 2700, met: 3000, phone: 3300, distance_m: 2514, measured: true });
    expect(days.get('2025-12-03')).toEqual({ steps: 10, motion: null, met: 10, phone: null, distance_m: 8, measured: false });
  });

  it('steps between days', async () => {
    const api = new FakeApi();
    const next = activity().buckets.map((b) => ({ ...b, start: b.start + 86_400 }));
    api.act = activity({ buckets: [...activity().buckets, ...next] });
    show(api, '/activity');
    expect(await screen.findByText('Wed 3 Dec')).toBeInTheDocument();
    expect(screen.getByText('None this day.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Earlier day' }));
    expect(screen.getByText('Tue 2 Dec')).toBeInTheDocument();
    expect(screen.getByText('Run')).toBeInTheDocument();
  });

  it('says what it needs when there is nothing yet', async () => {
    const api = new FakeApi();
    api.act = activity({ buckets: [], sessions: [], steps: { estimated: true, sources: [], hours: [], stored_events: 0 } });
    show(api, '/activity');
    expect(await screen.findByText(/No activity yet/)).toBeInTheDocument();
  });
});

describe('Ring measurements and Advanced', () => {
  it('reads the measurements from the ring, then switches one', async () => {
    const api = new FakeApi();
    show(api, '/ring');
    await userEvent.click(await screen.findByRole('button', { name: 'Read from the ring' }));
    const spo2 = await screen.findByRole('switch', { name: 'Blood oxygen (SpO2)' });
    expect(spo2).toBeChecked();
    expect(screen.getByRole('switch', { name: 'Resting heart rate' })).toBeDisabled();
    await userEvent.click(screen.getByRole('switch', { name: 'Exercise heart rate' }));
    await waitFor(() => expect(screen.getByRole('switch', { name: 'Exercise heart rate' })).toBeChecked());
    expect(api.calls).toContain('setFeatures 3=true');
  });

  it('re-decodes on request', async () => {
    const api = new FakeApi();
    show(api, '/ring/advanced');
    await userEvent.click(await screen.findByRole('button', { name: 'Re-decode' }));
    expect(await screen.findByText('Decoded 838 of 840 events again.')).toBeInTheDocument();
  });

  it('resets the ring only with its serial typed back', async () => {
    const api = new FakeApi();
    show(api, '/ring/advanced');
    const input = await screen.findByLabelText(/Type the ring's serial \(RNGTEST1\)/);
    const reset = screen.getByRole('button', { name: 'Reset the ring' });
    expect(reset).toBeDisabled();
    await userEvent.type(input, 'nope');
    await userEvent.click(reset);
    expect(await screen.findByRole('alert')).toHaveTextContent('RNGTEST1');
    await userEvent.clear(input);
    await userEvent.type(input, 'est1');
    await userEvent.click(reset);
    expect(await screen.findByText(/told to reset/)).toBeInTheDocument();
    expect(api.resets).toEqual(['nope', 'est1']);
  });

  it('needs a sync before a reset', async () => {
    const api = new FakeApi();
    api.ringState = { ...api.ringState, device: null };
    show(api, '/ring/advanced');
    expect(await screen.findByText(/Sync the ring once first/)).toBeInTheDocument();
  });
});

describe('Units', () => {
  it('converts temperatures and their differences', () => {
    expect(temp(37, 'F')).toBeCloseTo(98.6);
    expect(tempDelta(0.5, 'F')).toBeCloseTo(0.9);
    expect(temp(37, 'C')).toBe(37);
  });

  it('switches the night to Fahrenheit', async () => {
    try {
      show(new FakeApi(), '/settings');
      await userEvent.click(await screen.findByRole('tab', { name: '°F' }));
      cleanupNative();
      show(new FakeApi(), '/');
      const tile = (await screen.findByText('Temperature')).closest('.tile') as HTMLElement;
      expect(tile).toHaveTextContent('+0.5°Fvs usual');
    } finally {
      localStorage.clear();
    }
  });
});

describe('Phone steps', () => {
  const withShell = async (shell: Record<string, unknown>, body: () => Promise<void>) => {
    (globalThis as Record<string, unknown>).OpenRingNative = { openSetup() {}, flashBadge() {}, ...shell };
    try {
      await body();
    } finally {
      delete (globalThis as Record<string, unknown>).OpenRingNative;
    }
  };

  it('is absent in a browser and in an older app', async () => {
    show(new FakeApi(), '/settings');
    await screen.findByRole('button', { name: 'Export the database' });
    expect(screen.queryByRole('switch', { name: 'Health Connect' })).toBeNull();
  });

  it('turns on through the shell and follows what it says', async () => {
    let state = 'off';
    const asked: boolean[] = [];
    await withShell({
      appMode: () => 'phone',
      phoneSteps: () => state,
      setPhoneSteps: (on: boolean) => asked.push(on),
    }, async () => {
      show(new FakeApi(), '/settings');
      const toggle = await screen.findByRole('switch', { name: 'Health Connect' });
      expect(toggle).not.toBeChecked();
      await userEvent.click(toggle);
      expect(asked).toEqual([true]);
      // Health Connect granted: the shell says so.
      state = 'on';
      act(() => { window.dispatchEvent(new Event('openring-native')); });
      expect(await screen.findByRole('switch', { name: 'Health Connect' })).toBeChecked();
    });
  });

  it('says so without Health Connect', async () => {
    await withShell({ phoneSteps: () => 'unavailable', setPhoneSteps: () => {} }, async () => {
      show(new FakeApi(), '/settings');
      expect(await screen.findByText(/Health Connect isn’t on this phone/)).toBeInTheDocument();
    });
  });

  it('is not offered on a server’s pages', async () => {
    await withShell({ appMode: () => 'server', switchMode: () => {}, phoneSteps: () => 'off', setPhoneSteps: () => {} }, async () => {
      show(new FakeApi(), '/settings');
      await screen.findByRole('button', { name: 'Use this phone' });
      expect(screen.queryByRole('switch', { name: 'Health Connect' })).toBeNull();
    });
  });
});

describe('Health Connect joined with the ring', () => {
  const withShell = async (shell: Record<string, unknown>, body: () => Promise<void>) => {
    (globalThis as Record<string, unknown>).OpenRingNative = { openSetup() {}, flashBadge() {}, ...shell };
    try {
      await body();
    } finally {
      delete (globalThis as Record<string, unknown>).OpenRingNative;
    }
  };

  it('names workouts by Health Connect when it holds them', () => {
    const [run] = activity().sessions;
    const named = { ...run!, kind: 'strength_training', title: 'Legs' };
    expect(workoutName(named)).toBe('Strength training');
    expect(workoutOrigin(named)).toBe('found from movement, named by Health Connect');
    expect(workoutOrigin({ ...named, source: 'health' })).toBe('from Health Connect, with the ring’s numbers');
    expect(workoutOrigin(run!)).toBe('found from movement');
    expect(kindName('ice_hockey')).toBe('Ice hockey');
    expect(kindName('high_intensity_interval_training')).toBe('HIIT');
  });

  it('shows the day’s distance, the phone’s calories and a workout the ring missed', async () => {
    const api = new FakeApi();
    const a = activity();
    const day = a.sessions[1]!.start;
    api.act = {
      ...a,
      sessions: [
        { start: day + 10_000, end: day + 12_000, source: 'health', looks_like: 'strength', mean_met: null,
          peak_met: null, hr_average: 118, hr_peak: 140, active_kcal: null, kind: 'weightlifting', title: 'Push day' },
        ...a.sessions,
      ],
    };
    show(api, '/activity');
    expect(await screen.findByText('Weightlifting')).toBeInTheDocument();
    expect(screen.getByText(/“Push day”/)).toBeInTheDocument();
    expect(screen.getByText(/from Health Connect, with the ring’s numbers/)).toBeInTheDocument();
    expect(screen.getByText('2.5', { selector: 'b' })).toBeInTheDocument();
    expect(screen.getByText('measured by the phone')).toBeInTheDocument();
    expect(screen.getByText('phone/watch: 176 kcal')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Steps by day' })).toBeInTheDocument();
  });

  it('adds the phone’s calories up by day', () => {
    expect(kcalByDay(activity().phone_kcal).get('2025-12-02')).toBe(175.5);
  });

  it('charts weight over the range, beside the ring profile’s', async () => {
    const day = 86_400;
    const weights = [0, 10, 40, 45].map((d, i) => ({ time: T0 + d * day, kg: 80 - i }));
    expect(recentWeights(weights, 7).map((w) => w.kg)).toEqual([78, 77]);
    expect(recentWeights(weights, Infinity)).toHaveLength(4);
    const api = new FakeApi();
    api.bodyData = { weights, ring_weight: { time: 0, kg: 82 } };
    show(api, '/trends');
    expect(await screen.findByText('77.0 kg')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Weight' })).toBeInTheDocument();
    expect(screen.getByText(/The ring's profile says 82.0 kg; calories use the newer/)).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Steps' })).toBeInTheDocument();
  });

  it('lists what Health Connect allows and asks for the rest', async () => {
    let access = '{"steps":true}';
    let asked = 0;
    await withShell({
      appMode: () => 'phone',
      phoneSteps: () => 'on',
      setPhoneSteps: () => {},
      healthAccess: () => access,
      askHealth: () => { asked += 1; },
    }, async () => {
      show(new FakeApi(), '/settings');
      expect(await screen.findByText('Workouts')).toBeInTheDocument();
      expect(screen.getAllByText('Not allowed')).toHaveLength(5);
      await userEvent.click(screen.getByRole('button', { name: 'Allow the rest' }));
      expect(asked).toBe(1);
      access = '{"steps":true,"workouts":true,"weight":true,"distance":true,"calories":true,"vo2max":true}';
      act(() => { window.dispatchEvent(new Event('openring-native')); });
      expect(await screen.findAllByText('Allowed')).toHaveLength(6);
      expect(screen.queryByRole('button', { name: 'Allow the rest' })).toBeNull();
    });
  });

  it('reads the shell’s access defensively', () => {
    expect(parseAccess(undefined)).toEqual({});
    expect(parseAccess('nope')).toEqual({});
    expect(parseAccess('{"weight":true}')).toEqual({ weight: true });
  });
});

describe('Oura beside Open Ring', () => {
  it('says what is kept and what an export added', () => {
    expect(exportDay('2026-03-02')).toBe('2 Mar 2026');
    expect(ouraKept({ sleeps: 0, days: 0, first: null, last: null })).toBe('Nothing from Oura yet.');
    expect(ouraKept({ sleeps: 1412, days: 400, first: '2025-11-01', last: '2026-12-30' }))
      .toBe('1,412 sleeps and 400 days of scores from Oura, 1 Nov 2025 to 30 Dec 2026.');
    const kept = { sleeps: 2, days: 2, first: null, last: null };
    expect(ouraAdded({ ...kept, added_sleeps: 0, added_days: 0 })).toMatch(/^Nothing new/);
    expect(ouraAdded({ ...kept, added_sleeps: 2, added_days: 1 })).toBe('Added 2 sleeps and 1 days of scores.');
  });

  it('adds an export from Settings, then forgets it when asked twice', async () => {
    const api = new FakeApi();
    show(api, '/settings');
    expect(await screen.findByText('Nothing from Oura yet.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: "Forget Oura's data" })).toBeNull();
    const file = new File(['PK'], 'oura_export.zip');
    await userEvent.upload(screen.getByLabelText('An Oura data export'), file);
    expect(await screen.findByText('Added 31 sleeps and 30 days of scores.')).toBeInTheDocument();
    expect(api.ouraUploads).toEqual([file]);
    expect(await screen.findByText(/^412 sleeps and 400 days of scores from Oura, 1 Nov 2025 to 30 Dec 2026/)).toBeInTheDocument();

    await userEvent.click(screen.getByRole('button', { name: "Forget Oura's data" }));
    expect(api.calls).not.toContain('clearOura');
    await userEvent.click(screen.getByRole('button', { name: "Yes, forget Oura's data" }));
    expect(await screen.findByText(/^Oura's data is forgotten/)).toBeInTheDocument();
    expect(api.calls).toContain('clearOura');
    expect(await screen.findByText('Nothing from Oura yet.')).toBeInTheDocument();
  });

  it('says why a file was refused', async () => {
    const api = new FakeApi();
    api.ouraRefuse = "that file isn't an Oura data export (no sleep or daily scores were found in it)";
    show(api, '/settings');
    await userEvent.upload(await screen.findByLabelText('An Oura data export'), new File(['x'], 'notes.txt'));
    expect(await screen.findByRole('alert')).toHaveTextContent("isn't an Oura data export");
    expect(screen.getByRole('button', { name: 'Add an Oura export' })).toBeEnabled();
  });

  const reference = {
    sleep_score: 88, readiness_score: null, total_sleep_s: 7 * 3600, efficiency: 0.91,
    deep_s: 4800, light_s: null, rem_s: null, awake_s: null,
    hr_lowest: 47, hr_average: 52, hrv_average: 64.4, temperature_deviation: -0.1, spo2_average: null,
  };

  it('compares only what Oura gave', () => {
    const n = night(summary(0), { oura: reference });
    expect(compared(n, reference)).toEqual([
      { label: 'Sleep score', ours: '84', oura: '88' },
      { label: 'Asleep', ours: '7h 30m', oura: '7h 00m' },
      { label: 'Deep', ours: '1h 30m', oura: '1h 20m' },
      { label: 'Efficiency', ours: '94%', oura: '91%' },
      { label: 'Lowest heart rate', ours: '48 bpm', oura: '47 bpm' },
      { label: 'Average HRV', ours: '62 ms', oura: '64 ms' },
    ]);
  });

  it("shows Oura's numbers beside a night the ring has too", async () => {
    const api = new FakeApi();
    const s = api.list.nights[api.list.nights.length - 1]!;
    api.details.set(s.id, night(s, { oura: reference }));
    show(api);
    const table = await screen.findByRole('table', { name: 'This night in Open Ring and in Oura' });
    expect(within(table).getByRole('row', { name: 'Sleep score 84 88' })).toBeInTheDocument();
    expect(screen.queryByText(/^From your Oura export/)).toBeNull();
  });

  it("says when a night is Oura's alone", async () => {
    const api = new FakeApi();
    const s = { ...api.list.nights[api.list.nights.length - 1]!, source: 'oura' as const, stages_source: 'oura' as const };
    api.list.nights[api.list.nights.length - 1] = s;
    const detail = night(s, { oura: reference });
    api.details.set(s.id, { ...detail, stages: { ...detail.stages!, source: 'oura' } });
    show(api);
    expect(await screen.findByText(/^From your Oura export/)).toHaveTextContent('Oura scored it: sleep 88.');
    expect(ouraScored({ ...reference, readiness_score: 71 })).toBe(' Oura scored it: sleep 88, readiness 71.');
    expect(ouraScored({ ...reference, sleep_score: null })).toBe('');
    expect(ouraScored(null)).toBe('');
    expect(screen.getByText('from Oura')).toBeInTheDocument();
    expect(screen.queryByRole('table', { name: 'This night in Open Ring and in Oura' })).toBeNull();
    expect(screen.getByText(/The scores are still Open Ring's own/)).toBeInTheDocument();
  });
});
