import { createContext, useCallback, useContext, useEffect, useState, type ReactNode } from 'react';
import { NavLink, Route, Routes, useLocation } from 'react-router-dom';
import type { Api } from './api.ts';
import { native } from './native.ts';
import { NightPage } from './pages/night.tsx';
import { TrendsPage } from './pages/trends.tsx';
import { StressPage } from './pages/stress.tsx';
import { ActivityPage } from './pages/activity.tsx';
import { LivePage } from './pages/live.tsx';
import { RingPage } from './pages/ring.tsx';
import { EventsPage } from './pages/events.tsx';
import { AdvancedPage } from './pages/advanced.tsx';
import { SettingsPage } from './pages/settings.tsx';

const ApiContext = createContext<Api | null>(null);

export function useApi(): Api {
  const api = useContext(ApiContext);
  if (!api) throw new Error('useApi outside <App>');
  return api;
}

export type Loaded<T> =
  | { state: 'loading' }
  | { state: 'error'; message: string }
  | { state: 'ready'; data: T };

/** Load once per change of `key`; `reload` loads again. */
export function useLoad<T>(load: () => Promise<T>, key: unknown[]): [Loaded<T>, () => void] {
  const [result, setResult] = useState<Loaded<T>>({ state: 'loading' });
  const [tick, setTick] = useState(0);
  useEffect(() => {
    let live = true;
    load().then(
      (data) => live && setResult({ state: 'ready', data }),
      (e: unknown) => live && setResult({ state: 'error', message: e instanceof Error ? e.message : String(e) }),
    );
    return () => { live = false; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [...key, tick]);
  return [result, useCallback(() => setTick((t) => t + 1), [])];
}

/** What a page shows while loading or after a failure. */
export function Pending(props: { loaded: Loaded<unknown> }) {
  if (props.loaded.state === 'loading') return <p className="sub" role="status">Loading…</p>;
  if (props.loaded.state === 'error') return <p className="error" role="alert">{props.loaded.message}</p>;
  return null;
}

const ICONS: Record<string, ReactNode> = {
  night: <path d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z" />,
  activity: <><circle cx="14" cy="4.5" r="1.8" /><path d="M7 21l3.5-6.5 3 2.5v4.5M9 10.5l3-2.5 3 3 3.5 1M10.5 14.5L12 8" /></>,
  trends: <><path d="M3 17l5-5 4 3 8-8" /><path d="M15 7h5v5" /></>,
  stress: <><path d="M12 21s-7-4.5-7-10a4 4 0 0 1 7-2.6A4 4 0 0 1 19 11c0 5.5-7 10-7 10z" /><path d="M8 12h2.5l1.5-3 1.5 5 1-2H16" /></>,
  live: <path d="M3 12h4l2-5 4 10 2-5h6" />,
  ring: <><circle cx="12" cy="12" r="7" /><circle cx="12" cy="12" r="3.5" /></>,
  settings: <><circle cx="12" cy="12" r="3" /><path d="M12 2v3M12 19v3M4.2 4.2l2.1 2.1M17.7 17.7l2.1 2.1M2 12h3M19 12h3M4.2 19.8l2.1-2.1M17.7 6.3l2.1-2.1" /></>,
};

const TABS: [path: string, key: string, label: string][] = [
  ['/', 'night', 'Night'],
  ['/activity', 'activity', 'Activity'],
  ['/stress', 'stress', 'Stress'],
  ['/trends', 'trends', 'Trends'],
  ['/live', 'live', 'Live'],
  ['/ring', 'ring', 'Ring'],
  ['/settings', 'settings', 'Settings'],
];

export function Page(props: { title: string; children: ReactNode }) {
  return (
    <>
      <header className="top">
        <img className="mark" src="/icon-192.png" alt="" />
        <h1>{props.title}</h1>
        <button className="dev" onClick={() => native()?.flashBadge()} aria-label="Developer badge">
          <img src="/dev-badge.png" alt="" />
        </button>
      </header>
      <main className="body">{props.children}</main>
    </>
  );
}

function Nav() {
  const { pathname } = useLocation();
  return (
    <nav className="nav">
      {TABS.map(([to, key, label]) => (
        <NavLink key={key} to={to} end={to === '/'}
          className={({ isActive }) => (isActive || (key === 'night' && pathname.startsWith('/night/')) ? 'on' : '')}>
          <svg viewBox="0 0 24 24" aria-hidden="true">{ICONS[key]}</svg>
          {label}
        </NavLink>
      ))}
    </nav>
  );
}

export function App(props: { api: Api }) {
  return (
    <ApiContext.Provider value={props.api}>
      <div className="app">
        <Routes>
          <Route path="/" element={<NightPage />} />
          <Route path="/night/:id" element={<NightPage />} />
          <Route path="/activity" element={<ActivityPage />} />
          <Route path="/stress" element={<StressPage />} />
          <Route path="/trends" element={<TrendsPage />} />
          <Route path="/live" element={<LivePage />} />
          <Route path="/ring" element={<RingPage />} />
          <Route path="/ring/events" element={<EventsPage />} />
          <Route path="/ring/advanced" element={<AdvancedPage />} />
          <Route path="/settings" element={<SettingsPage />} />
          <Route path="*" element={<Page title="Not found"><p className="sub">Nothing here.</p></Page>} />
        </Routes>
        <Nav />
      </div>
    </ApiContext.Provider>
  );
}
