import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mergeStream, newestId, statusFor, bucketFor, freshness, pendingLabel, STREAM_PAGE, STREAM_CAP } from '../src/model.ts';
import type { Entry } from '../src/types.ts';

function entry(id: string): Entry {
  return {
    id, feedId: '1', url: `https://example.com/${id}`, title: `Post ${id}`, author: null,
    content: null, imageUrl: null, publishedAt: null, insertedAt: '2026-08-15T12:00:00.000Z',
    read: false, starred: false,
  };
}

const ids = (items: Entry[]) => items.map((e) => e.id);

test('newestId compares as numbers, not strings', () => {
  assert.equal(newestId([entry('9'), entry('10'), entry('2')]), '10');
  assert.equal(newestId([]), null);
});

test('a small batch splices on top, newest first', () => {
  const held = [entry('5'), entry('4')];
  const result = mergeStream(held, [entry('6'), entry('7')]);
  assert.deepEqual(ids(result.items), ['7', '6', '5', '4']);
  assert.deepEqual(ids(result.added), ['7', '6']);
  assert.equal(result.rebuilt, false);
});

test('already-held entries are not re-added', () => {
  const held = [entry('5')];
  const result = mergeStream(held, [entry('5')]);
  assert.deepEqual(ids(result.items), ['5']);
  assert.deepEqual(result.added, []);
});

test('a full page rebuilds instead of leaving a gap', () => {
  const held = [entry('1')];
  const fetched = Array.from({ length: STREAM_PAGE }, (_, i) => entry(String(100 + i)));
  const result = mergeStream(held, fetched);
  assert.equal(result.rebuilt, true);
  assert.deepEqual(result.added, []);
  assert.equal(result.items[0]!.id, String(100 + STREAM_PAGE - 1));
  // The old rows are gone: they may be separated from the page by a hole
  // nothing could ever fill.
  assert.ok(!ids(result.items).includes('1'));
});

test('the list stays capped', () => {
  const held = Array.from({ length: STREAM_CAP }, (_, i) => entry(String(1000 - i)));
  const result = mergeStream(held, [entry('2000')]);
  assert.equal(result.items.length, STREAM_CAP);
  assert.equal(result.items[0]!.id, '2000');
});

test('status: one failure is a blip, three is an outage', () => {
  assert.equal(statusFor(0), 'live');
  assert.equal(statusFor(1), 'reconnecting');
  assert.equal(statusFor(2), 'reconnecting');
  assert.equal(statusFor(3), 'offline');
});

test('buckets descend and clock skew stays out of Older', () => {
  const now = new Date('2026-08-15T12:00:00Z');
  assert.equal(bucketFor(new Date('2026-08-15T11:59:00Z'), now).key, 'now');
  assert.equal(bucketFor(new Date('2026-08-15T11:40:00Z'), now).key, '15m');
  assert.equal(bucketFor(new Date('2026-08-15T09:30:00Z'), now).key, '1h');
  assert.equal(bucketFor(new Date('2026-08-12T12:00:00Z'), now).key, 'older');
  // A few seconds in the future (server clock ahead) is "Just now", not "Older".
  assert.equal(bucketFor(new Date('2026-08-15T12:00:05Z'), now).key, 'now');
});

test('freshness reads as a sentence at every age', () => {
  const now = new Date('2026-08-15T12:00:00Z');
  assert.equal(freshness(null, now), 'Connecting');
  assert.equal(freshness(new Date('2026-08-15T11:59:40Z'), now), 'Updated just now');
  assert.equal(freshness(new Date('2026-08-15T11:45:00Z'), now), 'Updated 15m ago');
  assert.equal(freshness(new Date('2026-08-15T09:00:00Z'), now), 'Updated 3h ago');
  assert.equal(freshness(new Date('2026-08-10T12:00:00Z'), now), 'Updated a while ago');
});

test('the pill counts in English', () => {
  assert.equal(pendingLabel(1), '1 new article');
  assert.equal(pendingLabel(4), '4 new articles');
});
