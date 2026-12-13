use std::collections::HashMap;
use std::io::{self, BufWriter, Write};

use chrono::{DateTime, Utc};

use crate::ansi::{bold, ink2, ink3};
use crate::api::{ApiError, ApiErrorKind, Client};
use crate::cli::Flags;
use crate::format::{compact_time, parse_time};
use crate::model::{STREAM_PAGE, bucket_for, empty_lead};
use crate::types::Entry;

pub fn run_stream(server_url: &str, token: &str, flags: &Flags) -> i32 {
    let client = Client::new(server_url, token);
    // --json and --plain exist for pipes, and a pipe wants the data and the
    // prompt back; only the bare TTY invocation stays and streams.
    let result = if flags.once || flags.json || flags.plain {
        run_once(&client, flags)
    } else {
        crate::live::run_live(client, flags)
    };
    result.unwrap_or_else(|err| {
        if err.kind == ApiErrorKind::Unauthorized {
            eprintln!("The server rejected this token. Run `birchfeed auth` again.");
        } else {
            eprintln!("{err}");
        }
        1
    })
}

fn run_once(client: &Client, flags: &Flags) -> Result<i32, ApiError> {
    let folder = flags.folder.as_deref();
    // Both requests at once: the page render needs feed names, and
    // feed-health doubles as the "does this account have feeds" answer.
    let (health, page) = std::thread::scope(|s| {
        let health = s.spawn(|| client.feed_health());
        let page = client.entries(STREAM_PAGE, None, folder);
        (health.join().expect("feed-health thread"), page)
    });
    let (health, page) = (health?, page?);
    let titles: HashMap<String, String> = health.iter().map(|f| (f.feed_id.clone(), f.title.clone())).collect();

    // A closed pipe (`birchfeed --plain | head`) is a normal way for a reader
    // to stop listening, not an error worth a panic or a message.
    let mut out = BufWriter::new(io::stdout().lock());
    let _ = print_once(&mut out, flags, &page.items, &titles, health.is_empty()).and_then(|_| out.flush());
    Ok(0)
}

fn print_once(
    out: &mut impl Write,
    flags: &Flags,
    items: &[Entry],
    titles: &HashMap<String, String>,
    no_feeds: bool,
) -> io::Result<()> {
    if flags.json {
        for e in items {
            writeln!(out, "{}", serde_json::to_string(&e.raw).unwrap_or_default())?;
        }
        return Ok(());
    }
    if flags.plain {
        // Tab-separated and stable: insertedAt, feed, title, url.
        for e in items {
            let feed = titles.get(&e.feed_id).map(String::as_str).unwrap_or("");
            let title = e.title.as_deref().unwrap_or("");
            let url = e.url.as_deref().unwrap_or("");
            writeln!(out, "{}\t{feed}\t{title}\t{url}", e.inserted_at)?;
        }
        return Ok(());
    }
    if items.is_empty() {
        return writeln!(out, "{}", empty_lead(!no_feeds, flags.folder.is_some()));
    }
    let now = Utc::now();
    let mut run: Option<&str> = None;
    for e in items {
        let bucket = bucket_for(parse_time(&e.inserted_at).unwrap_or(now), now);
        if run != Some(bucket.key) {
            run = Some(bucket.key);
            writeln!(out, "{}{}", ink3("─ "), ink2(bucket.label))?;
        }
        writeln!(out, "  {}", format_row(e, titles, now))?;
    }
    Ok(())
}

pub fn format_row(e: &Entry, titles: &HashMap<String, String>, now: DateTime<Utc>) -> String {
    let title = e.title.as_deref().map(str::trim).filter(|t| !t.is_empty()).unwrap_or("(untitled)");
    let feed = titles.get(&e.feed_id).map(String::as_str).unwrap_or("");
    let age = compact_time(e.published_at.as_deref().and_then(parse_time), now);
    let meta = [feed, age.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" · ");
    if meta.is_empty() { bold(title) } else { format!("{}  {}", bold(title), ink3(&meta)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::test_entry;

    #[test]
    fn plain_and_json_lines() {
        let mut e = test_entry("7", "2026-08-15T11:58:00Z");
        e.title = Some("Hello".into());
        let titles = HashMap::from([("1".to_string(), "Feed".to_string())]);

        let mut plain = Vec::new();
        let flags = Flags { plain: true, ..Default::default() };
        print_once(&mut plain, &flags, std::slice::from_ref(&e), &titles, false).unwrap();
        assert_eq!(String::from_utf8(plain).unwrap(), "2026-08-15T11:58:00Z\tFeed\tHello\thttps://example.com/7\n");

        let mut json = Vec::new();
        let flags = Flags { json: true, ..Default::default() };
        print_once(&mut json, &flags, std::slice::from_ref(&e), &titles, false).unwrap();
        let line = String::from_utf8(json).unwrap();
        assert!(line.starts_with(r#"{"id":"7","feedId":"1""#) && line.ends_with("}\n"));
    }

    #[test]
    fn once_groups_under_headings_and_handles_empty() {
        let mut out = Vec::new();
        print_once(&mut out, &Flags::default(), &[], &HashMap::new(), true).unwrap();
        assert!(String::from_utf8(out).unwrap().starts_with("No feeds yet"));

        let row = format_row(&test_entry("1", "x"), &HashMap::new(), Utc::now());
        assert_eq!(row, "Post 1");
    }
}
