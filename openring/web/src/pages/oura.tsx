import { useRef, useState } from 'react';
import type { OuraReport, OuraStatus } from '../api.ts';
import { Pending, useApi, useLoad } from '../app.tsx';
import { count } from '../format.ts';

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

/** `2026-03-02` as `2 Mar 2026`. */
export function exportDay(date: string): string {
  const [y, m, d] = date.split('-').map(Number);
  return `${d} ${MONTHS[(m ?? 1) - 1]} ${y}`;
}

/** What is kept of Oura's exports. */
export function ouraKept(s: OuraStatus): string {
  if (s.sleeps === 0 && s.days === 0) return 'Nothing from Oura yet.';
  const span = s.first && s.last ? `, ${exportDay(s.first)} to ${exportDay(s.last)}` : '';
  return `${count(s.sleeps)} sleeps and ${count(s.days)} days of scores from Oura${span}.`;
}

/** What to say of an export just added. */
export function ouraAdded(r: OuraReport): string {
  if (r.added_sleeps === 0 && r.added_days === 0) return 'Nothing new in that export: all of it is already here.';
  return `Added ${count(r.added_sleeps)} sleeps and ${count(r.added_days)} days of scores.`;
}

/**
 * Oura's account export, for using Oura's app and Open Ring side by side:
 * added as often as the owner likes, forgotten on request.
 */
export function OuraCard() {
  const api = useApi();
  const [kept, reload] = useLoad(() => api.oura(), []);
  const [busy, setBusy] = useState<'add' | 'forget' | null>(null);
  // Forgetting is asked twice: the first press only arms it.
  const [sure, setSure] = useState(false);
  const [done, setDone] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const picker = useRef<HTMLInputElement>(null);
  const run = (what: 'add' | 'forget', work: () => Promise<string>) => {
    setBusy(what);
    setSure(false);
    setError(null);
    setDone(null);
    work().then(setDone, (e: unknown) => setError(e instanceof Error ? e.message : String(e))).finally(() => {
      setBusy(null);
      reload();
      // The same file can be picked again.
      if (picker.current) picker.current.value = '';
    });
  };
  const add = (file: File | undefined) => {
    if (file) run('add', () => api.importOura(file).then(ouraAdded));
  };
  const forget = () => {
    if (!sure) return setSure(true);
    run('forget', () => api.clearOura().then(() => "Oura's data is forgotten. The ring's own records are as they were."));
  };
  const has = kept.state === 'ready' && (kept.data.sleeps > 0 || kept.data.days > 0);
  return (
    <div className="card">
      <h2><span>From the Oura app</span></h2>
      <p className="sub">
        Using Oura's app as well? Add its data export here from time to time. Nights Open Ring
        missed are filled in from it, and the nights both have show Oura's numbers beside Open
        Ring's. It is kept on this device, apart from the ring's own records, which are never changed.
      </p>
      <p className="sub">
        Ask Oura for your data export (in its app's settings, or in Membership Hub on the web)
        and add the zip it gives you, as it is. A newer export later only adds what is new.
        Sleep, its stages, heart rate, HRV and the daily scores are used; the rest is passed over.
      </p>
      {kept.state !== 'ready' ? <Pending loaded={kept} /> : <p className="sub" role="status">{ouraKept(kept.data)}</p>}
      <input
        ref={picker}
        type="file"
        hidden
        aria-label="An Oura data export"
        onChange={(e) => add(e.target.files?.[0])}
      />
      <button className="btn ghost" onClick={() => picker.current?.click()} disabled={busy !== null}>
        {busy === 'add' ? 'Adding…' : 'Add an Oura export'}
      </button>
      {has && (
        <button className="btn ghost" onClick={forget} disabled={busy !== null}>
          {busy === 'forget' ? 'Forgetting…' : sure ? "Yes, forget Oura's data" : "Forget Oura's data"}
        </button>
      )}
      {done && <p className="note" role="status">{done}</p>}
      {error && <p className="error" role="alert">{error}</p>}
    </div>
  );
}
