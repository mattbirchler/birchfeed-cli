import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createClient, ApiError } from '../src/api.ts';

function fetchStub(handler: (url: string, init: RequestInit) => Response | Promise<Response>): typeof fetch {
  return ((url: string | URL | Request, init?: RequestInit) =>
    Promise.resolve(handler(String(url), init ?? {}))) as typeof fetch;
}

test('requests carry the bearer token and parse JSON', async () => {
  let seenUrl = '';
  let seenAuth = '';
  const client = createClient('https://example.test', 'bf_x', fetchStub((url, init) => {
    seenUrl = url;
    seenAuth = (init.headers as Record<string, string>)['authorization'];
    return Response.json({ items: [], nextCursor: null });
  }));
  const page = await client.entries({ limit: 50, after: '9', folderId: '3' });
  assert.equal(seenUrl, 'https://example.test/v1/entries?limit=50&after=9&folder_id=3');
  assert.equal(seenAuth, 'Bearer bf_x');
  assert.deepEqual(page, { items: [], nextCursor: null });
});

test('new-count unwraps the count', async () => {
  const client = createClient('https://example.test', 'bf_x', fetchStub((url) => {
    assert.ok(url.endsWith('/v1/entries/new-count?since=42'));
    return Response.json({ count: 7 });
  }));
  assert.equal(await client.newCount('42'), 7);
});

test('the Quick Reads status endpoint round-trips', async () => {
  const client = createClient('https://example.test', 'bf_x', fetchStub((url) => {
    assert.ok(url.endsWith('/v1/integrations/quickreads'));
    return Response.json({ available: true, connected: true, account: 'matt@example.test' });
  }));
  const status = await client.quickReadsStatus();
  assert.equal(status.connected, true);
  assert.equal(status.account, 'matt@example.test');
});

test('a 401 is an unauthorized ApiError', async () => {
  const client = createClient('https://example.test', 'bf_x', fetchStub(() =>
    Response.json({ error: 'unauthorized' }, { status: 401 })));
  await assert.rejects(client.entries({}), (err: unknown) =>
    err instanceof ApiError && err.kind === 'unauthorized');
});

test('a 429 is rate_limited', async () => {
  const client = createClient('https://example.test', 'bf_x', fetchStub(() =>
    new Response('slow down', { status: 429 })));
  await assert.rejects(client.entries({}), (err: unknown) =>
    err instanceof ApiError && err.kind === 'rate_limited');
});

test('the server error code rides along for callers that own the English', async () => {
  const client = createClient('https://example.test', 'bf_x', fetchStub(() =>
    Response.json({ error: 'not_connected' }, { status: 400 })));
  await assert.rejects(client.saveToQuickReads('1'), (err: unknown) =>
    err instanceof ApiError && err.kind === 'server' && err.code === 'not_connected');
});

test('a dead connection is a network error, not a crash', async () => {
  const client = createClient('https://example.test', 'bf_x', (() =>
    Promise.reject(new TypeError('fetch failed'))) as typeof fetch);
  await assert.rejects(client.entries({}), (err: unknown) =>
    err instanceof ApiError && err.kind === 'network');
});
