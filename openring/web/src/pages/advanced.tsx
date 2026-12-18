import { useState } from 'react';
import { Page, Pending, useApi, useLoad } from '../app.tsx';

/** Ring → Advanced: what is rarely needed, and the one thing that can't be undone. */
export function AdvancedPage() {
  const api = useApi();
  const [ring] = useLoad(() => api.ring(), []);
  return (
    <Page title="Advanced">
      <Redecode />
      {ring.state !== 'ready' ? <Pending loaded={ring} /> : <FactoryReset serial={ring.data.device?.serial ?? null} />}
    </Page>
  );
}

function Redecode() {
  const api = useApi();
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const run = () => {
    setBusy(true);
    setError(null);
    setDone(null);
    api.redecode().then(
      (r) => { setDone(`Decoded ${r.decoded} of ${r.total} events again.`); setBusy(false); },
      (e: unknown) => { setError(e instanceof Error ? e.message : String(e)); setBusy(false); },
    );
  };
  return (
    <div className="card">
      <h2><span>Re-decode stored events</span></h2>
      <p className="sub">
        Read every stored event again with this version's decoders. An update does this by itself when
        it brings better ones; this is for doing it by hand.
      </p>
      {done && <p role="status">{done}</p>}
      {error && <p className="error" role="alert">{error}</p>}
      <button className="btn ghost" onClick={run} disabled={busy}>{busy ? 'Decoding…' : 'Re-decode'}</button>
    </div>
  );
}

function FactoryReset(props: { serial: string | null }) {
  const api = useApi();
  const [typed, setTyped] = useState('');
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const run = () => {
    setBusy(true);
    setError(null);
    api.factoryReset(typed).then(
      () => { setDone(true); setBusy(false); },
      (e: unknown) => { setError(e instanceof Error ? e.message : String(e)); setBusy(false); },
    );
  };
  return (
    <div className="card danger">
      <h2><span>Factory reset</span></h2>
      <p className="sub">
        Wipes the ring: its key, its Bluetooth pairings and any events not synced yet. Data already on
        this phone stays. Afterwards pair the ring again (Ring → Set up the ring again). Sync first.
      </p>
      {done ? (
        <p role="status">The ring was told to reset. Pair it again to use it.</p>
      ) : props.serial == null ? (
        <p className="note">Sync the ring once first: its serial confirms a reset.</p>
      ) : (
        <form className="form" onSubmit={(e) => { e.preventDefault(); run(); }}>
          <label>
            Type the ring's serial ({props.serial}), or its last four characters, to confirm
            <input value={typed} onChange={(e) => setTyped(e.target.value)} autoComplete="off" spellCheck={false} />
          </label>
          {error && <p className="error" role="alert">{error}</p>}
          <button className="btn danger" type="submit" disabled={busy || typed.trim().length < 4}>
            {busy ? 'Resetting…' : 'Reset the ring'}
          </button>
        </form>
      )}
    </div>
  );
}
