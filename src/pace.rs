//! Arrivals are released one at a time rather than all at once, ported from
//! the web client's stream-pace.ts.
//!
//! A poll can answer with a dozen articles at once, and inserting a dozen rows
//! in the same frame is not a stream arriving, it is a screen changing shape.
//! Let out one per second, the same dozen reads as a dozen separate events.
//!
//! Like the poller, this is a state machine on a millisecond clock the caller
//! supplies, so ordering and cadence are testable without real waiting.

use std::collections::VecDeque;

use crate::types::Entry;

/// The gap between two released arrivals.
pub const ARRIVAL_MS: u64 = 1000;

#[derive(Debug, PartialEq)]
pub enum PaceEvent {
    /// Hand one arrival to the view.
    Release(Entry),
    /// The reader is not at the top: the remainder, oldest first, is parked
    /// with the caller and the pacer empties. A row inserted above someone who
    /// has scrolled down moves the thing they are reading.
    Hold(Vec<Entry>),
}

#[derive(Debug, Default)]
pub struct Pacer {
    interval_ms: u64,
    /// Oldest first. Each release prepends a row, so letting the oldest out
    /// first leaves the newest on top.
    queue: VecDeque<Entry>,
    next_at: Option<u64>,
}

impl Pacer {
    pub fn new(interval_ms: u64) -> Pacer {
        Pacer { interval_ms, ..Default::default() }
    }

    fn pump(&mut self, now: u64, ready: bool) -> Option<PaceEvent> {
        if self.queue.is_empty() {
            self.next_at = None;
            return None;
        }
        if !ready {
            self.next_at = None;
            return Some(PaceEvent::Hold(self.queue.drain(..).collect()));
        }
        let e = self.queue.pop_front()?;
        // Set even when that was the last one: the interval is a floor on the
        // gap between two arrivals, so something landing 200ms later still
        // waits out the rest of this second.
        self.next_at = Some(now + self.interval_ms);
        Some(PaceEvent::Release(e))
    }

    /// Queue one poll's arrivals, given newest first (the merge's order).
    /// Nothing pending means nothing went out in the last interval, so the
    /// first of a burst lands immediately.
    pub fn enqueue(&mut self, arrivals: Vec<Entry>, now: u64, ready: bool) -> Option<PaceEvent> {
        if arrivals.is_empty() {
            return None;
        }
        self.queue.extend(arrivals.into_iter().rev());
        if self.next_at.is_none() { self.pump(now, ready) } else { None }
    }

    pub fn deadline(&self) -> Option<u64> {
        self.next_at
    }

    pub fn on_timer(&mut self, now: u64, ready: bool) -> Option<PaceEvent> {
        if self.next_at.is_none_or(|at| at > now) {
            return None;
        }
        self.pump(now, ready)
    }

    pub fn size(&self) -> usize {
        self.queue.len()
    }

    /// Empty the queue and give back what was in it, oldest first: the list
    /// was rebuilt around a gap, or the reader pressed the catch-up key.
    pub fn drain(&mut self) -> Vec<Entry> {
        self.next_at = None;
        self.queue.drain(..).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::test_entry;

    fn e(id: &str) -> Entry {
        test_entry(id, "2026-08-15T12:00:00.000Z")
    }

    fn released(ev: Option<PaceEvent>) -> Option<String> {
        match ev {
            Some(PaceEvent::Release(e)) => Some(e.id),
            _ => None,
        }
    }

    #[test]
    fn burst_releases_oldest_first_one_per_interval() {
        let mut p = Pacer::new(1000);
        assert_eq!(released(p.enqueue(vec![e("3"), e("2"), e("1")], 0, true)).as_deref(), Some("1"));
        assert_eq!(released(p.on_timer(999, true)), None);
        assert_eq!(released(p.on_timer(1000, true)).as_deref(), Some("2"));
        assert_eq!(released(p.on_timer(2000, true)).as_deref(), Some("3"));
        assert_eq!(p.size(), 0);
        assert_eq!(p.on_timer(3000, true), None);
        assert_eq!(p.deadline(), None);
    }

    #[test]
    fn not_ready_parks_the_remainder_oldest_first() {
        let mut p = Pacer::new(1000);
        assert_eq!(released(p.enqueue(vec![e("3"), e("2"), e("1")], 0, true)).as_deref(), Some("1"));
        match p.on_timer(1000, false) {
            Some(PaceEvent::Hold(rest)) => {
                assert_eq!(rest.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["2", "3"]);
            }
            other => panic!("expected a hold, got {other:?}"),
        }
        assert_eq!(p.size(), 0);
    }

    #[test]
    fn a_second_batch_appends_behind_the_first() {
        let mut p = Pacer::new(1000);
        let mut out = vec![released(p.enqueue(vec![e("2"), e("1")], 0, true)).unwrap()];
        assert_eq!(p.enqueue(vec![e("4"), e("3")], 10, true), None);
        for t in [1000, 2000, 3000] {
            out.push(released(p.on_timer(t, true)).unwrap());
        }
        assert_eq!(out, ["1", "2", "3", "4"]);
    }

    #[test]
    fn drain_empties_and_cancels() {
        let mut p = Pacer::new(1000);
        p.enqueue(vec![e("3"), e("2"), e("1")], 0, true);
        let rest = p.drain();
        assert_eq!(rest.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["2", "3"]);
        assert_eq!(p.deadline(), None);
        assert_eq!(p.on_timer(5000, true), None);
    }
}
