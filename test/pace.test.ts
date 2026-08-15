import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createPacer } from '../src/pace.ts';
import { fakeTimers } from './timers.ts';
import type { Entry } from '../src/types.ts';

function entry(id: string): Entry {
  return {
    id, feedId: '1', url: null, title: `Post ${id}`, author: null, content: null,
    imageUrl: null, publishedAt: null, insertedAt: '2026-08-15T12:00:00.000Z',
    read: false, starred: false,
  };
}

test('a burst releases oldest first, one per interval, first immediately', async () => {
  const t = fakeTimers();
  const released: string[] = [];
  const pacer = createPacer<number>({
    release: (e) => released.push(e.id),
    ready: () => true,
    hold: () => assert.fail('nothing should be held'),
    setTimer: t.setTimer,
    clearTimer: t.clearTimer,
    intervalMs: 1000,
  });
  // Newest first, the order the merge hands them over in.
  pacer.enqueue([entry('3'), entry('2'), entry('1')]);
  assert.deepEqual(released, ['1']); // the first lands immediately
  await t.advance(1000);
  assert.deepEqual(released, ['1', '2']);
  await t.advance(1000);
  assert.deepEqual(released, ['1', '2', '3']);
  assert.equal(pacer.size(), 0);
});

test('not ready parks the remainder into hold, oldest first', async () => {
  const t = fakeTimers();
  const released: string[] = [];
  let held: string[] = [];
  let atTop = true;
  const pacer = createPacer<number>({
    release: (e) => released.push(e.id),
    ready: () => atTop,
    hold: (rest) => { held = rest.map((e) => e.id); },
    setTimer: t.setTimer,
    clearTimer: t.clearTimer,
    intervalMs: 1000,
  });
  pacer.enqueue([entry('3'), entry('2'), entry('1')]);
  assert.deepEqual(released, ['1']);
  atTop = false; // the reader scrolled down mid-burst
  await t.advance(1000);
  assert.deepEqual(released, ['1']);
  assert.deepEqual(held, ['2', '3']);
  assert.equal(pacer.size(), 0);
});

test('a second batch appends behind the first', async () => {
  const t = fakeTimers();
  const released: string[] = [];
  const pacer = createPacer<number>({
    release: (e) => released.push(e.id),
    ready: () => true,
    hold: () => {},
    setTimer: t.setTimer,
    clearTimer: t.clearTimer,
    intervalMs: 1000,
  });
  pacer.enqueue([entry('2'), entry('1')]);
  pacer.enqueue([entry('4'), entry('3')]);
  await t.advance(3000);
  assert.deepEqual(released, ['1', '2', '3', '4']);
});

test('drain empties the queue and cancels the timer', async () => {
  const t = fakeTimers();
  const released: string[] = [];
  const pacer = createPacer<number>({
    release: (e) => released.push(e.id),
    ready: () => true,
    hold: () => {},
    setTimer: t.setTimer,
    clearTimer: t.clearTimer,
    intervalMs: 1000,
  });
  pacer.enqueue([entry('3'), entry('2'), entry('1')]);
  const rest = pacer.drain();
  assert.deepEqual(rest.map((e) => e.id), ['2', '3']); // oldest first
  assert.equal(t.pendingCount(), 0);
  await t.advance(5000);
  assert.deepEqual(released, ['1']);
});
