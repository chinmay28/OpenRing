import { useEffect } from 'react';
import { Link, useParams } from 'react-router-dom';
import type { Night, NightList, Spo2, Stages } from '../api.ts';
import { Page, Pending, useApi, useLoad } from '../app.tsx';
import { SCORES_NOTE, ScoreCard } from '../components/scores.tsx';
import { Hypnogram, STAGE_COLOR, STAGE_NAME, TimeChart } from '../components/charts.tsx';
import { clock, duration, nightTitle, num, percent, signed, versus } from '../format.ts';
import { temp, tempDelta, tempLabel } from '../units.ts';
import { AWAKE, DEEP, LIGHT, REM } from '../api.ts';

/** `/` is the latest night, `/night/:id` any other. */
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
  const nights = list.data.nights;
  if (nights.length === 0) return <Page title="Last night"><NoNights list={list.data} /></Page>;
  const latest = nights[nights.length - 1]!;
  const wanted = id === undefined ? latest.id : Number(id);
  const index = nights.findIndex((n) => n.id === wanted);
  if (index < 0) return <Page title="Night"><p className="error" role="alert">No such night.</p></Page>;
  return (
    <Page title={index === nights.length - 1 ? 'Last night' : 'Night'}>
      <NightDetail id={wanted} prev={nights[index - 1]?.id} next={nights[index + 1]?.id} estimating={estimating} />
    </Page>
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

function NightDetail(props: { id: number; prev: number | undefined; next: number | undefined; estimating: number }) {
  const api = useApi();
  // A night still being staged is read again as the count goes down.
  const [night] = useLoad(() => api.night(props.id), [props.id, props.estimating]);
  if (night.state !== 'ready') return <Pending loaded={night} />;
  const n = night.data;
  return (
    <>
      <div className="card">
        <h2>
          {props.prev !== undefined ? <Link to={`/night/${props.prev}`} aria-label="Earlier night">‹</Link> : <span />}
          <span>{nightTitle(n.start_unix, n.end_unix)}</span>
          {props.next !== undefined ? <Link to={`/night/${props.next}`} aria-label="Later night">›</Link> : <span />}
        </h2>
        <div className="big">{duration(n.total_sleep_s ?? n.time_in_bed_s)}</div>
        <div className="sub">{n.total_sleep_s != null ? 'asleep' : 'in bed'} · {clock(n.start_unix)} – {clock(n.end_unix)}</div>
        {n.stages ? <StagesCard night={n} /> : <NoStages estimating={props.estimating} />}
      </div>
      <Scores night={n} />
      {n.stages && <StageDetails stages={n.stages} />}
      <Tiles night={n} />
      {(n.series.hr.points.length > 0 || n.series.hrv.points.length > 0) && (
        <div className="card">
          <h2><span>Heart rate &amp; HRV overnight</span></h2>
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
          <h2><span>Skin temperature</span><span>{n.temperature_deviation != null ? `${signed(tempDelta(n.temperature_deviation))} ${tempLabel()} vs usual` : `${num(n.temperature == null ? null : temp(n.temperature), 1)} ${tempLabel()}`}</span></h2>
          <TimeChart from={n.start_unix} to={n.end_unix} height={70}
            lines={[{ points: n.series.temperature.points, color: 'var(--warm)', label: 'Skin temperature' }]} />
        </div>
      )}
      {n.spo2 && <OxygenCard night={n} spo2={n.spo2} />}
      {(n.scores.sleep || n.scores.readiness) && <p className="note">{SCORES_NOTE}</p>}
    </>
  );
}

function Scores(props: { night: Night }) {
  const { sleep, readiness } = props.night.scores;
  if (!sleep && !readiness) return null;
  return (
    <div className="scores">
      {readiness && <ScoreCard title="Readiness" score={readiness} />}
      {sleep && <ScoreCard title="Sleep" score={sleep}
        {...(props.night.stages?.source === 'estimated' ? { note: 'From estimated stages.' } : {})} />}
    </div>
  );
}

function NoStages(props: { estimating: number }) {
  if (props.estimating > 0) {
    return (
      <p className="note" role="status">
        Estimating sleep stages from the night's heart beats, motion and temperature
        ({props.estimating} night{props.estimating === 1 ? '' : 's'} to go)…
      </p>
    );
  }
  return (
    <p className="note">
      No sleep stages for this night: the ring sent no hypnogram, and it recorded too little
      heart rate, motion or temperature to estimate them.
    </p>
  );
}

/** Each stage's share: of the time asleep, and awake of the time in bed. */
export function stageShares(s: Stages): { code: number; seconds: number; share: number }[] {
  const asleep = Math.max(s.total_sleep_s, 1);
  const inBed = Math.max(s.total_sleep_s + s.awake_s, 1);
  return [
    { code: DEEP, seconds: s.deep_s, share: s.deep_s / asleep },
    { code: LIGHT, seconds: s.light_s, share: s.light_s / asleep },
    { code: REM, seconds: s.rem_s, share: s.rem_s / asleep },
    { code: AWAKE, seconds: s.awake_s, share: s.awake_s / inBed },
  ];
}

function StagesCard(props: { night: Night }) {
  const s = props.night.stages!;
  const longest = Math.max(s.deep_s, s.light_s, s.rem_s, s.awake_s, 1);
  return (
    <>
      <Hypnogram codes={s.codes} />
      <div className="stages" role="list" aria-label="Time in each stage">
        {stageShares(s).map(({ code, seconds, share }) => (
          <div className="stage" role="listitem" key={code}>
            <span>{STAGE_NAME[code]}</span>
            <i><b style={{ width: `${(seconds / longest) * 100}%`, background: STAGE_COLOR[code] }} /></i>
            <span>{duration(seconds)}</span>
            <em>{percent(share)}</em>
          </div>
        ))}
      </div>
      <p className="note">
        {s.source === 'ring'
          ? "The ring's own sleep stages."
          : 'Estimated by Open Ring from the night\'s heart beats, motion and temperature (upstream\'s sleep stager): an estimate, not a sleep lab\'s.'}
        {' '}Deep, light and REM are shares of the time asleep; awake, of the time in bed.
      </p>
    </>
  );
}

function StageDetails(props: { stages: Stages }) {
  const s = props.stages;
  return (
    <div className="tiles">
      <Tile label="Fell asleep in" value={duration(s.onset_latency_s)} />
      <Tile label="Awake after falling asleep" value={duration(s.waso_s)} />
      <Tile label="Woke up" value={num(s.wake_count)} unit={s.wake_count === 1 ? 'time' : 'times'} />
      <Tile label="First REM after" value={duration(s.rem_latency_s)} />
      <Tile label="Longest deep sleep" value={duration(s.longest_deep_s)} />
      <Tile label="Efficiency" value={percent(s.efficiency)} />
    </div>
  );
}

export const BREATHING = {
  few: 'Few breathing dips',
  some: 'Some breathing dips',
  frequent: 'Frequent breathing dips',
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
      <div className="tiles">
        <Tile label="Lowest" value={num(o.lowest, 1)} unit="%" />
        <Tile label="Under 90%" value={`${num(o.below_90 * 100, 1)}%`} note="of readings" />
        <Tile label="Breathing dips" value={num(o.dips_per_hour, 1)} unit="/h" note={BREATHING[o.breathing]} />
      </div>
      <p className="note">
        {o.source === 'ratio'
          ? "Converted from the ring's light ratios with upstream's calibration, so read it as an estimate. "
          : "The ring's own readings. "}
        A breathing dip is a fall of 3 points or more from the ten minutes before.
        This is not a medical test and can't diagnose sleep apnea; if you often see frequent dips, talk to a doctor.
      </p>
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

function Tiles(props: { night: Night }) {
  const n = props.night;
  const hr = versus(n.hr_lowest, n.baselines.hr_lowest);
  const hrv = versus(n.hrv_average, n.baselines.hrv_average);
  return (
    <div className="tiles">
      <Tile label="Lowest heart rate" value={num(n.hr_lowest)} unit="bpm"
        {...(hr ? { note: `${signed(hr.delta, 0)} vs usual`, good: !hr.higher } : {})} />
      <Tile label="Average HRV" value={num(n.hrv_average)} unit="ms"
        {...(hrv ? { note: `${signed(hrv.delta, 0)} vs usual`, good: hrv.higher } : {})} />
      <Tile label="Temperature" value={signed(n.temperature_deviation == null ? null : tempDelta(n.temperature_deviation))} unit={tempLabel()}
        {...(n.temperature_deviation == null && n.temperature != null ? { note: `${num(temp(n.temperature), 1)} ${tempLabel()}, no baseline yet` } : {})} />
      {n.spo2_average != null && !n.spo2 && <Tile label="Blood oxygen" value={num(n.spo2_average)} unit="%" />}
      <Tile label="Time in bed" value={duration(n.time_in_bed_s)} />
    </div>
  );
}
