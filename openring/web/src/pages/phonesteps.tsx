import { useEffect, useState } from 'react';
import { NATIVE_EVENT, phoneShell } from '../native.ts';

/** What each Health Connect permission adds, in the order shown. */
export const HEALTH_KINDS = [
  ['steps', 'Steps', 'averaged with the ring’s two estimates'],
  ['workouts', 'Workouts', 'name the ring’s, and add the ones it missed'],
  ['weight', 'Weight', 'for calories, and a trend'],
  ['distance', 'Distance', 'measured, where steps only estimate it'],
  ['calories', 'Active calories', 'a watch’s, beside the ring’s'],
  ['vo2max', 'VO2 max', 'a watch’s measurement, in place of the estimate'],
] as const;

export type HealthKind = (typeof HEALTH_KINDS)[number][0];

/** The shell's `healthAccess()` JSON; anything unreadable is "not allowed". */
export function parseAccess(json: string | undefined): Partial<Record<HealthKind, boolean>> {
  if (!json) return {};
  try {
    const v: unknown = JSON.parse(json);
    return v && typeof v === 'object' ? (v as Partial<Record<HealthKind, boolean>>) : {};
  } catch {
    return {};
  }
}

/**
 * Share what Health Connect holds with Open Ring: steps, workouts, weight,
 * distance and calories, each joined with the ring's data. Only in the app
 * on the phone, and only in a shell that can (an older one shows nothing).
 * Off until turned on.
 */
export function PhoneStepsCard() {
  const n = phoneShell();
  const read = () => ({ state: n?.phoneSteps?.() ?? 'unavailable', access: parseAccess(n?.healthAccess?.()) });
  const [now, setNow] = useState(read);
  useEffect(() => {
    const changed = () => setNow(read());
    window.addEventListener(NATIVE_EVENT, changed);
    return () => window.removeEventListener(NATIVE_EVENT, changed);
  });
  if (!n?.phoneSteps || !n.setPhoneSteps) return null;
  const on = now.state === 'on';
  const knowsKinds = n.healthAccess != null;
  const missing = HEALTH_KINDS.filter(([k]) => !now.access[k]);
  return (
    <div className="card">
      <h2><span>Health Connect</span></h2>
      {now.state === 'unavailable' ? (
        <p className="sub">Health Connect isn’t on this phone, so nothing can be added from it.</p>
      ) : (
        <>
          <label className="switch">
            <span>Add what Health Connect holds</span>
            <input type="checkbox" role="switch" aria-label="Health Connect" checked={on}
              onChange={(e) => n.setPhoneSteps?.(e.target.checked)} />
          </label>
          {on && knowsKinds && (
            <>
              {HEALTH_KINDS.map(([k, name, why]) => (
                <div className="row" key={k}>
                  <span>{name}<br /><span className="note">{why}</span></span>
                  <span>{now.access[k] ? 'Allowed' : 'Not allowed'}</span>
                </div>
              ))}
              {missing.length > 0 && n.askHealth && (
                <button className="btn ghost" onClick={() => n.askHealth?.()}>Allow the rest</button>
              )}
            </>
          )}
          <p className="sub">
            Read hour by hour when the app opens and after each sync, and kept only on this phone:
            the ring’s data stays the source, and Health Connect’s fills in what the ring can’t say.
            Turning it off forgets everything read from it.
          </p>
        </>
      )}
    </div>
  );
}
