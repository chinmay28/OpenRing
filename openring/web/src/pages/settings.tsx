import { useState } from 'react';
import { API_LEVEL } from '../api.ts';
import { Page, Pending, useApi, useLoad } from '../app.tsx';
import { DataCard } from './data.tsx';
import { HomeApiCard } from './homeapi.tsx';
import { ModeCard } from './mode.tsx';
import { OuraCard } from './oura.tsx';
import { PhoneStepsCard } from './phonesteps.tsx';
import { setTempUnit, tempUnit, type TempUnit } from '../units.ts';

/** Where the source is: AGPL §13 asks a network service to offer it. */
export const SOURCE_URL = 'https://github.com/chinmay28/OpenRing';
/** Written by the build (`licenses notices`), served beside the pages. */
export const NOTICES_URL = '/third-party-notices.txt';
export const UPSTREAM_URL = 'https://github.com/Th0rgal/open_oura';

export function SettingsPage() {
  const api = useApi();
  const [health] = useLoad(() => api.health(), []);
  return (
    <Page title="Settings">
      <div className="card">
        <h2><span>About</span></h2>
        {health.state !== 'ready' ? <Pending loaded={health} /> : (
          <>
            <div className="row"><span>Version</span><span className="mono">{health.data.version}</span></div>
            <div className="row"><span>open_oura</span><span className="mono">{health.data.upstream_rev}</span></div>
            <div className="row"><span>API level</span><span className="mono">{health.data.api_level}</span></div>
            {health.data.api_level < API_LEVEL && (
              <p className="error" role="alert">
                This engine is older than this page expects (API level {API_LEVEL}). Update the app.
              </p>
            )}
          </>
        )}
      </div>
      <UnitsCard />
      <PhoneStepsCard />
      <ModeCard />
      <HomeApiCard />
      <div className="card">
        <h2><span>Licence</span></h2>
        <p className="sub">
          Open Ring is free software under the GNU AGPL-3.0. It is built on{' '}
          <a href={UPSTREAM_URL}>open_oura</a>, whose code is MIT-licensed.
          Not affiliated with or endorsed by Oura.
        </p>
        <p className="sub">
          <a href={SOURCE_URL}>Source code</a> · <a href={NOTICES_URL}>Third-party notices</a>
        </p>
      </div>
      <DataCard />
      <OuraCard />
    </Page>
  );
}

function UnitsCard() {
  const [unit, setUnit] = useState<TempUnit>(tempUnit());
  const pick = (u: TempUnit) => { setTempUnit(u); setUnit(u); };
  return (
    <div className="card">
      <h2><span>Units</span></h2>
      <div className="row">
        <span>Temperature</span>
        <span className="seg two" role="tablist" aria-label="Temperature unit">
          {(['C', 'F'] as const).map((u) => (
            <button key={u} role="tab" aria-selected={unit === u} className={unit === u ? 'on' : ''}
              onClick={() => pick(u)}>°{u}</button>
          ))}
        </span>
      </div>
    </div>
  );
}
