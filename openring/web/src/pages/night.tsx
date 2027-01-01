import { useEffect } from 'react';
import { Link, useParams } from 'react-router-dom';
import type { Night, NightList, OuraReference, Spo2, StageSource, Stages, Summary } from '../api.ts';
import { Page, Pending, useApi, useLoad } from '../app.tsx';
import { SCORES_NOTE, ScoreCard } from '../components/scores.tsx';
import { Hypnogram, STAGE_COLOR, STAGE_NAME, TimeChart } from '../components/charts.tsx';
import { clock, day, duration, nightTitle, num, percent, signed, versus } from '../format.ts';
import { temp, tempDelta, tempLabel } from '../units.ts';
import { AWAKE, DEEP, LIGHT, REM } from '../api.ts';

/** `/` is the latest night, `/night/:id` any other, or a nap: naps are never among the nights. */
export function NightPage() {
  const api = useApi();
  const { id } = useParams();
  const [list, reload] = useLoad(() => api.nights(), []);
  const estimating = list.state === 'ready' ? list.data.available.estimating : 0;
  // While the engine estimates stages, look again now and then: each night
  // shows its stages as soon as it is done.
  useEffect(() => {
    if (estimating === 0) return;
    const timer = setTimeout(reload, ESTIMATING_POLL_MS);
    return () => clearTimeout(timer);
  }, [estimating, list, reload]);
  if (list.state !== 'ready') return <Page title="Last night"><Pending loaded={list} /></Page>;
  const { nights, naps } = list.data;
  const latest = nights[nights.length - 1];
  if (id === undefined && !latest) {
    return (
      <Page title="Last night">
        <NoNights list={list.data} />
        <NapsCard naps={naps} title="Naps" />
      </Page>
    );
  }
  const wanted = id === undefined ? latest!.id : Number(id);
  const nap = naps.findIndex((n) => n.id === wanted);
  if (nap >= 0) {
    return (
      <Page title="Nap">
        <NightDetail id={wanted} prev={naps[nap - 1]?.id} next={naps[nap + 1]?.id} estimating={estimating} />
      </Page>
    );
  }
  const index = nights.findIndex((n) => n.id === wanted);
  if (index < 0) return <Page title="Night"><p className="error" role="alert">No such night.</p></Page>;
  return (
    <Page title={index === nights.length - 1 ? 'Last night' : 'Night'}>
      <NightDetail id={wanted} prev={nights[index - 1]?.id} next={nights[index + 1]?.id} estimating={estimating}
        naps={napsAfter(naps, nights, index)} />
    </Page>
  );
}

/** The naps of the day a night ended: those after it and before the next night. */
export function napsAfter(naps: Summary[], nights: Summary[], index: number): Summary[] {
  const from = nights[index]?.end_unix ?? Infinity;
  const to = nights[index + 1]?.start_unix ?? Infinity;
  return naps.filter((n) => n.start_unix >= from && n.start_unix < to);
}

/** Naps, each a link to its own page (what a night's page has, without the scores). */
export function NapsCard(props: { naps: Summary[]; title: string }) {
  if (props.naps.length === 0) return null;
  const total = props.naps.reduce((a, n) => a + (n.total_sleep_s ?? n.time_in_bed_s), 0);
  return (
    <div className="card">
      <h2><span>{props.title}</span><span>{duration(total)}</span></h2>
      {props.naps.map((n) => (
        <Link className="row" key={n.id} to={`/night/${n.id}`}>
          <span>{day(n.start_unix)} · {clock(n.start_unix)} – {clock(n.end_unix)}</span>
          <span>{duration(n.total_sleep_s ?? n.time_in_bed_s)}{n.total_sleep_s != null ? ' asleep' : ' in bed'}</span>
        </Link>
      ))}
    </div>
  );
}

function NoNights(props: { list: NightList }) {
  return (
    <div className="card">
      <h2><span>No nights yet</span></h2>
      <p className="sub">
        Nights appear once the ring has recorded a bedtime and Open Ring has synced it.
        Wear the ring to bed, then sync from the Ring tab in the morning.
      </p>
      {props.list.undated_nights > 0 && (
        <p className="sub">
          {props.list.undated_nights} night{props.list.undated_nights === 1 ? '' : 's'} could
          not be placed on the calendar yet: the next sync sets the ring's clock.
        </p>
      )}
    </div>
  );
}

/** How often the page looks again while stages are being estimated. */
export const ESTIMATING_POLL_MS = 5000;

/** A night, or a nap: the arrows go to the next of the same kind. */
function NightDetail(props: {
  id: number; prev: number | undefined; next: number | undefined; estimating: number; naps?: Summary[];
}) {
  const api = useApi();
  // A night still being staged is read again as the count goes down.
  const [night] = useLoad(() => api.night(props.id), [props.id, props.estimating]);
  if (night.state !== 'ready') return <Pending loaded={night} />;
  const n = night.data;
  const what = n.kind === 'nap' ? 'nap' : 'night';
  return (
    <>
      <div className="card">
        <h2>
          {props.prev !== undefined ? <Link to={`/night/${props.prev}`} aria-label={`Earlier ${what}`}>‹</Link> : <span />}
          <span>{nightTitle(n.start_unix, n.end_unix)}</span>
          {props.next !== undefined ? <Link to={`/night/${props.next}`} aria-label={`Later ${what}`}>›</Link> : <span />}
        </h2>
        <div className="big">{duration(n.total_sleep_s ?? n.time_in_bed_s)}</div>
        <div className="sub">
          {n.total_sleep_s != null ? `asleep · ${duration(n.time_in_bed_s)} in bed` : 'in bed'} · {clock(n.start_unix)} – {clock(n.end_unix)}
        </div>
        {n.source === 'oura' && (
          <p className="note">
            From your Oura export: the ring's own records don't have this {what}.
            {ouraScored(n.oura)}
          </p>
        )}
      </div>
      <Scores night={n} />
      {n.source === 'ring' && n.oura && <OuraCompare night={n} oura={n.oura} />}
      <NapsCard naps={props.naps ?? []} title="Naps that day" />
      <div className="card">
        <h2>
          <span>Sleep stages</span>
          {n.stages && <span className="tag">{STAGE_ORIGIN[n.stages.source]}</span>}
        </h2>
        {n.stages ? <StagesCard night={n} /> : <NoStages estimating={props.estimating} what={what} />}
      </div>
      <Vitals night={n} />
      {(n.series.hr.points.length > 0 || n.series.hrv.points.length > 0) && (
        <div className="card">
          <h2><span>{n.kind === 'nap' ? 'Heart rate & HRV' : 'Heart rate & HRV overnight'}</span></h2>
          <TimeChart from={n.start_unix} to={n.end_unix} lines={[
            { points: n.series.hr.points, color: 'var(--heart)', label: 'Heart rate' },
            { points: n.series.hrv.points, color: 'var(--primary)', label: 'HRV' },
          ]} />
          <div className="legend">
            <span><i style={{ background: 'var(--heart)' }} />Heart rate</span>
            <span><i style={{ background: 'var(--primary)' }} />HRV</span>
          </div>
        </div>
      )}
      {n.series.temperature.points.length > 0 && (
        <div className="card">
          <h2><span>Skin temperature</span></h2>
          <TimeChart from={n.start_unix} to={n.end_unix} height={70}
            lines={[{ points: n.series.temperature.points, color: 'var(--warm)', label: 'Skin temperature' }]} />
        </div>
      )}
      {n.spo2 ? <OxygenCard night={n} spo2={n.spo2} />
        : n.kind !== 'nap' && n.spo2_average == null && <NoOxygen />}
      <About night={n} />
    </>
  );
}

const STAGE_ORIGIN: Record<StageSource, string> = {
  ring: 'from the ring', estimated: 'estimated', oura: 'from Oura',
};

/** Oura's own scores for a night only its export has, said in a line. */
export function ouraScored(o: OuraReference | null): string {
  const parts = [
    o?.sleep_score != null ? `sleep ${o.sleep_score}` : null,
    o?.readiness_score != null ? `readiness ${o.readiness_score}` : null,
  ].filter((p) => p != null);
  return parts.length ? ` Oura scored it: ${parts.join(', ')}.` : '';
}

/** One line of a night's comparison: Open Ring's number, and Oura's for the same night. */
export interface Compared { label: string; ours: string; oura: string }

/**
 * A night both have, number by number: only what Oura's export gives. The
 * temperature is left out: each is against its own baseline.
 */
export function compared(n: Night, o: OuraReference): Compared[] {
  const rows: [string, number | null, number | null, (v: number | null) => string][] = [
    ['Sleep score', n.sleep_score, o.sleep_score, (v) => num(v)],
    ['Readiness score', n.readiness_score, o.readiness_score, (v) => num(v)],
    ['Asleep', n.total_sleep_s, o.total_sleep_s, duration],
    ['Deep', n.deep_s, o.deep_s, duration],
    ['REM', n.rem_s, o.rem_s, duration],
    ['Light', n.light_s, o.light_s, duration],
    ['Awake', n.awake_s, o.awake_s, duration],
    ['Efficiency', n.efficiency, o.efficiency, percent],
    ['Lowest heart rate', n.hr_lowest, o.hr_lowest, (v) => (v == null ? '—' : `${num(v)} bpm`)],
    ['Average HRV', n.hrv_average, o.hrv_average, (v) => (v == null ? '—' : `${num(v)} ms`)],
    ['Blood oxygen', n.spo2_average, o.spo2_average, (v) => (v == null ? '—' : `${num(v, 1)}%`)],
  ];
  return rows.filter(([, , theirs]) => theirs != null)
    .map(([label, ours, theirs, show]) => ({ label, ours: show(ours), oura: show(theirs) }));
}

/** Oura's numbers for a night the ring's records have too, beside Open Ring's. */
function OuraCompare(props: { night: Night; oura: OuraReference }) {
  const rows = compared(props.night, props.oura);
  if (rows.length === 0) return null;
  return (
    <details className="card compare">
      <summary><span>Compared with Oura</span><span className="tag">from your export</span></summary>
      <table aria-label="This night in Open Ring and in Oura">
        <thead><tr><th /><th scope="col">Open Ring</th><th scope="col">Oura</th></tr></thead>
        <tbody>
          {rows.map((r) => (
            <tr key={r.label}><th scope="row">{r.label}</th><td>{r.ours}</td><td>{r.oura}</td></tr>
          ))}
        </tbody>
      </table>
      <p className="note">
        The same night, worked out twice from the same ring: Open Ring's from the records it read,
        Oura's by its own models. Small differences are expected.
      </p>
    </details>
  );
}

/**
 * Contributors whose values this page shows elsewhere (stages, details,
 * vitals): their rows say only how they rate.
 */
export const SHOWN_ON_NIGHT: ReadonlySet<string> = new Set([
  'total_sleep', 'rem', 'deep', 'efficiency', 'latency', 'restfulness',
  'resting_hr', 'hrv_balance', 'temperature', 'previous_night',
]);

function Scores(props: { night: Night }) {
  const { sleep, readiness } = props.night.scores;
  if (!sleep && !readiness) return null;
  return (
    <div className="scores">
      {sleep && <ScoreCard title="Sleep" score={sleep} shown={SHOWN_ON_NIGHT} />}
      {readiness && <ScoreCard title="Readiness" score={readiness} shown={SHOWN_ON_NIGHT} />}
    </div>
  );
}

/** What the page's estimates are, said once at the bottom. */
function About(props: { night: Night }) {
  const n = props.night;
  const parts: string[] = [];
  if (n.kind === 'nap') {
    parts.push('A nap is a sleep of under three hours in the daytime. It is kept apart from your nights: it has no scores, and its “usual” is your earlier naps.');
  }
  if (n.stages?.source === 'estimated') {
    parts.push(`Sleep stages are estimated by Open Ring from the ${n.kind === 'nap' ? "nap's" : "night's"} heart beats, motion and temperature (upstream's sleep stager), not measured as in a sleep lab.`);
  }
  if (n.source === 'oura') {
    parts.push(`This ${n.kind === 'nap' ? 'nap' : 'night'} comes from your Oura export${n.stages?.source === 'oura' ? ', its sleep stages in 5-minute steps' : ''}. The scores are still Open Ring's own, worked out from Oura's measurements.`);
  }
  if (n.scores.sleep || n.scores.readiness) parts.push(SCORES_NOTE);
  return parts.length ? <p className="note">{parts.join(' ')}</p> : null;
}

function NoStages(props: { estimating: number; what: 'night' | 'nap' }) {
  if (props.estimating > 0) {
    return (
      <p className="sub" role="status">
        Estimating sleep stages from the {props.what}'s heart beats, motion and temperature
        ({props.estimating} night{props.estimating === 1 ? '' : 's'} to go)…
      </p>
    );
  }
  return (
    <p className="sub">
      No sleep stages for this {props.what}: the ring sent no hypnogram, and it recorded too little
      heart rate, motion or temperature to estimate them.
    </p>
  );
}

/** Each stage's time, and the sleep stages' share of the time asleep (awake has none). */
export function stageShares(s: Stages): { code: number; seconds: number; share: number | null }[] {
  const asleep = Math.max(s.total_sleep_s, 1);
  return [
    { code: DEEP, seconds: s.deep_s, share: s.deep_s / asleep },
    { code: LIGHT, seconds: s.light_s, share: s.light_s / asleep },
    { code: REM, seconds: s.rem_s, share: s.rem_s / asleep },
    { code: AWAKE, seconds: s.awake_s, share: null },
  ];
}

function StagesCard(props: { night: Night }) {
  const n = props.night;
  const s = n.stages!;
  const longest = Math.max(s.deep_s, s.light_s, s.rem_s, s.awake_s, 1);
  return (
    <>
      <Hypnogram codes={s.codes} from={n.start_unix} to={n.end_unix} />
      <div className="stages" role="list" aria-label="Time in each stage">
        {stageShares(s).map(({ code, seconds, share }) => (
          <div className="stage" role="listitem" key={code}>
            <span><i style={{ background: STAGE_COLOR[code] }} />{STAGE_NAME[code]}</span>
            <i><b style={{ width: `${(seconds / longest) * 100}%`, background: STAGE_COLOR[code] }} /></i>
            <span>{duration(seconds)}</span>
            <em>{share == null ? '' : percent(share)}</em>
          </div>
        ))}
      </div>
      <p className="note">Shares are of the time asleep.</p>
      <dl className="facts" aria-label="Sleep details">
        <Fact label="Fell asleep in" value={duration(s.onset_latency_s)} />
        <Fact label="Efficiency" value={percent(s.efficiency)} />
        <Fact label="Awake after falling asleep" value={duration(s.waso_s)} />
        <Fact label="Woke up" value={`${num(s.wake_count)} ${s.wake_count === 1 ? 'time' : 'times'}`} />
        <Fact label="First REM after" value={duration(s.rem_latency_s)} />
        <Fact label="Longest deep sleep" value={duration(s.longest_deep_s)} />
      </dl>
    </>
  );
}

function Fact(props: { label: string; value: string }) {
  return <div><dt>{props.label}</dt><dd>{props.value}</dd></div>;
}

export const BREATHING = {
  few: 'few',
  some: 'some',
  frequent: 'frequent',
} as const;

function OxygenCard(props: { night: Night; spo2: Spo2 }) {
  const { night: n, spo2: o } = props;
  return (
    <div className="card">
      <h2><span>Blood oxygen</span><span>{num(o.average, 1)}% average</span></h2>
      {n.series.spo2.points.length > 1 && (
        <TimeChart from={n.start_unix} to={n.end_unix} height={70}
          lines={[{ points: n.series.spo2.points, color: 'var(--primary)', label: 'Blood oxygen' }]} />
      )}
      <div className="tiles three">
        <Tile label="Lowest" value={num(o.lowest, 1)} unit="%" />
        <Tile label="Under 90%" value={`${num(o.below_90 * 100, 1)}%`} note="of readings" />
        <Tile label="Dips" value={num(o.dips_per_hour, 1)} unit="/h" note={BREATHING[o.breathing]} />
      </div>
      <p className="note">
        {o.source === 'ratio' ? "Converted from the ring's light ratios: an estimate. " : ''}
        A breathing dip is a fall of 3 points or more. Not a medical test: it can't diagnose sleep apnea,
        so if you often see frequent dips, talk to a doctor.
      </p>
    </div>
  );
}

/** The ring's blood-oxygen measurement among its capture features (`ringops`). */
const SPO2_FEATURE = 4;

/**
 * A night without blood oxygen says why, as far as the last read of the
 * ring's measurements tells (the engine's cache: this talks to no ring).
 */
function NoOxygen() {
  const api = useApi();
  const [features] = useLoad(() => api.features(), []);
  if (features.state !== 'ready') return null;
  const on = features.data.features.find((f) => f.id === SPO2_FEATURE)?.on;
  return (
    <div className="card">
      <h2><span>Blood oxygen</span></h2>
      <p className="sub">
        {on === false
          ? 'Blood oxygen is switched off on the ring, so this night has none. Switch it on and the next night will: it costs some battery.'
          : on === true
            ? 'The ring sent no blood oxygen for this night. It measures only during sleep, and a loose fit or a night before it was switched on leaves none.'
            : 'The ring sent no blood oxygen for this night. It measures only during sleep, and only when the measurement is switched on.'}
      </p>
      <Link className="row" to="/ring"><span>Measurements on the ring</span><span>›</span></Link>
    </div>
  );
}

function Tile(props: { label: string; value: string; unit?: string; note?: string; good?: boolean | null }) {
  return (
    <div className="tile">
      <span>{props.label}</span>
      <b>{props.value}{props.unit && props.value !== '—' && <small>{props.unit}</small>}</b>
      {props.note && <em className={props.good == null ? '' : props.good ? 'up' : 'down'}>{props.note}</em>}
    </div>
  );
}

function Vitals(props: { night: Night }) {
  const n = props.night;
  const hr = versus(n.hr_lowest, n.baselines.hr_lowest);
  const hrv = versus(n.hrv_average, n.baselines.hrv_average);
  const oxygen = n.spo2_average != null && !n.spo2;
  return (
    <div className={oxygen ? 'tiles' : 'tiles three'}>
      <Tile label="Lowest HR" value={num(n.hr_lowest)} unit="bpm"
        {...(hr ? { note: `${signed(hr.delta, 0)} vs usual`, good: !hr.higher } : {})} />
      <Tile label="Average HRV" value={num(n.hrv_average)} unit="ms"
        {...(hrv ? { note: `${signed(hrv.delta, 0)} vs usual`, good: hrv.higher } : {})} />
      <Tile label="Temperature" value={signed(n.temperature_deviation == null ? null : tempDelta(n.temperature_deviation))} unit={tempLabel()}
        note={n.temperature_deviation == null && n.temperature != null ? `${num(temp(n.temperature), 1)} ${tempLabel()}, no baseline yet` : 'vs usual'} />
      {oxygen && <Tile label="Blood oxygen" value={num(n.spo2_average)} unit="%" />}
    </div>
  );
}
