import { useState } from 'react';
import type { Export } from '../api.ts';
import { useApi } from '../app.tsx';
import { phoneShell } from '../native.ts';

/** `73.7 kB`, `2.1 MB`. */
export function size(bytes: number): string {
  if (bytes < 1000) return `${bytes} B`;
  if (bytes < 1_000_000) return `${(bytes / 1000).toFixed(1)} kB`;
  return `${(bytes / 1_000_000).toFixed(1)} MB`;
}

/**
 * Where a copy goes: the share sheet in the app, a download in a browser
 * (and on a server, whose files the phone doesn't have: the app downloads it).
 */
export function deliver(e: Export): 'shared' | 'downloaded' {
  const n = phoneShell();
  if (n?.shareExport) {
    n.shareExport(e.name);
    return 'shared';
  }
  const a = document.createElement('a');
  a.href = `/api/data/export/${encodeURIComponent(e.name)}`;
  a.download = e.name;
  document.body.appendChild(a);
  a.click();
  a.remove();
  return 'downloaded';
}

export function DataCard() {
  const api = useApi();
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const run = () => {
    setBusy(true);
    setError(null);
    setDone(null);
    api.exportData().then(
      (e) => setDone(`${e.name} (${size(e.bytes)}) ${deliver(e)}.`),
      (e: unknown) => setError(e instanceof Error ? e.message : String(e)),
    ).finally(() => setBusy(false));
  };
  return (
    <div className="card">
      <h2><span>Your data</span></h2>
      <p className="sub">
        Everything the ring records stays on this device, in the engine's database.
        Nothing is sent anywhere, unless you set up a HomeAPI copy above.
      </p>
      <p className="sub">
        Export a copy of the database (SQLite, upstream open_oura's format) for the
        desktop tools or a backup.
      </p>
      <button className="btn ghost" onClick={run} disabled={busy}>{busy ? 'Exporting…' : 'Export the database'}</button>
      {done && <p className="note" role="status">{done}</p>}
      {error && <p className="error" role="alert">{error}</p>}
    </div>
  );
}
