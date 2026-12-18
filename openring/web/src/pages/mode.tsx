import { native } from '../native.ts';

/**
 * Where the app runs, and the one-tap switch. Only in an app that can
 * switch (a desktop browser, or an older app, shows nothing). Switching
 * moves no data: the phone's ring and database stay on the phone, the
 * server's on the server.
 */
export function ModeCard() {
  const n = native();
  if (!n?.appMode || !n.switchMode) return null;
  const server = n.appMode() === 'server';
  return (
    <div className="card">
      <h2><span>Runs on</span></h2>
      <div className="row"><span>Pages from</span><span>{server ? 'A server' : 'This phone'}</span></div>
      <p className="sub">
        {server
          ? 'This phone shows a server’s pages; the ring syncs to that server. The phone’s own data, if any, is kept for when you switch back.'
          : 'The ring syncs to this phone. Or show the pages of a computer running openring serve instead; nothing here is lost.'}
      </p>
      <button className="btn ghost" onClick={() => n.switchMode?.()}>
        {server ? 'Use this phone' : 'Use a server'}
      </button>
    </div>
  );
}
