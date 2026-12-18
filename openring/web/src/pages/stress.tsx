import { useState } from 'react';
import type { Resilience, ResilienceLevel, Stress, StressDay, StressState } from '../api.ts';
import { Page, Pending, useApi, useLoad } from '../app.tsx';
import { Bars } from '../components/charts.tsx';
import { day, duration, num, percent } from '../format.ts';

export const STATE_COLOR: Record<StressState, string> = {
  stressed: 'var(--heart)',
  engaged: 'var(--warm)',
  relaxed: 'var(--sky)',
  restored: 'var(--primary)',
};

const STATE_NAME: Record<StressState, string> = {
  stressed: 'Stressed', engaged: 'Engaged', relaxed: 'Relaxed', restored: 'Restored',
};

const SUMMARY: Record<NonNullable<StressDay['summary']>, string> = {
  stressful: 'A stressful day', normal: 'A normal day', restored: 'A restored day',
};

export const LEVEL: Record<ResilienceLevel, { word: string; say: string }> = {
  limited: { word: 'Limited', say: 'Stress has been outweighing recovery. Rest and sleep come first.' },
  adequate: { word: 'Adequate', say: 'Recovery is keeping up, just. Protect your sleep and quiet time.' },
  solid: { word: 'Solid', say: 'Stress and recovery are in balance.' },
  strong: { word: 'Strong', say: 'You recover well from what the days bring.' },
  exceptional: { word: 'Exceptional', say: 'Recovery is well ahead of stress.' },
};

const NOTE = "Open Ring's own reading of your daytime heart rate and heart rate variability, while you're "
  + "awake and sitting still, against what is usual for you over two weeks: heart rate higher and "
  + "variability lower than usual reads as stress, the other way round as recovery. Movement, caffeine, "
  + "heat and illness move them too, and Oura's own stress model isn't available to Open Ring, so the "
  + 'numbers differ from the Oura app.';

export function StressPage() {
  const api = useApi();
  const [loaded] = useLoad(() => api.stress(), []);
  const [picked, setPicked] = useState<string | null>(null);
  if (loaded.state !== 'ready') return <Page title="Stress"><Pending loaded={loaded} /></Page>;
  const s: Stress = loaded.data;
  const measured = s.days.filter((d) => d.measured_s > 0);
  return (
    <Page title="Stress">
      {s.resilience && <ResilienceCard r={s.resilience} />}
      {measured.length === 0
        ? <Missing s={s} />
        : <DayCard days={measured} picked={picked} pick={setPicked} />}
      {measured.length > 1 && <History days={s.days} />}
      <p className="note">{NOTE}</p>
    </Page>
  );
}

function Missing(props: { s: Stress }) {
  const { s } = props;
  return (
    <div className="card">
      <h2><span>Daytime stress</span></h2>
      {s.missing === 'baseline'
        ? <p className="sub" role="status">
            Learning what is usual for you: {s.slots} of {s.slots_needed} quarter hours measured.
            Stress shows once there are enough, usually within a day or two of wearing the ring.
          </p>
        : <p className="sub">
            No daytime heart rate yet. The ring measures it now and then while you're awake and still;
            check that daytime heart rate is on (Ring → Measurements), then sync after a few hours.
          </p>}
    </div>
  );
}

function DayCard(props: { days: StressDay[]; picked: string | null; pick: (date: string) => void }) {
  const { days } = props;
  const index = props.picked ? Math.max(0, days.findIndex((d) => d.date === props.picked)) : days.length - 1;
  const d = days[index]!;
  const states: [StressState, number][] = [
    ['stressed', d.stressed_s], ['engaged', d.engaged_s], ['relaxed', d.relaxed_s], ['restored', d.restored_s],
  ];
  return (
    <>
      <div className="card">
        <h2>
          {index > 0 ? <button className="link" aria-label="Earlier day" onClick={() => props.pick(days[index - 1]!.date)}>‹</button> : <span />}
          <span>{day(d.start + 12 * 3600)}</span>
          {index < days.length - 1 ? <button className="link" aria-label="Later day" onClick={() => props.pick(days[index + 1]!.date)}>›</button> : <span />}
        </h2>
        <p className="big-word">{d.summary ? SUMMARY[d.summary] : 'Not enough measured yet'}</p>
        <Strip d={d} />
        <div className="legend">
          {states.map(([k]) => <span key={k}><i style={{ background: STATE_COLOR[k] }} />{STATE_NAME[k]}</span>)}
        </div>
      </div>
      <div className="tiles">
        {states.map(([k, s]) => (
          <div className="tile" key={k}>
            <span>{STATE_NAME[k]}</span>
            <b>{duration(s)}</b>
            <em>{percent(d.measured_s ? s / d.measured_s : null)} of measured</em>
          </div>
        ))}
      </div>
    </>
  );
}

/** The day's quarter hours, coloured by state, 06:00 to midnight. */
export function Strip(props: { d: StressDay; width?: number; height?: number }) {
  const { d, width = 320, height = 34 } = props;
  const from = d.start + 6 * 3600;
  const span = 18 * 3600;
  const x = (t: number) => ((t - from) / span) * width;
  const label = `${STATE_NAME.stressed} ${duration(d.stressed_s)}, ${STATE_NAME.restored} ${duration(d.restored_s)}`;
  return (
    <svg className="chart" viewBox={`0 0 ${width} ${height + 14}`} role="img" aria-label={`Stress through the day: ${label}`}>
      <rect x={0} y={0} width={width} height={height} rx={6} fill="var(--raised)" />
      {d.slots.filter((s) => s.start >= from).map((s) => (
        <rect key={s.start} x={x(s.start)} y={0} width={Math.max((900 / span) * width, 1.5)} height={height} fill={STATE_COLOR[s.state]} />
      ))}
      {[6, 12, 18].map((h) => (
        <text key={h} x={x(d.start + h * 3600) + 2} y={height + 12} fontSize={10} fill="var(--faint)">{String(h).padStart(2, '0')}:00</text>
      ))}
    </svg>
  );
}

function ResilienceCard(props: { r: Resilience }) {
  const { r } = props;
  return (
    <div className="card">
      <h2><span>Resilience</span><span>{r.days} days</span></h2>
      <p className="big-word">{LEVEL[r.level].word}</p>
      <p className="sub">{LEVEL[r.level].say}</p>
      <div className="tiles">
        <div className="tile"><span>Sleep recovery</span><b>{percent(r.sleep_recovery)}</b><em>sleep score, HRV balance, overnight recovery</em></div>
        <div className="tile"><span>Daytime recovery</span><b>{percent(r.daytime_recovery)}</b>
          <em>{r.daytime_recovery == null ? 'needs three measured days' : 'restored against stressed time'}</em></div>
      </div>
      {r.stress_load != null && <p className="sub">Stressed {percent(r.stress_load)} of the measured time.</p>}
      {r.provisional && <p className="note">From sleep alone until there are three days of daytime readings.</p>}
    </div>
  );
}

function History(props: { days: StressDay[] }) {
  const recent = props.days.slice(-14);
  const hours = (f: (d: StressDay) => number) => recent.map((d) => (d.measured_s ? f(d) / 3600 : null));
  return (
    <div className="card">
      <h2><span>Last {recent.length} days</span></h2>
      <p className="sub">Hours stressed</p>
      <Bars values={hours((d) => d.stressed_s)} color={STATE_COLOR.stressed} label="Hours stressed by day" fromZero />
      <p className="sub">Hours restored</p>
      <Bars values={hours((d) => d.restored_s)} color={STATE_COLOR.restored} label="Hours restored by day" fromZero />
      <p className="sub">Sleep recovery by night</p>
      <Bars values={recent.map((d) => d.sleep_recovery == null ? null : d.sleep_recovery * 100)} color="var(--rem)" label="Sleep recovery by day" fromZero />
      <p className="note">Average {num(mean(hours((d) => d.stressed_s)), 1)} h stressed, {num(mean(hours((d) => d.restored_s)), 1)} h restored.</p>
    </div>
  );
}

function mean(v: (number | null)[]): number | null {
  const k = v.filter((x): x is number => x != null);
  return k.length ? k.reduce((a, b) => a + b, 0) / k.length : null;
}
