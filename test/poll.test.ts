import { test } from 'node:test';
import assert from 'node:assert/strict';
import { startPolling } from '../src/poll.ts';
import { fakeTimers } from './timers.ts';

test('ticks on the interval and re-arms after each', async () => {
  const t = fakeTimers();
  let ticks = 0;
  const poller = startPolling({
    intervalMs: 1000,
    onTick: async () => { ticks += 1; },
    setTimer: t.setTimer,
    clearTimer: t.clearTimer,
  });
  await t.advance(3500);
  assert.equal(ticks, 3);
  poller.stop();
});

test('a slow tick queues at most one catch-up, never stacks', async () => {
  const t = fakeTimers();
  let started = 0;
  let release: (() => void) | null = null;
  const poller = startPolling({
    intervalMs: 1000,
    onTick: () => {
      started += 1;
      return new Promise<void>((r) => { release = r; });
    },
    setTimer: t.setTimer,
    clearTimer: t.clearTimer,
  });
  // Three intervals pass while the first tick hangs.
  await t.advance(3500);
  assert.equal(started, 1);
  // Finishing it runs exactly one catch-up, not three.
  release!();
  await Promise.resolve();
  await Promise.resolve();
  assert.equal(started, 2);
  release!();
  poller.stop();
});

test('failures back off exponentially and a success resets', async () => {
  const t = fakeTimers();
  const gaps: number[] = [];
  let last = 0;
  let clock = 0;
  let fail = true;
  const setTimer = (fn: () => void, ms: number) => t.setTimer(() => { clock += ms; fn(); }, ms);
  const poller = startPolling({
    intervalMs: 1000,
    maxIntervalMs: 4000,
    onTick: async () => {
      gaps.push(clock - last);
      last = clock;
      if (fail) throw new Error('down');
    },
    setTimer,
    clearTimer: t.clearTimer,
  });
  await t.advance(20_000);
  // 1s, then 2s, 4s, capped at 4s...
  assert.deepEqual(gaps.slice(0, 4), [1000, 2000, 4000, 4000]);
  fail = false;
  await t.advance(10_000);
  const tail = gaps.slice(-2);
  assert.deepEqual(tail, [1000, 1000]);
  poller.stop();
});

test('stop() mid-flight lets no further tick out', async () => {
  const t = fakeTimers();
  let started = 0;
  let release: (() => void) | null = null;
  const poller = startPolling({
    intervalMs: 1000,
    onTick: () => { started += 1; return new Promise<void>((r) => { release = r; }); },
    setTimer: t.setTimer,
    clearTimer: t.clearTimer,
  });
  await t.advance(1000);
  assert.equal(started, 1);
  poller.tickNow(); // queued behind the in-flight tick
  poller.stop();
  release!();
  await Promise.resolve();
  await Promise.resolve();
  assert.equal(started, 1);
  assert.equal(t.pendingCount(), 0);
});

test('tickNow during flight queues one refresh', async () => {
  const t = fakeTimers();
  let started = 0;
  let release: (() => void) | null = null;
  const poller = startPolling({
    intervalMs: 60_000,
    onTick: () => { started += 1; return new Promise<void>((r) => { release = r; }); },
    setTimer: t.setTimer,
    clearTimer: t.clearTimer,
  });
  await t.advance(60_000);
  assert.equal(started, 1);
  poller.tickNow();
  release!();
  await Promise.resolve();
  await Promise.resolve();
  assert.equal(started, 2);
  release!();
  poller.stop();
});
