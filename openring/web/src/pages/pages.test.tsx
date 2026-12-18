import { describe, expect, it, vi } from 'vitest';
import { act, cleanup as cleanupNative, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router-dom';
import { App } from '../app.tsx';
import { FakeApi, T0, night, summary, syncIdle } from '../test/fake.ts';
import { lastDays, meanOf } from './trends.tsx';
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
    expect(screen.getByText('7h 30m')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'Sleep stages' })).toBeInTheDocument();
    expect(screen.getByText('Deep 2h 00m')).toBeInTheDocument();
    // 48 against a usual 50: lower resting heart rate reads as good.
    const tile = screen.getByText('Lowest heart rate').closest('.tile') as HTMLElement;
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

  it('says when stages are pending', async () => {
    const api = new FakeApi();
    const last = api.list.nights[2]!;
    api.details.set(last.id, night(last, { stages: null }));
    show(api);
    expect(await screen.findByText(/Sleep stages pending/)).toBeInTheDocument();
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

describe('Trends', () => {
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
    expect(screen.getAllByText(/6 of 6 nights/)).toHaveLength(4);
    await userEvent.click(screen.getByRole('tab', { name: '7 d' }));
    expect(screen.getAllByText(/5 of 5 nights/)).toHaveLength(4);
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
