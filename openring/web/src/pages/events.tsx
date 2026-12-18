import type { EventEntry, EventKind } from '../api.ts';
import { Page, Pending, useApi, useLoad } from '../app.tsx';
import { ago, clock, day } from '../format.ts';

/** How many of an event's fields its one-line summary shows. */
export const SUMMARY_FIELDS = 4;

/** One line of an event's fields: `temp_c 34.7 · ibi [3]`, the first few. */
export function fields(data: unknown): string {
  if (data === null || typeof data !== 'object' || Array.isArray(data)) return '';
  const parts = Object.entries(data as Record<string, unknown>).map(([k, v]) => `${k} ${short(v)}`);
  const more = parts.length > SUMMARY_FIELDS ? ` · +${parts.length - SUMMARY_FIELDS}` : '';
  return parts.slice(0, SUMMARY_FIELDS).join(' · ') + more;
}

function short(v: unknown): string {
  if (Array.isArray(v)) return `[${v.length}]`;
  if (v !== null && typeof v === 'object') return '{…}';
  if (typeof v === 'number') return Number.isInteger(v) ? `${v}` : `${Math.round(v * 100) / 100}`;
  return String(v);
}

/** When an event happened, or why that isn't known. */
export function when(unix: number | null): string {
  return unix === null ? 'undated' : `${day(unix)} ${clock(unix)}`;
}

export function EventsPage() {
  const api = useApi();
  const [log] = useLoad(() => api.events(), []);
  if (log.state !== 'ready') return <Page title="Events"><Pending loaded={log} /></Page>;
  const l = log.data;
  if (l.total === 0) {
    return (
      <Page title="Events">
        <p className="sub">No events yet: sync the ring from the Ring page.</p>
      </Page>
    );
  }
  return (
    <Page title="Events">
      <p className="sub">
        {l.total} events the ring recorded, as decoded. Nights are built from these once the ring has
        recorded a sleep.
      </p>
      <div className="card">
        <h2><span>By kind</span></h2>
        {l.kinds.map((k) => <KindRow key={k.tag} kind={k} />)}
      </div>
      <div className="card">
        <h2><span>Newest</span><span className="sub">{l.recent.length} of {l.total}</span></h2>
        {l.recent.map((e, i) => <EntryRow key={i} entry={e} />)}
      </div>
    </Page>
  );
}

function KindRow(props: { kind: EventKind }) {
  const k = props.kind;
  return (
    <div className="row">
      <span>{k.name}</span>
      <span>{k.count}{k.latest_unix !== null && ` · ${ago(k.latest_unix)}`}</span>
    </div>
  );
}

function EntryRow(props: { entry: EventEntry }) {
  const e = props.entry;
  return (
    <details className="event">
      <summary>
        <span className="row">
          <span>{e.name}</span>
          <span>{when(e.unix)}</span>
        </span>
        <span className="note">{fields(e.data)}</span>
      </summary>
      <pre>{JSON.stringify(e.data, null, 2)}</pre>
    </details>
  );
}
