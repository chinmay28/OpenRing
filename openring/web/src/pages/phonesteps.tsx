import { useEffect, useState } from 'react';
import { NATIVE_EVENT, phoneShell } from '../native.ts';

/**
 * Share the phone's own step count (Health Connect) with Activity, where it
 * is one of the estimates each hour averages. Only in the app on the phone,
 * and only in a shell that can (an older one shows nothing). Off until
 * turned on.
 */
export function PhoneStepsCard() {
  const n = phoneShell();
  const read = () => n?.phoneSteps?.() ?? 'unavailable';
  const [state, setState] = useState(read);
  useEffect(() => {
    const changed = () => setState(read());
    window.addEventListener(NATIVE_EVENT, changed);
    return () => window.removeEventListener(NATIVE_EVENT, changed);
  });
  if (!n?.phoneSteps || !n.setPhoneSteps) return null;
  const on = state === 'on';
  return (
    <div className="card">
      <h2><span>Phone steps</span></h2>
      {state === 'unavailable' ? (
        <p className="sub">Health Connect isn’t on this phone, so its step count can’t be added.</p>
      ) : (
        <>
          <label className="switch">
            <span>Add the phone’s count from Health Connect</span>
            <input type="checkbox" role="switch" aria-label="Phone steps" checked={on}
              onChange={(e) => n.setPhoneSteps?.(e.target.checked)} />
          </label>
          <p className="sub">
            Steps are estimates: each hour averages the ring’s two with the phone’s own count, for the
            hours you carried it. Read hour by hour after each sync, and kept only on this phone;
            turning it off forgets them.
          </p>
        </>
      )}
    </div>
  );
}
