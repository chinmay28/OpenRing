import { useEffect, useState } from 'react';
import { Link } from 'react-router-dom';
import type { Features, RingSummary, SyncStatus } from '../api.ts';
import { Page, Pending, useApi, useLoad } from '../app.tsx';
import { ago } from '../format.ts';
import { phoneShell } from '../native.ts';

/** What a sync is doing, in words. */
export function syncText(s: SyncStatus, now?: number): string {
  if (s.state === 'running') {
    const p = s.progress;
    if (!p) return 'Starting…';
    if (p.phase === 'draining') return `Reading history: ${p.events_synced} events`;
    return { connecting: 'Connecting…', authenticating: 'Authenticating…', preparing: 'Preparing…', finishing: 'Finishing…' }[p.phase];
  }
  if (s.state === 'failed') return `Failed: ${s.error ?? 'unknown error'}`;
  if (s.last_success) return `Synced ${ago(s.last_success.finished_unix, now)}`;
  return 'Never synced';
}

/** How often the page asks while a sync runs. */
export const POLL_MS = 1000;

export function RingPage() {
  const api = useApi();
  const [ring, reload] = useLoad(() => api.ring(), []);
  const [sync, setSync] = useState<SyncStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const current = sync ?? (ring.state === 'ready' ? ring.data.sync : null);
  const running = current?.state === 'running';

  useEffect(() => {
    if (!running) return;
    const t = setInterval(() => {
      api.syncStatus().then((s) => {
        setSync(s);
        if (s.state !== 'running') reload();
      }, (e: unknown) => setError(String(e)));
    }, POLL_MS);
    return () => clearInterval(t);
  }, [api, running, reload]);

  const start = () => {
    setError(null);
    api.startSync().then(setSync, (e: unknown) => setError(e instanceof Error ? e.message : String(e)));
  };

  if (ring.state !== 'ready') return <Page title="Ring"><Pending loaded={ring} /></Page>;
  const r = ring.data;
  return (
    <Page title="Ring">
      <div className="card">
        <h2><span>Sync</span>{current && <span className={`chip ${current.state === 'succeeded' ? 'ok' : ''}`}>{current.state}</span>}</h2>
        <p role="status">{current ? syncText(current) : '—'}</p>
        {error && <p className="error" role="alert">{error}</p>}
        <button className="btn" onClick={start} disabled={running || !r.configured || !r.has_key}>
          {running ? 'Syncing…' : 'Sync now'}
        </button>
        {!r.configured && <p className="note">No ring set up yet: set one up in the app.</p>}
        {r.configured && !r.has_key && <p className="note">The ring has no key yet: pair it in the app.</p>}
      </div>
      <Device ring={r} />
      <Measurements ready={r.configured && r.has_key} />
      <div className="card">
        <div className="row"><span>Advanced: re-decode, factory reset</span><Link to="/ring/advanced">›</Link></div>
      </div>
      {phoneShell() && (
        <button className="btn ghost" onClick={() => phoneShell()?.openSetup()}>Set up the ring again</button>
      )}
    </Page>
  );
}

function Row(props: { label: string; value: string }) {
  return <div className="row"><span>{props.label}</span><span>{props.value}</span></div>;
}

function Device(props: { ring: RingSummary }) {
  const r = props.ring;
  const d = r.device;
  const link = r.link.kind === 'relay'
    ? (r.link.shell ? `through the app${r.link.ring ? ` (${r.link.ring})` : ''}` : 'app not attached')
    : 'this computer\'s Bluetooth';
  return (
    <div className="card">
      <h2><span>The ring</span>{r.battery && <span>{r.battery.percent}%</span>}</h2>
      {r.battery && (
        <div className="bar" aria-label={`Battery ${r.battery.percent}%`}><i style={{ width: `${r.battery.percent}%` }} /></div>
      )}
      <Row label="Address" value={r.address ?? '—'} />
      <Row label="Serial" value={d?.serial ?? '—'} />
      <Row label="Firmware" value={d?.firmware ?? '—'} />
      <div className="row">
        <span>Events stored</span>
        <Link to="/ring/events">{r.events.total} ›</Link>
      </div>
      <Row label="Connection" value={link} />
    </div>
  );
}

/** Plain words for what each measurement is for. */
const WHY: Record<number, string> = {
  2: 'Heart rate through the day, every few minutes.',
  11: 'Step motion: what step counts will be built from.',
  3: 'Heart rate during workouts; lets the ring detect them itself.',
  4: 'Blood oxygen during the night.',
  8: 'Resting heart rate.',
  13: 'Pulse-wave samples for cardiovascular age.',
};

function Measurements(props: { ready: boolean }) {
  const api = useApi();
  const [cached] = useLoad(() => api.features(), []);
  const [now, setNow] = useState<Features | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const features = now ?? (cached.state === 'ready' ? cached.data : null);
  const run = (op: () => Promise<Features>) => {
    setBusy(true);
    setError(null);
    op().then((f) => { setNow(f); setBusy(false); },
      (e: unknown) => { setError(e instanceof Error ? e.message : String(e)); setBusy(false); });
  };
  return (
    <div className="card">
      <h2><span>Measurements on the ring</span>
        {features?.read_unix != null && <span className="note">read {ago(features.read_unix)}</span>}</h2>
      {features == null || features.read_unix == null ? (
        <p className="sub">What the ring measures by itself. Read it from the ring to see and change it.</p>
      ) : features.features.map((f) => (
        <label className="switch" key={f.id}>
          <span>{f.name}<br /><span className="note">{WHY[f.id] ?? ''}{f.on == null ? ' The ring didn’t say.' : ''}</span></span>
          <input type="checkbox" role="switch" aria-label={f.name} checked={f.on === true}
            disabled={busy || f.on == null}
            onChange={(e) => run(() => api.setFeatures([{ id: f.id, on: e.target.checked }]))} />
        </label>
      ))}
      {error && <p className="error" role="alert">{error}</p>}
      <button className="btn ghost" disabled={busy || !props.ready} onClick={() => run(() => api.readFeatures())}>
        {busy ? 'Talking to the ring…' : 'Read from the ring'}
      </button>
    </div>
  );
}
