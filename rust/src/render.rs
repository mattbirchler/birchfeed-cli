//! Painting only. Every decision about what is on screen already happened in
//! model.rs and live.rs; this turns that state into lines of styled text. Kept
//! pure (state in, lines out) so the tests can assert a whole frame without a
//! terminal.
//!
//! The visual language is Birchfeed's own: no accent colour, hierarchy carried
//! by ink weight and hairline rules, colour reserved for meaning (the status
//! dot, the gold saved seal, a fresh arrival's brief green mark).

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};

use crate::ansi::{bold, err, ink2, ink3, ok, pad_end, reverse, star, string_width, truncate, warn};
use crate::format::{compact_time, parse_time};
use crate::html::{html_to_text, wrap_text};
use crate::model::{StreamStatus, bucket_for, empty_lead, freshness, pending_label, status_text};
use crate::types::Entry;

/// The narrowest terminal the reading pane makes sense in.
pub const MIN_PANE_COLS: usize = 70;

/// While something is in motion the status dot gives way to a spinner. The
/// frame index comes from the controller so this stays a function of state.
const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

/// Columns between the list and the pane text (" │ "), plus the scroll gutter.
const PANE_CHROME: usize = 3 + 2;

#[derive(Debug, Clone)]
pub struct ViewState {
    pub items: Vec<Entry>,
    pub feed_titles: HashMap<String, String>,
    /// Index into items, or None while the list is empty.
    pub selected: Option<usize>,
    /// First visible body line. 0 means "at the top", which is what lets new
    /// arrivals insert without moving what is being read.
    pub scroll: usize,
    pub pending_count: usize,
    pub status: StreamStatus,
    pub last_ok_at: Option<DateTime<Utc>>,
    pub folder_scoped: bool,
    pub has_feeds: bool,
    pub loading: bool,
    pub saved_ids: HashSet<String>,
    /// A transient sentence shown in the footer until it times out.
    pub notice: Option<String>,
    pub pane_open: bool,
    /// First visible pane line, reset whenever the selection changes.
    pub pane_scroll: usize,
    /// None means the status check has not answered (or failed): the save key
    /// stays visible and the server has the final word.
    pub quick_reads_connected: Option<bool>,
    /// Entries that just landed, still wearing their arrival mark.
    pub fresh_ids: HashSet<String>,
    pub spin: usize,
}

impl Default for ViewState {
    fn default() -> Self {
        ViewState {
            items: vec![],
            feed_titles: HashMap::new(),
            selected: None,
            scroll: 0,
            pending_count: 0,
            status: StreamStatus::Live,
            last_ok_at: None,
            folder_scoped: false,
            has_feeds: true,
            loading: true,
            saved_ids: HashSet::new(),
            notice: None,
            pane_open: false,
            pane_scroll: 0,
            quick_reads_connected: None,
            fresh_ids: HashSet::new(),
            spin: 0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct BodyLine {
    pub text: String,
    /// Which entry this line is, or None for a heading.
    pub entry_index: Option<usize>,
}

fn title_of(e: &Entry) -> &str {
    e.title.as_deref().map(str::trim).filter(|t| !t.is_empty()).unwrap_or("(untitled)")
}

fn meta_of(state: &ViewState, e: &Entry, now: DateTime<Utc>) -> String {
    let feed = state.feed_titles.get(&e.feed_id).map(String::as_str).unwrap_or("");
    let age = compact_time(e.published_at.as_deref().and_then(parse_time), now);
    [feed, age.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" · ")
}

fn spinner(n: usize) -> &'static str {
    SPINNER[n % SPINNER.len()]
}

/// The flattened body: bucket headings interleaved with entry rows.
pub fn build_body(state: &ViewState, now: DateTime<Utc>, cols: usize) -> Vec<BodyLine> {
    let mut lines = Vec::new();
    let mut run: Option<&str> = None;
    for (i, e) in state.items.iter().enumerate() {
        let arrived = parse_time(&e.inserted_at).unwrap_or(now);
        let bucket = bucket_for(arrived, now);
        if run != Some(bucket.key) {
            run = Some(bucket.key);
            // The label sits a shade above its rule, like the web reader's
            // section titles above their hairlines.
            let lead = "─ ";
            let rule_len = cols.saturating_sub(string_width(lead) + string_width(bucket.label) + 2);
            let rule = format!(" {}", "─".repeat(rule_len));
            let pad = cols.saturating_sub(string_width(lead) + string_width(bucket.label) + string_width(&rule));
            lines.push(BodyLine {
                text: format!("{}{}{}{}", ink3(lead), ink2(bucket.label), ink3(&rule), " ".repeat(pad)),
                entry_index: None,
            });
        }
        lines.push(BodyLine { text: entry_row(state, e, state.selected == Some(i), now, cols), entry_index: Some(i) });
    }
    lines
}

fn entry_row(state: &ViewState, e: &Entry, selected: bool, now: DateTime<Utc>, cols: usize) -> String {
    let title = title_of(e);
    let meta = meta_of(state, e, now);
    let sealed = state.saved_ids.contains(&e.id);
    let fresh = state.fresh_ids.contains(&e.id);
    let seal = if sealed { "✓ " } else { "" };

    // Two columns of margin carry the row's state: a green mark for an arrival
    // still settling, plain space otherwise. The selection is the whole row
    // inverted; a margin bar alone proved too easy to lose.
    let mark_plain = if fresh && !selected { "● " } else { "  " };
    let mark = if fresh && !selected { ok("● ") } else { "  ".to_string() };

    // Widths are measured on plain strings, then the pieces are styled, so
    // escape codes never count as columns.
    let left_plain = format!("{mark_plain}{seal}{title}");
    let gap = cols as i64 - string_width(&left_plain) as i64 - string_width(&meta) as i64 - 2;
    let fits_meta = gap >= 2 && !meta.is_empty();

    if selected {
        let plain = if fits_meta {
            format!("{left_plain}{}{meta}  ", " ".repeat(gap as usize))
        } else {
            pad_end(&left_plain, cols)
        };
        return reverse(&pad_end(&plain, cols));
    }

    let styled_seal = if sealed { star("✓ ") } else { String::new() };
    if fits_meta {
        let styled_title = bold(&truncate(title, cols.saturating_sub(string_width(mark_plain) + string_width(seal))));
        return format!("{mark}{styled_seal}{styled_title}{}{}  ", " ".repeat(gap as usize), ink3(&meta));
    }
    let padding = " ".repeat(cols.saturating_sub(string_width(&truncate(&left_plain, cols))));
    format!("{mark}{styled_seal}{}{padding}", bold(&truncate(title, cols.saturating_sub(2 + string_width(seal)))))
}

/// The whole frame: header, visible body slice, footer. Exactly `rows` lines.
pub fn render_frame(state: &ViewState, now: DateTime<Utc>, cols: usize, rows: usize) -> Vec<String> {
    let mut frame: Vec<String> = Vec::with_capacity(rows);

    // Header: the wordmark on the left, the stream's vital signs on the right.
    let scope = if state.folder_scoped { " · folder" } else { "" };
    let left_plain = format!(" Birchfeed{scope}");
    let pending_plain = if state.pending_count > 0 {
        format!("▲ {} · g to view · ", pending_label(state.pending_count))
    } else {
        String::new()
    };
    let busy = state.loading || state.status == StreamStatus::Reconnecting;
    let dot_plain = if busy { spinner(state.spin) } else { "●" };
    let vitals_plain = if state.loading {
        "Connecting".to_string()
    } else if state.status == StreamStatus::Live {
        freshness(state.last_ok_at, now)
    } else {
        status_text(state.status).to_string()
    };
    let right_plain = format!("{pending_plain}{dot_plain} {vitals_plain} ");
    let header_gap = cols as i64 - string_width(&left_plain) as i64 - string_width(&right_plain) as i64;
    if header_gap >= 1 {
        let dot = if busy {
            warn(dot_plain)
        } else {
            match state.status {
                StreamStatus::Live => ok(dot_plain),
                StreamStatus::Reconnecting => warn(dot_plain),
                StreamStatus::Offline => err(dot_plain),
            }
        };
        let pending = if pending_plain.is_empty() { String::new() } else { bold(&pending_plain) };
        let right = format!("{pending}{dot} {} ", ink3(&vitals_plain));
        frame.push(format!("{}{}{}{right}", bold(" Birchfeed"), ink2(scope), " ".repeat(header_gap as usize)));
    } else {
        frame.push(bold(&truncate(&left_plain, cols)));
    }
    frame.push(String::new());

    let body_height = rows.saturating_sub(4).max(1);
    let pane_on = state.pane_open && cols >= MIN_PANE_COLS;
    let list_cols = if pane_on { list_width(cols) } else { cols };
    let body = build_body(state, now, list_cols);

    if body.is_empty() {
        let spin = if state.loading { format!("{} ", warn(spinner(state.spin))) } else { String::new() };
        let text = if state.loading { "Connecting…" } else { empty_lead(state.has_feeds, state.folder_scoped) };
        frame.push(format!("  {spin}{}", ink3(text)));
    } else if !pane_on {
        frame.extend(body.iter().skip(state.scroll).take(body_height).map(|l| l.text.clone()));
    } else {
        // Two columns on the far right are the scroll gutter: empty when the
        // article fits, a quiet thumb when it does not.
        let pane_cols = cols.saturating_sub(list_cols + PANE_CHROME);
        let pane = build_pane(state, now, pane_cols);
        let visible: Vec<&PaneLine> = pane.iter().skip(state.pane_scroll).take(body_height).collect();
        let thumb = pane_thumb(pane.len(), state.pane_scroll, body_height);
        let blank = " ".repeat(list_cols);
        for i in 0..body_height {
            let left = body.get(state.scroll + i).map(|l| l.text.as_str()).unwrap_or(&blank);
            let line = visible.get(i);
            let right_pad = " ".repeat(pane_cols.saturating_sub(line.map_or(0, |l| l.width)));
            let gutter = match thumb {
                Some((from, to)) if i >= from && i < to => ink3("▐"),
                _ => " ".to_string(),
            };
            // The divider runs the full height even where both sides are
            // short: a border that stops mid-screen reads as a glitch.
            let text = line.map_or("", |l| l.text.as_str());
            frame.push(format!("{left} {} {text}{right_pad} {gutter}", ink3("│")));
        }
    }

    let body_end = rows.saturating_sub(1);
    frame.resize(body_end, String::new());

    // The save hint only earns its spot when saving can work; the key itself
    // still answers when pressed, the way the web stream's q does.
    let save = if state.quick_reads_connected == Some(false) { "" } else { "q save · " };
    let hints = if pane_on {
        format!("↑/↓ move · space/b read · ↵ open · {save}c copy · p close · g top · esc quit")
    } else {
        format!("↑/↓ move · ↵ open · {save}c copy · p pane · g top · r refresh · esc quit")
    };
    let room = cols.saturating_sub(1);
    // A notice speaks in full ink; the hints keep to the margin of attention.
    frame.push(match &state.notice {
        Some(n) => format!(" {}", truncate(n, room)),
        None => ink3(&format!(" {}", truncate(&hints, room))),
    });
    frame.truncate(rows);
    frame
}

/// Where the pane's scroll thumb sits, in visible-row coordinates, or None when
/// everything fits and a scrollbar would just be furniture.
fn pane_thumb(total: usize, scroll: usize, height: usize) -> Option<(usize, usize)> {
    if total <= height {
        return None;
    }
    let size = ((height * height) as f64 / total as f64).round().max(1.0) as usize;
    let max_scroll = (total - height) as f64;
    let from = ((scroll.min(total - height) as f64 / max_scroll) * height.saturating_sub(size) as f64).round() as usize;
    Some((from, from + size))
}

/// Where an entry sits in the body, for keeping the selection on screen.
pub fn line_index_of_entry(body: &[BodyLine], entry_index: usize) -> usize {
    body.iter().position(|l| l.entry_index == Some(entry_index)).unwrap_or(0)
}

/// How much of the screen the list keeps when the pane is open. Past 60
/// columns, extra width serves the article better.
pub fn list_width(cols: usize) -> usize {
    ((cols as f64 * 0.42).floor() as usize).clamp(30, 60)
}

#[derive(Debug, Clone)]
pub struct PaneLine {
    pub text: String,
    /// The unstyled width, so composition can pad without measuring escapes.
    pub width: usize,
}

fn pane_line(text: String, plain: &str) -> PaneLine {
    PaneLine { text, width: string_width(plain) }
}

/// The reading pane for the selected entry: title, source line, then the
/// article text wrapped to the pane.
pub fn build_pane(state: &ViewState, now: DateTime<Utc>, width: usize) -> Vec<PaneLine> {
    let Some(e) = state.selected.and_then(|i| state.items.get(i)) else {
        return vec![PaneLine { text: ink3("Nothing selected."), width: 17 }];
    };
    let meta = meta_of(state, e, now);

    let mut lines: Vec<PaneLine> = wrap_text(title_of(e), width).into_iter().map(|l| pane_line(bold(&l), &l)).collect();
    if !meta.is_empty() {
        let cut = truncate(&meta, width);
        lines.push(pane_line(ink3(&cut), &cut));
    }
    lines.push(PaneLine { text: String::new(), width: 0 });
    match e.content.as_deref().filter(|c| !c.trim().is_empty()) {
        None => {
            let note = "No content in the feed. Press Enter to open the article.";
            lines.extend(wrap_text(note, width).into_iter().map(|l| pane_line(ink3(&l), &l)));
        }
        Some(html) => {
            lines.extend(wrap_text(&html_to_text(html), width).into_iter().map(|l| pane_line(l.clone(), &l)));
        }
    }
    lines
}

/// How many lines the pane has, for clamping its scroll.
pub fn pane_line_count(state: &ViewState, now: DateTime<Utc>, cols: usize) -> usize {
    if cols < MIN_PANE_COLS {
        return 0;
    }
    build_pane(state, now, cols.saturating_sub(list_width(cols) + PANE_CHROME)).len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::test_entry;

    fn now() -> DateTime<Utc> {
        parse_time("2026-08-15T12:00:00Z").unwrap()
    }

    fn entry(id: &str, inserted_at: &str, title: &str) -> Entry {
        let mut e = test_entry(id, inserted_at);
        e.title = Some(title.into());
        e.published_at = Some("2026-08-15T11:00:00.000Z".into());
        e
    }

    fn with_content(mut e: Entry, html: &str) -> Entry {
        e.content = Some(html.into());
        e
    }

    fn view(items: Vec<Entry>) -> ViewState {
        ViewState {
            selected: (!items.is_empty()).then_some(0),
            items,
            feed_titles: HashMap::from([("1".to_string(), "Example Feed".to_string())]),
            last_ok_at: Some(now()),
            loading: false,
            quick_reads_connected: Some(true),
            ..Default::default()
        }
    }

    fn one() -> Vec<Entry> {
        vec![entry("1", "2026-08-15T11:58:00Z", "Post 1")]
    }

    #[test]
    fn body_interleaves_headings_and_rows() {
        let items = vec![
            entry("3", "2026-08-15T11:58:00Z", "Post 3"),
            entry("2", "2026-08-15T11:57:00Z", "Post 2"),
            entry("1", "2026-08-15T10:00:00Z", "Post 1"),
        ];
        let body = build_body(&view(items), now(), 60);
        assert!(body[0].text.contains("Just now"));
        assert_eq!(
            body.iter().map(|l| l.entry_index).collect::<Vec<_>>(),
            [None, Some(0), Some(1), None, Some(2)]
        );
        assert!(body[3].text.contains("An hour ago"));
        assert_eq!(line_index_of_entry(&body, 2), 4);
    }

    #[test]
    fn rows_carry_title_feed_age_and_seal() {
        let mut v = view(vec![entry("1", "2026-08-15T11:58:00Z", "A Headline")]);
        v.selected = None;
        v.saved_ids.insert("1".into());
        let row = &build_body(&v, now(), 60)[1].text;
        assert!(row.contains("✓ A Headline"));
        assert!(row.contains("Example Feed · 1h"));
    }

    #[test]
    fn frame_fills_the_terminal() {
        let frame = render_frame(&view(one()), now(), 80, 24);
        assert_eq!(frame.len(), 24);
        assert!(frame[0].contains("Birchfeed") && frame[0].contains("Updated just now"));
        assert!(frame[23].contains("esc quit"));
        for (c, r) in [(1, 1), (0, 0), (10, 3), (500, 200)] {
            assert_eq!(render_frame(&view(one()), now(), c, r).len(), r);
        }
    }

    #[test]
    fn save_hint_follows_the_connection() {
        let footer = |c: Option<bool>| {
            let mut v = view(one());
            v.quick_reads_connected = c;
            render_frame(&v, now(), 80, 24)[23].clone()
        };
        assert!(footer(Some(true)).contains("q save"));
        assert!(!footer(Some(false)).contains("q save"));
        assert!(footer(None).contains("q save"));
    }

    #[test]
    fn header_shows_pill_and_status() {
        let mut v = view(one());
        v.pending_count = 3;
        assert!(render_frame(&v, now(), 100, 24)[0].contains("3 new articles"));
        let mut v = view(one());
        v.status = StreamStatus::Offline;
        assert!(render_frame(&v, now(), 80, 24)[0].contains("Offline"));
    }

    #[test]
    fn empty_states_differ() {
        let empty = |has_feeds: bool, folder: bool| {
            let mut v = view(vec![]);
            v.has_feeds = has_feeds;
            v.folder_scoped = folder;
            render_frame(&v, now(), 80, 24).join("\n")
        };
        assert!(empty(false, false).contains("No feeds yet"));
        assert!(empty(true, true).contains("Nothing in this folder yet"));
        assert!(empty(true, false).contains("Nothing yet"));
    }

    #[test]
    fn notice_replaces_hints() {
        let mut v = view(one());
        v.notice = Some("Link copied".into());
        let frame = render_frame(&v, now(), 80, 24);
        assert!(frame[23].contains("Link copied") && !frame[23].contains("esc quit"));
    }

    #[test]
    fn pane_splits_the_frame() {
        let items = vec![with_content(
            entry("1", "2026-08-15T11:58:00Z", "A Headline"),
            "<p>First paragraph of the article.</p><p>Second one.</p>",
        )];
        let mut v = view(items);
        v.pane_open = true;
        let frame = render_frame(&v, now(), 100, 24);
        let joined = frame.join("\n");
        assert!(frame[2].contains('│'));
        for want in ["First paragraph of the article.", "Second one.", "A Headline"] {
            assert!(joined.contains(want), "{want}");
        }
        assert!(frame[23].contains("p close"));
        for line in &frame {
            assert!(string_width(line) <= 100, "{line:?}");
        }
    }

    #[test]
    fn pane_without_content_says_so_and_narrow_terminals_skip_it() {
        let mut v = view(one());
        v.pane_open = true;
        assert!(render_frame(&v, now(), 100, 24).join("\n").contains("No content in the feed"));
        let narrow = render_frame(&v, now(), 60, 24);
        assert!(!narrow[2].contains('│'));
        assert!(narrow[23].contains("p pane"));
    }

    #[test]
    fn pane_scroll_moves_the_article_not_the_list() {
        let paragraphs: String = (0..60).map(|i| format!("<p>Paragraph {i} with some words in it.</p>")).collect();
        let items = vec![
            with_content(entry("2", "2026-08-15T11:58:00Z", "Long Read"), &paragraphs),
            entry("1", "2026-08-15T11:57:00Z", "Second Item"),
        ];
        let mut v = view(items);
        v.pane_open = true;
        let top = render_frame(&v, now(), 100, 24).join("\n");
        v.pane_scroll = 30;
        let scrolled = render_frame(&v, now(), 100, 24).join("\n");
        assert!(top.contains("Paragraph 0 ") && !scrolled.contains("Paragraph 0 "));
        assert!(scrolled.contains("Second Item"));
        assert!(pane_line_count(&v, now(), 100) > 60);
    }

    #[test]
    fn fresh_mark_and_full_width_selection() {
        let items = vec![
            entry("2", "2026-08-15T11:58:00Z", "Selected One"),
            entry("1", "2026-08-15T11:57:00Z", "Fresh One"),
        ];
        let mut v = view(items);
        v.fresh_ids.insert("1".into());
        let body = build_body(&v, now(), 60);
        assert_eq!(string_width(&body[1].text), 60);
        assert!(body[1].text.contains("Selected One"));
        assert!(body[2].text.starts_with("● "));
    }

    #[test]
    fn connecting_spinner_and_scroll_thumb() {
        let mut v = view(vec![]);
        v.loading = true;
        v.last_ok_at = None;
        let header = &render_frame(&v, now(), 80, 24)[0];
        assert!(header.contains("Connecting") && header.contains('⠋') && !header.contains('●'));

        let long: String = (0..80).map(|i| format!("<p>Paragraph {i} filler words here.</p>")).collect();
        let mut v = view(vec![with_content(entry("1", "2026-08-15T11:58:00Z", "T"), &long)]);
        v.pane_open = true;
        assert!(render_frame(&v, now(), 100, 24).iter().any(|l| l.contains('▐')));
        let mut v = view(vec![with_content(entry("1", "2026-08-15T11:58:00Z", "T"), "<p>Brief.</p>")]);
        v.pane_open = true;
        assert!(!render_frame(&v, now(), 100, 24).iter().any(|l| l.contains('▐')));
    }
}
