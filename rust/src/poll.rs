//! A polite background poll, ported from the Birchfeed web client's poll.ts.
//! Three behaviors matter, and each is here because the naive version gets it
//! wrong:
//!
//!   - a slow response must not stack up behind itself
//!   - a server outage must not turn the stream into a hammer
//!   - a stop must let no further request out
//!
//! The TypeScript version owned its own timers. Here it is a state machine
//! driven by a millisecond clock the caller passes in: the live loop feeds it
//! real time, the tests feed it fake time. Methods that return `true` mean
//! "start a tick now"; the caller reports the outcome with `on_done`.

pub const DEFAULT_MAX_INTERVAL_MS: u64 = 10 * 60 * 1000;

#[derive(Debug)]
pub struct Poller {
    interval_ms: u64,
    max_interval_ms: u64,
    current_ms: u64,
    next_at: Option<u64>,
    in_flight: bool,
    /// A timer fired (or `tick_now` was called) while a tick was running.
    /// Recorded rather than queued: at most one catch-up tick runs once the
    /// busy one finishes, so a slow response cannot stack up behind itself.
    missed: bool,
    stopped: bool,
}

impl Poller {
    pub fn new(interval_ms: u64, max_interval_ms: u64, now: u64) -> Poller {
        let mut p = Poller {
            interval_ms,
            max_interval_ms,
            current_ms: interval_ms,
            next_at: None,
            in_flight: false,
            missed: false,
            stopped: false,
        };
        p.arm(now);
        p
    }

    fn arm(&mut self, now: u64) {
        if !self.stopped {
            self.next_at = Some(now + self.current_ms);
        }
    }

    /// When the timer is next due, for the caller's event loop.
    pub fn deadline(&self) -> Option<u64> {
        self.next_at
    }

    /// Call when `now` has reached the deadline.
    pub fn on_timer(&mut self, now: u64) -> bool {
        if self.next_at.is_none_or(|at| at > now) {
            return false;
        }
        // Always keep a check scheduled first: a tick still in flight has not
        // reached its own re-arm, so without this a busy period would leave
        // nothing scheduled at all. `on_done` corrects it once the outcome
        // (and any backoff) is known.
        self.next_at = None;
        self.arm(now);
        if self.in_flight {
            self.missed = true;
            return false;
        }
        self.in_flight = true;
        true
    }

    /// The refresh key. A tick from before a suspend may still be hanging when
    /// the user asks; that is precisely when a fresh one is most wanted, so it
    /// is queued rather than dropped.
    pub fn tick_now(&mut self, now: u64) -> bool {
        if self.stopped {
            return false;
        }
        if self.in_flight {
            self.missed = true;
            return false;
        }
        self.arm(now);
        self.in_flight = true;
        true
    }

    /// Report how the tick went. A success clears any accumulated backoff; a
    /// failure doubles the interval up to the cap.
    pub fn on_done(&mut self, ok: bool, now: u64) -> bool {
        self.in_flight = false;
        self.current_ms = if ok { self.interval_ms } else { (self.current_ms * 2).min(self.max_interval_ms) };
        // Something asked for a tick while this one ran: honor it right away.
        // Guarded so a stop() called mid-flight lets nothing else out.
        if self.missed && !self.stopped {
            self.missed = false;
            self.in_flight = true;
            return true;
        }
        self.arm(now);
        false
    }

    pub fn stop(&mut self) {
        self.stopped = true;
        self.next_at = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run the poller forward to `until`. `outcome` is asked at each tick
    /// start: Some(ok) finishes it immediately, None leaves it hanging.
    fn advance(p: &mut Poller, until: u64, mut outcome: impl FnMut(u64) -> Option<bool>) {
        while let Some(at) = p.deadline().filter(|&at| at <= until) {
            let mut start = p.on_timer(at);
            while start {
                start = match outcome(at) {
                    Some(ok) => p.on_done(ok, at),
                    None => false,
                };
            }
        }
    }

    #[test]
    fn ticks_on_the_interval() {
        let mut p = Poller::new(1000, DEFAULT_MAX_INTERVAL_MS, 0);
        let mut ticks = 0;
        advance(&mut p, 3500, |_| {
            ticks += 1;
            Some(true)
        });
        assert_eq!(ticks, 3);
    }

    #[test]
    fn a_slow_tick_queues_one_catch_up() {
        let mut p = Poller::new(1000, DEFAULT_MAX_INTERVAL_MS, 0);
        let mut started = 0;
        advance(&mut p, 3500, |_| {
            started += 1;
            None
        });
        assert_eq!(started, 1, "three intervals pass while the first tick hangs");
        assert!(p.on_done(true, 3500), "finishing it runs exactly one catch-up");
        assert!(!p.on_done(true, 3500), "and only one");
    }

    #[test]
    fn failures_back_off_and_success_resets() {
        let mut p = Poller::new(1000, 4000, 0);
        let mut starts = Vec::new();
        advance(&mut p, 20_000, |t| {
            starts.push(t);
            Some(false)
        });
        let gaps: Vec<u64> = std::iter::once(starts[0]).chain(starts.windows(2).map(|w| w[1] - w[0])).collect();
        assert_eq!(&gaps[..4], [1000, 2000, 4000, 4000]);

        let mut more = Vec::new();
        advance(&mut p, 40_000, |t| {
            more.push(t);
            Some(true)
        });
        let tail: Vec<u64> = more.windows(2).map(|w| w[1] - w[0]).rev().take(2).collect();
        assert_eq!(tail, [1000, 1000]);
    }

    #[test]
    fn stop_mid_flight_lets_nothing_out() {
        let mut p = Poller::new(1000, DEFAULT_MAX_INTERVAL_MS, 0);
        let mut started = 0;
        advance(&mut p, 1000, |_| {
            started += 1;
            None
        });
        assert_eq!(started, 1);
        assert!(!p.tick_now(1000), "queued behind the in-flight tick");
        p.stop();
        assert!(!p.on_done(true, 1200));
        assert_eq!(p.deadline(), None);
    }

    #[test]
    fn tick_now_during_flight_queues_one_refresh() {
        let mut p = Poller::new(60_000, DEFAULT_MAX_INTERVAL_MS, 0);
        let mut started = 0;
        advance(&mut p, 60_000, |_| {
            started += 1;
            None
        });
        assert_eq!(started, 1);
        assert!(!p.tick_now(60_100));
        assert!(p.on_done(true, 60_200));
    }

    #[test]
    fn tick_now_when_idle_starts_immediately_and_rearms() {
        let mut p = Poller::new(30_000, DEFAULT_MAX_INTERVAL_MS, 0);
        assert!(p.tick_now(5));
        assert_eq!(p.deadline(), Some(30_005));
    }
}
