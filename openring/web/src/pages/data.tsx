import { useRef, useState } from 'react';
import type { Export, ImportReport } from '../api.ts';
import { useApi } from '../app.tsx';
import { count } from '../format.ts';
import { phoneShell } from '../native.ts';

/** `73.7 kB`, `2.1 MB`. */
export function size(bytes: number): string {
  if (bytes < 1000) return `${bytes} B`;
  if (bytes < 1_000_000) return `${(bytes / 1000).toFixed(1)} kB`;
  return `${(bytes / 1_000_000).toFixed(1)} MB`;
}

/** What became of a copy: the owner is picking where to save it, or it was shared or downloaded. */
export type Delivery = 'saving' | 'shared' | 'downloaded';

/**
 * Where a copy goes. In the app: a place on the phone the owner picks
 * (`save`), or the share sheet (`share`, and in a shell too old to save).
 * In a browser a download (and on a server, whose files the phone doesn't
 * have: the app downloads it).
 */
export function deliver(e: Export, to: 'save' | 'share' = 'save'): Delivery {
  const n = phoneShell();
  if (to === 'save' && n?.saveExport) {
    n.saveExport(e.name);
    return 'saving';
  }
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

/** What to say of a copy. */
export function delivered(e: Export, d: Delivery): string {
  const file = `${e.name} (${size(e.bytes)})`;
  return d === 'saving' ? `${file} is ready: choose where to save it.` : `${file} ${d}.`;
}

/** What to say of a restore. */
export function restored(r: ImportReport): string {
  if (r.added === 0) return `Nothing new in that file: all of it is already here (${count(r.events)} records).`;
  return `Restored: ${count(r.added)} records added, ${count(r.events)} in all. Its nights appear as they are worked out.`;
}

export function DataCard() {
  const api = useApi();
  const [busy, setBusy] = useState<'export' | 'restore' | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const picker = useRef<HTMLInputElement>(null);
  const shell = phoneShell();
  const start = (what: 'export' | 'restore') => {
    setBusy(what);
    setError(null);
    setDone(null);
  };
  const failed = (e: unknown) => setError(e instanceof Error ? e.message : String(e));
  const run = (to: 'save' | 'share') => {
    start('export');
    api.exportData().then((e) => setDone(delivered(e, deliver(e, to))), failed).finally(() => setBusy(null));
  };
  const restore = (file: File | undefined) => {
    if (!file) return;
    start('restore');
    api.importData(file).then((r) => setDone(restored(r)), failed).finally(() => {
      setBusy(null);
      // The same file can be picked again.
      if (picker.current) picker.current.value = '';
    });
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
        desktop tools or a backup. Keep one somewhere safe: removing the app removes
        its data.
      </p>
      <button className="btn ghost" onClick={() => run('save')} disabled={busy !== null}>
        {busy === 'export' ? 'Exporting…' : 'Export the database'}
      </button>
      {shell?.saveExport && shell.shareExport && (
        <button className="btn ghost" onClick={() => run('share')} disabled={busy !== null}>Share a copy</button>
      )}
      <p className="sub">
        Restore from an export: its records are added to what is here. Nothing is
        removed, and the ring's setup stays as it is.
      </p>
      <input
        ref={picker}
        type="file"
        hidden
        aria-label="An exported database"
        onChange={(e) => restore(e.target.files?.[0])}
      />
      <button className="btn ghost" onClick={() => picker.current?.click()} disabled={busy !== null}>
        {busy === 'restore' ? 'Restoring…' : 'Restore from an export'}
      </button>
      {done && <p className="note" role="status">{done}</p>}
      {error && <p className="error" role="alert">{error}</p>}
    </div>
  );
}
