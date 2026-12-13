//! Wire shapes, mirroring the JSON Birchfeed's /v1 API returns.
//!
//! `published_at` is when the publisher says an article was written and is what
//! a row displays. `inserted_at` is when Birchfeed first saw it, which is what
//! the stream is ordered by and what the time headings group by. Ids are decimal
//! strings of sequential server-side bigints, so ordering goes through
//! `id_key`: as plain strings, "9" sorts after "10".

use std::cmp::Ordering;

use serde::{Deserialize, Deserializer};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: String,
    pub feed_id: String,
    pub url: Option<String>,
    pub title: Option<String>,
    pub author: Option<String>,
    pub content: Option<String>,
    pub image_url: Option<String>,
    pub published_at: Option<String>,
    pub inserted_at: String,
    pub read: bool,
    pub starred: bool,
    /// The object exactly as the server sent it, so `--json` prints every
    /// field in the server's order, the way the TypeScript build did.
    pub raw: Value,
}

fn opt_str(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(String::from)
}

/// Ids may arrive as strings (the documented shape) or bare numbers; both read
/// as the same decimal string.
fn id_str(v: &Value, key: &str) -> Option<String> {
    match v.get(key)? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

impl Entry {
    pub fn from_value(raw: Value) -> Option<Entry> {
        Some(Entry {
            id: id_str(&raw, "id")?,
            feed_id: id_str(&raw, "feedId").unwrap_or_default(),
            url: opt_str(&raw, "url"),
            title: opt_str(&raw, "title"),
            author: opt_str(&raw, "author"),
            content: opt_str(&raw, "content"),
            image_url: opt_str(&raw, "imageUrl"),
            published_at: opt_str(&raw, "publishedAt"),
            inserted_at: opt_str(&raw, "insertedAt").unwrap_or_default(),
            read: raw.get("read").and_then(Value::as_bool).unwrap_or(false),
            starred: raw.get("starred").and_then(Value::as_bool).unwrap_or(false),
            raw,
        })
    }
}

impl<'de> Deserialize<'de> for Entry {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = Value::deserialize(d)?;
        Entry::from_value(raw).ok_or_else(|| serde::de::Error::custom("entry is missing an id"))
    }
}

/// Numeric order for decimal id strings without parsing them: a longer string
/// is a bigger number, and equal lengths compare lexically.
pub fn cmp_ids(a: &str, b: &str) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

#[derive(Debug, Clone, Deserialize)]
pub struct EntriesPage {
    pub items: Vec<Entry>,
    #[serde(rename = "nextCursor")]
    pub next_cursor: Option<String>,
}

/// One row of GET /v1/feed-health. That endpoint accepts bearer tokens (unlike
/// /v1/subscriptions, which is session-cookie only), and it carries the one
/// thing the stream needs from the subscription list: a title for each feedId.
#[derive(Debug, Clone)]
pub struct FeedHealthRow {
    pub feed_id: String,
    pub title: String,
}

impl<'de> Deserialize<'de> for FeedHealthRow {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = Value::deserialize(d)?;
        Ok(FeedHealthRow {
            feed_id: id_str(&raw, "feedId").unwrap_or_default(),
            title: opt_str(&raw, "title").unwrap_or_default(),
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct QuickReadsSave {
    #[serde(rename = "alreadySaved", default)]
    pub already_saved: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct QuickReadsStatus {
    /// False when the server has integrations switched off entirely.
    #[serde(default)]
    pub available: bool,
    #[serde(default)]
    pub connected: bool,
}

#[cfg(test)]
pub(crate) fn test_entry(id: &str, inserted_at: &str) -> Entry {
    let raw = serde_json::json!({
        "id": id, "feedId": "1", "url": format!("https://example.com/{id}"),
        "title": format!("Post {id}"), "author": null, "content": null, "imageUrl": null,
        "publishedAt": null, "insertedAt": inserted_at, "read": false, "starred": false,
    });
    Entry::from_value(raw).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_compare_as_numbers() {
        assert_eq!(cmp_ids("9", "10"), Ordering::Less);
        assert_eq!(cmp_ids("10", "10"), Ordering::Equal);
        assert_eq!(cmp_ids("123", "122"), Ordering::Greater);
    }

    #[test]
    fn entries_keep_their_raw_json_in_order() {
        let json = r#"{"items":[{"id":"5","feedId":"2","url":null,"title":"T","insertedAt":"x","zeta":1,"alpha":2}],"nextCursor":null}"#;
        let page: EntriesPage = serde_json::from_str(json).unwrap();
        assert_eq!(page.items[0].id, "5");
        assert_eq!(
            serde_json::to_string(&page.items[0].raw).unwrap(),
            r#"{"id":"5","feedId":"2","url":null,"title":"T","insertedAt":"x","zeta":1,"alpha":2}"#
        );
    }
}
