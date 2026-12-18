import { useState, type FormEvent } from 'react';
import type { HomeApiStatus } from '../api.ts';
import { Pending, useApi, useLoad } from '../app.tsx';
import { ago } from '../format.ts';

export const INTERVALS: [minutes: number, label: string][] = [
  [15, 'Every 15 minutes'], [60, 'Every hour'], [360, 'Every 6 hours'], [1440, 'Once a day'],
];

/** The last push, in words. */
export function pushText(s: HomeApiStatus, now?: number): string {
  if (s.last_error) return `Last copy failed: ${s.last_error}`;
  if (s.last_success_unix == null) return 'Not copied yet';
  const r = s.last_report;
  const what = r ? (r.written === 0 ? 'nothing new' : `${r.written} entr${r.written === 1 ? 'y' : 'ies'} written`) : '';
  return `Copied ${ago(s.last_success_unix, now)}${what ? `: ${what}` : ''}`;
}

/** Settings: copy the nights to a HomeAPI server. */
export function HomeApiCard() {
  const api = useApi();
  const [status, reload] = useLoad(() => api.homeapi(), []);
  const [editing, setEditing] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const run = (work: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    work().then(() => { setEditing(false); reload(); }, (e: unknown) => setError(e instanceof Error ? e.message : String(e)))
      .finally(() => setBusy(false));
  };
  return (
    <div className="card">
      <h2><span>HomeAPI</span>{status.state === 'ready' && status.data.configured && <span className="chip ok">On</span>}</h2>
      {status.state !== 'ready' ? <Pending loaded={status} /> : editing || !status.data.configured ? (
        <HomeApiForm status={status.data} busy={busy} onCancel={status.data.configured ? () => setEditing(false) : null}
          onSave={(c) => run(() => api.setHomeapi(c))} />
      ) : (
        <>
          <div className="row"><span>Server</span><span className="mono">{status.data.url}</span></div>
          <div className="row"><span>Category</span><span className="mono">{status.data.category}</span></div>
          <div className="row"><span>How often</span>
            <span>{INTERVALS.find(([m]) => m === status.data.every_minutes)?.[1] ?? `Every ${status.data.every_minutes} min`}, and after each sync</span></div>
          <div className="row"><span>Ring key</span><span>{status.data.backup_key ? 'Copied' : 'Not copied'}</span></div>
          <p className={status.data.last_error ? 'error' : 'sub'} role="status">{pushText(status.data)}</p>
          <button className="btn" disabled={busy} onClick={() => run(() => api.pushHomeapi())}>Copy now</button>
          <button className="btn ghost" disabled={busy} onClick={() => setEditing(true)}>Change</button>
          <button className="btn ghost" disabled={busy} onClick={() => run(() => api.clearHomeapi())}>Stop copying</button>
        </>
      )}
      {error && <p className="error" role="alert">{error}</p>}
    </div>
  );
}

function HomeApiForm(props: {
  status: HomeApiStatus;
  busy: boolean;
  onSave(c: { url: string; category: string; every_minutes: number; backup_key: boolean }): void;
  onCancel: (() => void) | null;
}) {
  const s = props.status;
  // A redacted address can't be sent back: changing settings means typing it again.
  const [url, setUrl] = useState(s.url && !s.url.includes('•') ? s.url : '');
  const [category, setCategory] = useState(s.category ?? 'openring');
  const [every, setEvery] = useState(s.every_minutes ?? 60);
  const [backupKey, setBackupKey] = useState(s.backup_key);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    props.onSave({ url: url.trim(), category: category.trim(), every_minutes: every, backup_key: backupKey });
  };
  return (
    <form className="form" onSubmit={submit}>
      <p className="sub">Copy each night's numbers and the ring's setup to your HomeAPI server, so they are there for your other tools, and so a new phone can set the ring up from them.</p>
      <label>Server address
        <input type="url" required placeholder="http://nas.local:9999" value={url} onChange={(e) => setUrl(e.target.value)} />
      </label>
      <label>Category
        <input required maxLength={200} value={category} onChange={(e) => setCategory(e.target.value)} />
      </label>
      <label>How often
        <select value={every} onChange={(e) => setEvery(Number(e.target.value))}>
          {INTERVALS.map(([m, l]) => <option key={m} value={m}>{l}</option>)}
        </select>
      </label>
      <label className="check">
        <input type="checkbox" checked={backupKey} onChange={(e) => setBackupKey(e.target.checked)} />
        <span>Also copy the ring's key, so a new phone can use the ring without a factory reset.
          HomeAPI has no password: anyone who can reach it can read the key.</span>
      </label>
      <button className="btn" type="submit" disabled={props.busy}>{props.busy ? 'Checking…' : 'Save'}</button>
      {props.onCancel && <button className="btn ghost" type="button" onClick={props.onCancel}>Cancel</button>}
    </form>
  );
}
