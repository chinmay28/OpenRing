import { useEffect, useRef, useState } from 'react';
import type { Beat, LiveStatus } from '../api.ts';
import { Page, useApi } from '../app.tsx';
import { TimeChart } from '../components/charts.tsx';

/** Seconds of beats the chart keeps. */
export const WINDOW_S = 60;

const LABEL: Record<LiveStatus['state'], string> = {
  idle: 'Starting',
  waiting: 'Waiting for the ring',
  connecting: 'Connecting',
  streaming: 'Streaming',
  ended: 'Stopped',
  failed: 'Failed',
};

/** Keep the beats of the last `WINDOW_S` seconds, the newest last. */
export function keepRecent(beats: Beat[], beat: Beat): Beat[] {
  const from = beat.unix_ms - WINDOW_S * 1000;
  return [...beats.filter((b) => b.unix_ms > from), beat];
}

/**
 * Watching is what keeps the stream running: leaving the page closes it,
 * and the engine lets the ring go once nobody watches.
 */
export function LivePage() {
  const api = useApi();
  const [status, setStatus] = useState<LiveStatus>({ state: 'idle', message: null });
  const [beats, setBeats] = useState<Beat[]>([]);
  const [run, setRun] = useState(0);
  const stop = useRef<(() => void) | null>(null);
  useEffect(() => {
    setBeats([]);
    stop.current = api.live({
      status: setStatus,
      beat: (b) => setBeats((bs) => keepRecent(bs, b)),
    });
    return () => stop.current?.();
  }, [api, run]);
  const last = beats[beats.length - 1];
  const over = status.state === 'ended' || status.state === 'failed';
  return (
    <Page title="Live">
      <div className="live">
        <div className={last ? 'n' : 'n none'} aria-label="Current heart rate">{last ? last.bpm : '—'}</div>
        <div className="u">bpm</div>
      </div>
      <div className="card">
        <h2>
          <span>Last {WINDOW_S} s</span>
          <span className={`chip ${status.state === 'streaming' ? 'ok' : ''}`} role="status">{LABEL[status.state]}</span>
        </h2>
        {beats.length > 1 ? (
          <TimeChart from={last!.unix_ms / 1000 - WINDOW_S} to={last!.unix_ms / 1000} height={90}
            lines={[{ points: beats.map((b) => [b.unix_ms / 1000, b.bpm]), color: 'var(--heart)', label: 'Heart rate' }]} />
        ) : <p className="sub">{status.state === 'streaming' ? 'Waiting for beats. Make sure the ring is worn.' : ' '}</p>}
        {status.message && <p className={status.state === 'failed' ? 'error' : 'note'}>{status.message}</p>}
      </div>
      {beats.length > 0 && (
        <div className="card">
          <h2><span>Inter‑beat intervals</span><span>ms</span></h2>
          <div className="ibi">{beats.slice(-12).map((b) => <span key={b.unix_ms}>{b.ibi_ms}</span>)}</div>
        </div>
      )}
      {over ? (
        <button className="btn" onClick={() => setRun((r) => r + 1)}>Start again</button>
      ) : (
        <p className="note">Streaming keeps the ring's radio busy. It stops when you leave this page, and after ten minutes.</p>
      )}
    </Page>
  );
}
