import { Link, useParams } from 'react-router-dom';
import type { Night, NightList } from '../api.ts';
import { Page, Pending, useApi, useLoad } from '../app.tsx';
import { Hypnogram, STAGE_COLOR, STAGE_NAME, TimeChart } from '../components/charts.tsx';
import { clock, duration, nightTitle, num, percent, signed, versus } from '../format.ts';
import { temp, tempDelta, tempLabel } from '../units.ts';
import { AWAKE, DEEP, LIGHT, REM } from '../api.ts';

/** `/` is the latest night, `/night/:id` any other. */
export function NightPage() {
  const api = useApi();
  const { id } = useParams();
  const [list] = useLoad(() => api.nights(), []);
  if (list.state !== 'ready') return <Page title="Last night"><Pending loaded={list} /></Page>;
  const nights = list.data.nights;
  if (nights.length === 0) return <Page title="Last night"><NoNights list={list.data} /></Page>;
  const latest = nights[nights.length - 1]!;
  const wanted = id === undefined ? latest.id : Number(id);
  const index = nights.findIndex((n) => n.id === wanted);
  if (index < 0) return <Page title="Night"><p className="error" role="alert">No such night.</p></Page>;
  return (
    <Page title={index === nights.length - 1 ? 'Last night' : 'Night'}>
      <NightDetail id={wanted} prev={nights[index - 1]?.id} next={nights[index + 1]?.id} />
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

function NightDetail(props: { id: number; prev: number | undefined; next: number | undefined }) {
  const api = useApi();
  const [night] = useLoad(() => api.night(props.id), [props.id]);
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
        {n.stages ? <StagesCard night={n} /> : (
          <p className="note">Sleep stages pending: the ring sent no hypnogram for this night.</p>
        )}
      </div>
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
      <p className="note">
        Sleep and readiness scores aren't shown yet: open_oura computes them only in its research
        tools, calibrated to each person's Oura export. They will appear here once its Rust
        crates port them.
      </p>
    </>
  );
}

function StagesCard(props: { night: Night }) {
  const s = props.night.stages!;
  const parts: [number, number][] = [[AWAKE, s.awake_s], [REM, s.rem_s], [LIGHT, s.light_s], [DEEP, s.deep_s]];
  return (
    <>
      <Hypnogram codes={s.codes} />
      <div className="legend">
        {parts.map(([code, secs]) => (
          <span key={code}><i style={{ background: STAGE_COLOR[code] }} />{STAGE_NAME[code]} {duration(secs)}</span>
        ))}
      </div>
    </>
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
      <Tile label="Efficiency" value={percent(n.efficiency)} />
      <Tile label="Temperature" value={signed(n.temperature_deviation == null ? null : tempDelta(n.temperature_deviation))} unit={tempLabel()}
        {...(n.temperature_deviation == null && n.temperature != null ? { note: `${num(temp(n.temperature), 1)} ${tempLabel()}, no baseline yet` } : {})} />
      {n.spo2_average != null && <Tile label="Blood oxygen" value={num(n.spo2_average)} unit="%" />}
      <Tile label="Time in bed" value={duration(n.time_in_bed_s)} />
    </div>
  );
}
