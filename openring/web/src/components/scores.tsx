/** Sleep and readiness scores: the number, and what made it. Presentation only. */
import type { Contributor, Score } from '../api.ts';
import { duration, num, percent, signed } from '../format.ts';
import { tempDelta, tempLabel } from '../units.ts';

const h = (v: number) => duration(v * 3600);

/** Each contributor's name, and its measured value as text. */
export const CONTRIBUTORS: Record<string, { label: string; show: (v: number) => string }> = {
  total_sleep: { label: 'Total sleep', show: h },
  restfulness: { label: 'Restfulness', show: (v) => `${percent(v)} awake` },
  efficiency: { label: 'Efficiency', show: percent },
  rem: { label: 'REM sleep', show: h },
  deep: { label: 'Deep sleep', show: h },
  latency: { label: 'Fell asleep in', show: h },
  timing: { label: 'Timing', show: (v) => `midpoint ${h(v)} from 3:00` },
  resting_hr: { label: 'Resting heart rate', show: (v) => `${signed(v, 0)} bpm vs usual` },
  previous_night: { label: 'Previous night', show: (v) => `sleep ${num(v)}` },
  hrv_balance: { label: 'HRV balance', show: (v) => `${percent(v)} of usual` },
  temperature: { label: 'Body temperature', show: (v) => `${signed(tempDelta(v))} ${tempLabel()}` },
  sleep_balance: { label: 'Sleep balance', show: (v) => `${h(v)} a night` },
  previous_day: { label: 'Previous day activity', show: (v) => `${num(v)} MET-min` },
  activity_balance: { label: 'Activity balance', show: (v) => `${num(v)} MET-min a day` },
  recovery: { label: 'Recovery index', show: (v) => `lowest HR at ${percent(v)} of the night` },
};

/** How a 0–100 score reads. */
export function scoreWord(score: number): string {
  if (score >= 85) return 'Optimal';
  if (score >= 70) return 'Good';
  if (score >= 60) return 'Fair';
  return 'Pay attention';
}

/** The color a score or sub-score is drawn in. */
export function scoreColor(score: number): string {
  return score >= 85 ? 'var(--rem)' : score >= 70 ? 'var(--primary)' : score >= 60 ? 'var(--warm)' : 'var(--heart)';
}

/**
 * One contributor: its name, how it rates and a bar. Its value is said too,
 * unless the page already shows it (`shown`): then only the rating.
 */
function Row(props: { c: Contributor; shown: boolean }) {
  const { c } = props;
  const meta = CONTRIBUTORS[c.key] ?? { label: c.key, show: (v: number) => num(v, 2) };
  const said = c.value == null || c.score == null
    ? 'not yet'
    : props.shown ? scoreWord(c.score) : `${scoreWord(c.score)} · ${meta.show(c.value)}`;
  return (
    <div className="contrib" role="listitem">
      <span>{meta.label}</span>
      <i><b style={c.score == null ? {} : { width: `${c.score}%`, background: scoreColor(c.score) }} /></i>
      <em>{said}</em>
    </div>
  );
}

/** A score with its contributors, folded until opened. `shown`: the contributors whose values the page already shows. */
export function ScoreCard(props: { title: string; score: Score; note?: string; shown?: ReadonlySet<string> }) {
  const { score } = props;
  return (
    <details className="card score">
      <summary>
        <span className="dial" style={{ borderColor: scoreColor(score.score) }}>{score.score}</span>
        <span>
          <b>{props.title}</b>
          <small>{scoreWord(score.score)}{score.provisional ? ' · provisional' : ''}</small>
        </span>
      </summary>
      <div role="list" aria-label={`${props.title} contributors`}>
        {score.contributors.map((c) => <Row key={c.key} c={c} shown={props.shown?.has(c.key) ?? false} />)}
      </div>
      {score.provisional && (
        <p className="note">Provisional: some parts have no data yet, or your baselines are still forming (two weeks of nights).</p>
      )}
      {props.note && <p className="note">{props.note}</p>}
    </details>
  );
}

/** What the scores are, said once. */
export const SCORES_NOTE =
  "Open Ring's own scores: the parts and weights recovered from Oura's, the curves Open Ring's. Comparable night to night, not Oura's numbers.";
