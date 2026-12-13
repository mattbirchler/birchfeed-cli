//! The stream's model, ported from the Birchfeed web client's stream-model.ts:
//! which articles are held, in what order, and what counts as new. No terminal
//! and no network, so every decision the stream makes is testable without
//! either. The stream is view-only: nothing here marks anything read.

use std::collections::HashSet;

use chrono::{DateTime, Utc};

use crate::format::minutes_between;
use crate::types::{Entry, cmp_ids};

/// One request's worth of stream, and the gap threshold. A poll that comes
/// back full may have left entries behind; see `merge_stream`.
pub const STREAM_PAGE: usize = 50;

/// The most rows the stream keeps. A terminal left open across a weekend has
/// to stop growing somewhere, and the web reader is where history lives.
pub const STREAM_CAP: usize = 200;

#[derive(Debug)]
pub struct MergeResult {
    /// The whole list, newest first, capped.
    pub items: Vec<Entry>,
    /// The rows to animate in, newest first.
    pub added: Vec<Entry>,
    /// The list was replaced rather than spliced, so the caller re-renders
    /// whole and paces nothing.
    pub rebuilt: bool,
}

pub fn newest_id(items: &[Entry]) -> Option<String> {
    items.iter().map(|e| e.id.as_str()).max_by(|a, b| cmp_ids(a, b)).map(String::from)
}

/// Fold one poll's response into what is on screen.
///
/// The gap case is the one worth reading twice. The poll asks for entries
/// above the newest id held, and the API answers with the NEWEST page of
/// those, not the oldest. So a response that fills the page may have left
/// entries between its last row and what is held. Splicing it on top would
/// put a hole in the list that nothing could ever fill. Rebuilding from that
/// page is both correct and cheap: it is the newest fifty either way.
pub fn merge_stream(held: &[Entry], fetched: &[Entry]) -> MergeResult {
    let seen: HashSet<&str> = held.iter().map(|e| e.id.as_str()).collect();
    let mut fresh: Vec<Entry> = fetched.iter().filter(|e| !seen.contains(e.id.as_str())).cloned().collect();
    fresh.sort_by(|a, b| cmp_ids(&b.id, &a.id));

    if fresh.is_empty() {
        return MergeResult { items: held.to_vec(), added: vec![], rebuilt: false };
    }
    if fetched.len() >= STREAM_PAGE {
        // Nothing is paced on a rebuild: fifty rows arriving one after another
        // is not an arrival, it is a page load.
        fresh.truncate(STREAM_CAP);
        return MergeResult { items: fresh, added: vec![], rebuilt: true };
    }
    let mut items = fresh.clone();
    items.extend(held.iter().cloned());
    items.truncate(STREAM_CAP);
    MergeResult { items, added: fresh, rebuilt: false }
}

/// The pill, only shown while the reader is scrolled away from the top.
pub fn pending_label(n: usize) -> String {
    if n == 1 { "1 new article".into() } else { format!("{n} new articles") }
}

/// What an empty stream says. Telling the three situations apart is the whole
/// value of the sentence.
pub fn empty_lead(has_feeds: bool, folder_scoped: bool) -> &'static str {
    if !has_feeds {
        "No feeds yet. Add one in Birchfeed and it will show up here."
    } else if folder_scoped {
        "Nothing in this folder yet. New articles from its feeds will appear here."
    } else {
        "Nothing yet. New articles will appear here as they arrive."
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamStatus {
    Live,
    Reconnecting,
    Offline,
}

/// A stream that has quietly died must not look like one that is merely quiet.
/// One failure is a blip; three in a row is an outage.
pub fn status_for(consecutive_failures: u32) -> StreamStatus {
    match consecutive_failures {
        0 => StreamStatus::Live,
        1 | 2 => StreamStatus::Reconnecting,
        _ => StreamStatus::Offline,
    }
}

pub fn status_text(s: StreamStatus) -> &'static str {
    match s {
        StreamStatus::Live => "",
        StreamStatus::Reconnecting => "Reconnecting",
        StreamStatus::Offline => "Offline",
    }
}

/// The heading above each run of articles that landed in roughly the same
/// stretch of time. Measured from when Birchfeed first saw an article, not
/// when its publisher says it was written: ids are assigned in insertion
/// order, so buckets built this way only ever descend as you read down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bucket {
    /// Stable across reticks, so the renderer can tell "same run" from "new
    /// run" without comparing display strings.
    pub key: &'static str,
    pub label: &'static str,
}

/// Upper bound in minutes (exclusive) and what to call everything under it.
const BUCKETS: [(i64, Bucket); 8] = [
    (15, Bucket { key: "now", label: "Just now" }),
    (30, Bucket { key: "15m", label: "15 minutes ago" }),
    (60, Bucket { key: "30m", label: "30 minutes ago" }),
    (3 * 60, Bucket { key: "1h", label: "An hour ago" }),
    (6 * 60, Bucket { key: "3h", label: "3 hours ago" }),
    (12 * 60, Bucket { key: "6h", label: "6 hours ago" }),
    (24 * 60, Bucket { key: "12h", label: "12 hours ago" }),
    (48 * 60, Bucket { key: "1d", label: "A day ago" }),
];
const OLDER: Bucket = Bucket { key: "older", label: "Older" };

pub fn bucket_for(arrived_at: DateTime<Utc>, now: DateTime<Utc>) -> Bucket {
    // A clock a few seconds behind the server's must not read as the future,
    // which would otherwise fall through every bound to "Older".
    let age = minutes_between(arrived_at, now).max(0);
    BUCKETS.iter().find(|(under, _)| age < *under).map(|(_, b)| *b).unwrap_or(OLDER)
}

/// What the header says while polling is working.
pub fn freshness(last_ok_at: Option<DateTime<Utc>>, now: DateTime<Utc>) -> String {
    let Some(last) = last_ok_at else { return "Connecting".into() };
    let mins = minutes_between(last, now);
    if mins < 1 {
        "Updated just now".into()
    } else if mins < 60 {
        format!("Updated {mins}m ago")
    } else if mins / 60 < 24 {
        format!("Updated {}h ago", mins / 60)
    } else {
        "Updated a while ago".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::parse_time;
    use crate::types::test_entry;

    fn entry(id: &str) -> Entry {
        test_entry(id, "2026-08-15T12:00:00.000Z")
    }

    fn ids(items: &[Entry]) -> Vec<&str> {
        items.iter().map(|e| e.id.as_str()).collect()
    }

    fn t(s: &str) -> DateTime<Utc> {
        parse_time(s).unwrap()
    }

    #[test]
    fn newest_id_compares_as_numbers() {
        assert_eq!(newest_id(&[entry("9"), entry("10"), entry("2")]).as_deref(), Some("10"));
        assert_eq!(newest_id(&[]), None);
    }

    #[test]
    fn small_batch_splices_on_top() {
        let r = merge_stream(&[entry("5"), entry("4")], &[entry("6"), entry("7")]);
        assert_eq!(ids(&r.items), ["7", "6", "5", "4"]);
        assert_eq!(ids(&r.added), ["7", "6"]);
        assert!(!r.rebuilt);
    }

    #[test]
    fn held_entries_are_not_re_added() {
        let r = merge_stream(&[entry("5")], &[entry("5")]);
        assert_eq!(ids(&r.items), ["5"]);
        assert!(r.added.is_empty());
    }

    #[test]
    fn full_page_rebuilds() {
        let fetched: Vec<Entry> = (0..STREAM_PAGE).map(|i| entry(&(100 + i).to_string())).collect();
        let r = merge_stream(&[entry("1")], &fetched);
        assert!(r.rebuilt);
        assert!(r.added.is_empty());
        assert_eq!(r.items[0].id, (100 + STREAM_PAGE - 1).to_string());
        assert!(!ids(&r.items).contains(&"1"));
    }

    #[test]
    fn list_stays_capped() {
        let held: Vec<Entry> = (0..STREAM_CAP).map(|i| entry(&(1000 - i).to_string())).collect();
        let r = merge_stream(&held, &[entry("2000")]);
        assert_eq!(r.items.len(), STREAM_CAP);
        assert_eq!(r.items[0].id, "2000");
    }

    #[test]
    fn statuses() {
        assert_eq!(status_for(0), StreamStatus::Live);
        assert_eq!(status_for(1), StreamStatus::Reconnecting);
        assert_eq!(status_for(2), StreamStatus::Reconnecting);
        assert_eq!(status_for(3), StreamStatus::Offline);
    }

    #[test]
    fn buckets_descend_and_skew_is_just_now() {
        let now = t("2026-08-15T12:00:00Z");
        assert_eq!(bucket_for(t("2026-08-15T11:59:00Z"), now).key, "now");
        assert_eq!(bucket_for(t("2026-08-15T11:40:00Z"), now).key, "15m");
        assert_eq!(bucket_for(t("2026-08-15T09:30:00Z"), now).key, "1h");
        assert_eq!(bucket_for(t("2026-08-12T12:00:00Z"), now).key, "older");
        assert_eq!(bucket_for(t("2026-08-15T12:00:05Z"), now).key, "now");
    }

    #[test]
    fn freshness_and_pill() {
        let now = t("2026-08-15T12:00:00Z");
        assert_eq!(freshness(None, now), "Connecting");
        assert_eq!(freshness(Some(t("2026-08-15T11:59:40Z")), now), "Updated just now");
        assert_eq!(freshness(Some(t("2026-08-15T11:45:00Z")), now), "Updated 15m ago");
        assert_eq!(freshness(Some(t("2026-08-15T09:00:00Z")), now), "Updated 3h ago");
        assert_eq!(freshness(Some(t("2026-08-10T12:00:00Z")), now), "Updated a while ago");
        assert_eq!(pending_label(1), "1 new article");
        assert_eq!(pending_label(4), "4 new articles");
    }
}
