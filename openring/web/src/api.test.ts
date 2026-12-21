import { describe, expect, it } from 'vitest';
import { ApiError, httpApi } from './api.ts';

function fakeFetch(status: number, body: unknown) {
  const calls: [string, string | undefined][] = [];
  const f = async (url: string, init?: RequestInit) => {
    calls.push([url, init?.method]);
    return new Response(body === null ? '' : JSON.stringify(body), { status });
  };
  return { f, calls };
}

describe('httpApi', () => {
  it('calls the engine’s paths', async () => {
    const { f, calls } = fakeFetch(200, { nights: [] });
    const api = httpApi(f);
    await api.nights();
    await api.night(1764630000);
    await api.startSync();
    await api.ring();
    await api.health();
    expect(calls).toEqual([
      ['/api/nights', 'GET'],
      ['/api/nights/1764630000', 'GET'],
      ['/api/ring/sync', 'POST'],
      ['/api/ring', 'GET'],
      ['/api/health', 'GET'],
    ]);
  });
  it('sends an export back as the file itself', async () => {
    const sent: [string, string | undefined, unknown, unknown][] = [];
    const api = httpApi(async (url, init) => {
      sent.push([url, init?.method, init?.body, (init?.headers as Record<string, string> | undefined)?.['Content-Type']]);
      return new Response('{"added":3,"events":5}', { status: 200 });
    });
    const file = new Blob(['SQLite format 3']);
    expect(await api.importData(file)).toEqual({ added: 3, events: 5 });
    expect(sent).toEqual([['/api/data/import', 'POST', file, 'application/octet-stream']]);
  });
  it('sends HomeAPI settings as JSON', async () => {
    const sent: [string, string | undefined, unknown, unknown][] = [];
    const api = httpApi(async (url, init) => {
      sent.push([url, init?.method, init?.body, (init?.headers as Record<string, string> | undefined)?.['Content-Type']]);
      return new Response(init?.method === 'DELETE' ? null : '{"version":"v1"}', { status: init?.method === 'DELETE' ? 204 : 200 });
    });
    await api.setHomeapi({ url: 'http://nas:9999', backup_key: true });
    await api.pushHomeapi();
    await api.clearHomeapi();
    expect(sent).toEqual([
      ['/api/homeapi', 'PUT', '{"url":"http://nas:9999","backup_key":true}', 'application/json'],
      ['/api/homeapi/push', 'POST', undefined, undefined],
      ['/api/homeapi', 'DELETE', undefined, undefined],
    ]);
  });

  it('turns {"error"} bodies into ApiErrors', async () => {
    const api = httpApi(fakeFetch(404, { error: 'no such night' }).f);
    await expect(api.night(1)).rejects.toEqual(new ApiError(404, 'no such night'));
    const bare = httpApi(fakeFetch(500, null).f);
    await expect(bare.ring()).rejects.toThrow('500');
  });
  it('reads live events and closes the source', () => {
    const handlers = new Map<string, (e: Event) => void>();
    let closed = false;
    let url = '';
    const api = httpApi(fakeFetch(200, null).f, (u) => {
      url = u;
      return {
        addEventListener: (name: string, h: (e: Event) => void) => handlers.set(name, h),
        close: () => { closed = true; },
      } as unknown as EventSource;
    });
    const seen: unknown[] = [];
    const stop = api.live({ status: (s) => seen.push(s), beat: (b) => seen.push(b) });
    expect(url).toBe('/api/live/hr');
    handlers.get('status')!(new MessageEvent('status', { data: '{"state":"streaming","message":null}' }));
    handlers.get('beat')!(new MessageEvent('beat', { data: '{"bpm":81,"ibi_ms":733,"unix_ms":1}' }));
    expect(seen).toEqual([{ state: 'streaming', message: null }, { bpm: 81, ibi_ms: 733, unix_ms: 1 }]);
    stop();
    expect(closed).toBe(true);
  });
});
