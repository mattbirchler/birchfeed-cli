// A hand-cranked scheduler so poll and pace tests run without real waiting.
export interface FakeTimers {
  setTimer: (fn: () => void, ms: number) => number;
  clearTimer: (h: number) => void;
  // Run every timer due within the next `ms` of fake time, in order.
  advance: (ms: number) => Promise<void>;
  pendingCount: () => number;
}

export function fakeTimers(): FakeTimers {
  let now = 0;
  let nextId = 1;
  const timers = new Map<number, { at: number; fn: () => void }>();
  return {
    setTimer(fn, ms) {
      const id = nextId++;
      timers.set(id, { at: now + ms, fn });
      return id;
    },
    clearTimer(h) {
      timers.delete(h);
    },
    async advance(ms) {
      const end = now + ms;
      for (;;) {
        let dueId: number | null = null;
        let dueAt = Infinity;
        for (const [id, t] of timers) if (t.at <= end && t.at < dueAt) { dueAt = t.at; dueId = id; }
        if (dueId === null) break;
        const t = timers.get(dueId)!;
        timers.delete(dueId);
        now = t.at;
        t.fn();
        // Let promise chains started by the timer settle before the next one.
        await Promise.resolve();
        await Promise.resolve();
      }
      now = end;
    },
    pendingCount: () => timers.size,
  };
}
