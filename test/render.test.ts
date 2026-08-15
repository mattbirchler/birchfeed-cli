import { test } from 'node:test';
import assert from 'node:assert/strict';
import { buildBody, renderFrame, lineIndexOfEntry, type ViewState } from '../src/render.ts';
import type { Entry } from '../src/types.ts';

// NO_COLOR strips the escape codes so assertions read as text. render's color
// helpers all check it live, and the CLI honors it anyway.
process.env['NO_COLOR'] = '1';

const NOW = new Date('2026-08-15T12:00:00Z');

function entry(id: string, insertedAt: string, title = `Post ${id}`): Entry {
  return {
    id, feedId: '1', url: `https://example.com/${id}`, title, author: null, content: null,
    imageUrl: null, publishedAt: '2026-08-15T11:00:00.000Z', insertedAt, read: false, starred: false,
  };
}

function view(items: Entry[], over: Partial<ViewState> = {}): ViewState {
  return {
    items,
    feedTitles: new Map([['1', 'Example Feed']]),
    selected: 0,
    scroll: 0,
    pendingCount: 0,
    status: 'live',
    lastOkAt: NOW,
    folderScoped: false,
    hasFeeds: true,
    loading: false,
    savedIds: new Set(),
    notice: null,
    ...over,
  };
}

test('the body interleaves headings with rows, one heading per run', () => {
  const items = [
    entry('3', '2026-08-15T11:58:00Z'),
    entry('2', '2026-08-15T11:57:00Z'),
    entry('1', '2026-08-15T10:00:00Z'),
  ];
  const body = buildBody(view(items), NOW, 60);
  const texts = body.map((l) => l.text);
  assert.ok(texts[0]!.includes('Just now'));
  assert.equal(body[0]!.entryIndex, null);
  assert.equal(body[1]!.entryIndex, 0);
  assert.equal(body[2]!.entryIndex, 1);
  assert.ok(texts[3]!.includes('An hour ago'));
  assert.equal(body[4]!.entryIndex, 2);
});

test('rows carry title, feed and age; saved rows get a seal', () => {
  const items = [entry('1', '2026-08-15T11:58:00Z', 'A Headline')];
  const body = buildBody(view(items, { selected: -1, savedIds: new Set(['1']) }), NOW, 60);
  const row = body[1]!.text;
  assert.ok(row.includes('✓ A Headline'));
  assert.ok(row.includes('Example Feed · 1h'));
});

test('a frame is exactly as tall as the terminal', () => {
  const items = [entry('1', '2026-08-15T11:58:00Z')];
  const frame = renderFrame(view(items), NOW, 80, 24);
  assert.equal(frame.length, 24);
  assert.ok(frame[0]!.includes('BIRCHFEED'));
  assert.ok(frame[0]!.includes('Updated just now'));
  assert.ok(frame[23]!.includes('q quit'));
});

test('the pending pill and non-live statuses surface in the header', () => {
  const items = [entry('1', '2026-08-15T11:58:00Z')];
  const withPill = renderFrame(view(items, { pendingCount: 3 }), NOW, 100, 24);
  assert.ok(withPill[0]!.includes('3 new articles'));
  const offline = renderFrame(view(items, { status: 'offline' }), NOW, 80, 24);
  assert.ok(offline[0]!.includes('Offline'));
});

test('empty states tell the three situations apart', () => {
  const noFeeds = renderFrame(view([], { hasFeeds: false, selected: -1 }), NOW, 80, 24);
  assert.ok(noFeeds.some((l) => l.includes('No feeds yet')));
  const emptyFolder = renderFrame(view([], { folderScoped: true, selected: -1 }), NOW, 80, 24);
  assert.ok(emptyFolder.some((l) => l.includes('Nothing in this folder yet')));
  const quiet = renderFrame(view([], { selected: -1 }), NOW, 80, 24);
  assert.ok(quiet.some((l) => l.includes('Nothing yet')));
});

test('a notice replaces the hints until it clears', () => {
  const items = [entry('1', '2026-08-15T11:58:00Z')];
  const frame = renderFrame(view(items, { notice: 'Link copied' }), NOW, 80, 24);
  assert.ok(frame[23]!.includes('Link copied'));
  assert.ok(!frame[23]!.includes('q quit'));
});

test('lineIndexOfEntry finds the row under its heading', () => {
  const items = [
    entry('2', '2026-08-15T11:58:00Z'),
    entry('1', '2026-08-15T10:00:00Z'),
  ];
  const body = buildBody(view(items), NOW, 60);
  assert.equal(lineIndexOfEntry(body, 0), 1);
  assert.equal(lineIndexOfEntry(body, 1), 3);
});
