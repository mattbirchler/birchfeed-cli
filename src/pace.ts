// Arrivals are released one at a time rather than all at once, ported from the
// web client's stream-pace.ts (BIR-411).
//
// A poll can answer with a dozen articles at once, and inserting a dozen rows
// in the same frame is not a stream arriving, it is a screen changing shape.
// Held here and let out one per second, the same dozen reads as a dozen
// separate events, which is the whole reason to leave the window open.
//
// No terminal and no timers of its own: both are injected, so the ordering and
// the cadence can be tested without waiting in real seconds.
import type { Entry } from './types.ts';

// The gap between two released arrivals. One second is long enough to notice a
// headline land and short enough that a burst still feels like it is moving.
export const ARRIVAL_MS = 1000;

export interface PacerEnv<T = unknown> {
  // Hand one arrival to the view. Called at most once per interval.
  release: (e: Entry) => void;
  // Asked before every release. False parks the queue: whatever is left is
  // handed to `hold` and the pacer empties. The stream answers this with "is
  // the reader still at the top", because a row inserted above someone who has
  // scrolled down moves the thing they are reading.
  ready: () => boolean;
  // The remainder, oldest first, when `ready` said no.
  hold: (remaining: Entry[]) => void;
  setTimer: (fn: () => void, ms: number) => T;
  clearTimer: (t: T) => void;
  intervalMs?: number;
}

export interface Pacer {
  // Queue one poll's arrivals. Takes them newest first, the order the merge
  // hands them over in.
  enqueue: (arrivals: Entry[]) => void;
  // How many are still waiting.
  size: () => number;
  // Empty the queue and give back what was in it, oldest first. For the two
  // moments the queue stops being true: the list was rebuilt around a gap, and
  // the reader pressed the catch-up key.
  drain: () => Entry[];
}

export function createPacer<T>(env: PacerEnv<T>): Pacer {
  const intervalMs = env.intervalMs ?? ARRIVAL_MS;
  // Oldest first. Each release prepends a row, so letting the oldest out first
  // is what leaves the newest on top. Later polls only ever fetch above what
  // is already held, so appending a batch keeps the whole queue in that order.
  let queue: Entry[] = [];
  let timer: T | null = null;

  function pump(): void {
    if (queue.length === 0) { timer = null; return; }
    if (!env.ready()) {
      const rest = queue;
      queue = [];
      timer = null;
      env.hold(rest);
      return;
    }
    env.release(queue.shift()!);
    // Set even when that was the last one: the interval is a floor on the gap
    // between two arrivals, so something landing 200ms from now still waits
    // out the rest of this second rather than appearing right behind its
    // predecessor.
    timer = env.setTimer(pump, intervalMs);
  }

  return {
    enqueue(arrivals) {
      if (arrivals.length === 0) return;
      for (let i = arrivals.length - 1; i >= 0; i--) queue.push(arrivals[i]!);
      // Nothing pending means nothing has gone out in the last interval, so
      // the first of a burst lands immediately. Waiting a second before the
      // first row of a quiet stream would read as the poll being slow.
      if (timer === null) pump();
    },
    size: () => queue.length,
    drain() {
      const rest = queue;
      queue = [];
      if (timer !== null) { env.clearTimer(timer); timer = null; }
      return rest;
    },
  };
}
