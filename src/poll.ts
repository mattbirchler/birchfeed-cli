// A polite background poll, ported from the Birchfeed web client's poll.ts.
// Three behaviors matter, and each is here because the naive version of this
// feature gets it wrong:
//
//   - a suspended terminal must not keep asking (a laptop lid closing mid-tick
//     should not wake up to a retry storm)
//   - a slow response must not stack up behind itself
//   - a server outage must not turn the stream into a hammer
//
// The timer functions are injectable so this is testable without real waiting.

export interface Poller {
  stop(): void;
  tickNow(): void;
}

export interface PollOptions {
  intervalMs: number;
  maxIntervalMs?: number;
  onTick: () => Promise<void>;
  setTimer?: (fn: () => void, ms: number) => number;
  clearTimer?: (h: number) => void;
  // The web client skips ticks while the tab is hidden. A terminal has no
  // hidden state worth honoring (a background tmux pane is still being
  // glanced at), so the default is "never hidden"; the hook stays for tests.
  isHidden?: () => boolean;
}

export function startPolling(opts: PollOptions): Poller {
  const setTimer = opts.setTimer ?? ((fn, ms) => setTimeout(fn, ms) as unknown as number);
  const clearTimer = opts.clearTimer ?? ((h) => clearTimeout(h));
  const isHidden = opts.isHidden ?? (() => false);
  const maxMs = opts.maxIntervalMs ?? 10 * 60 * 1000;

  let current = opts.intervalMs;
  let handle: number | null = null;
  let inFlight = false;
  let stopped = false;
  // A timer fired (or tickNow() was called) while a tick was already running.
  // Recorded rather than queued: at most one catch-up tick runs once the busy
  // one finishes, so a slow response cannot stack up behind itself.
  let missed = false;

  const arm = () => {
    if (stopped) return;
    if (handle !== null) clearTimer(handle);
    handle = setTimer(run, current);
  };

  const run = () => {
    handle = null;
    // Always keep a check scheduled first: a tick still in flight hasn't
    // reached its own re-arm yet, so without this a busy period would leave
    // nothing scheduled at all. tick()'s finally corrects this once the
    // outcome (and any backoff) is known.
    arm();
    if (isHidden()) return;
    if (inFlight) { missed = true; return; }
    void tick();
  };

  const tick = async () => {
    inFlight = true;
    try {
      await opts.onTick();
      current = opts.intervalMs; // a success clears any accumulated backoff
    } catch {
      current = Math.min(current * 2, maxMs);
    } finally {
      inFlight = false;
      // Something asked for a tick while this one was running: honor it right
      // away rather than waiting out whatever is left of the interval. Guarded
      // by !stopped so a stop() called mid-flight cannot cause one more
      // request to go out after the caller asked us to stop.
      if (missed && !stopped) { missed = false; void tick(); }
      else arm();
    }
  };

  arm();

  return {
    stop() {
      stopped = true;
      if (handle !== null) { clearTimer(handle); handle = null; }
    },
    tickNow() {
      if (stopped) return;
      // A tick from before a suspend may still be hanging when the user asks
      // for a refresh; that is precisely when a fresh one is most wanted, so
      // queue it rather than dropping it.
      if (inFlight) { missed = true; return; }
      // Keep a check scheduled for the duration of this tick too: onTick has
      // its own timeout, but a hung timer chain must never be the reason the
      // stream goes quiet.
      arm();
      void tick();
    },
  };
}
