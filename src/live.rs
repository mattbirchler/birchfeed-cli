//! The live stream: wiring between the poller, the pacer, the model, and the
//! terminal. Decisions live in model.rs, pace.rs and poll.rs; this file owns
//! the screen, the keyboard, and the state they share.
//!
//! One thread owns all state and the screen. Network requests run on worker
//! threads and report back over a channel, and every timer in the TypeScript
//! version (poll, pacing, notices, fresh marks, spinner, retick) is a deadline
//! the loop waits on, so nothing ever races the renderer.

use std::collections::HashSet;
use std::io::{self, BufWriter, IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use chrono::Utc;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::terminal;

use crate::ansi::{ALT_SCREEN_OFF, ALT_SCREEN_ON, CLEAR_BELOW, CLEAR_LINE, HOME};
use crate::api::{ApiError, Client};
use crate::cli::Flags;
use crate::model::{STREAM_CAP, STREAM_PAGE, StreamStatus, merge_stream, newest_id, status_for};
use crate::pace::{ARRIVAL_MS, PaceEvent, Pacer};
use crate::platform::{copy_to_clipboard, open_url};
use crate::poll::{DEFAULT_MAX_INTERVAL_MS, Poller};
use crate::quickreads::{NOT_CONFIGURED, NOT_CONNECTED, save_error_text};
use crate::render::{MIN_PANE_COLS, ViewState, build_body, line_index_of_entry, pane_line_count, render_frame};
use crate::types::{EntriesPage, Entry, FeedHealthRow, QuickReadsSave, QuickReadsStatus, cmp_ids};

/// Faster than the web reader's 90s, because this view exists to feel current.
const POLL_MS: u64 = 30_000;
/// How often the header's "Updated 2m ago" and the bucket headings are redrawn.
const RETICK: Duration = Duration::from_secs(15);
/// How long a footer notice stays before the hints return.
const NOTICE: Duration = Duration::from_secs(4);
/// How long a new arrival wears its green mark.
const FRESH: Duration = Duration::from_secs(4);
/// Spinner cadence. Runs only while connecting or reconnecting.
const SPIN: Duration = Duration::from_millis(120);
/// The longest the loop sleeps without checking signals and the channel.
const MAX_WAIT: Duration = Duration::from_millis(100);

type InitialData = (Vec<FeedHealthRow>, EntriesPage, Option<QuickReadsStatus>);

enum Msg {
    Initial(Result<InitialData, ApiError>),
    /// None means the cheap count said nothing was new.
    Poll(Result<Option<EntriesPage>, ApiError>),
    Saved(String, Result<QuickReadsSave, ApiError>),
}

/// Hands the terminal back however the stream exits, panics included.
struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> io::Result<TerminalGuard> {
        let mut out = io::stdout();
        // Name the tab while the stream owns it.
        write!(out, "{ALT_SCREEN_ON}\x1b]0;birchfeed\x07")?;
        out.flush()?;
        terminal::enable_raw_mode()?;
        Ok(TerminalGuard)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
        let mut out = io::stdout();
        // Hand the tab title back before leaving the alt screen.
        let _ = write!(out, "\x1b]0;\x07{ALT_SCREEN_OFF}");
        let _ = out.flush();
    }
}

struct Live {
    client: Arc<Client>,
    folder: Option<String>,
    tx: Sender<Msg>,
    start: Instant,
    state: ViewState,
    /// Arrivals held back while the reader is scrolled away from the top,
    /// oldest first.
    pending: Vec<Entry>,
    /// The highest id ever fetched, queued or shown. The poll asks "anything
    /// above this?", so it must count entries still waiting, not just what is
    /// on screen.
    known_newest: Option<String>,
    failures: u32,
    qr_status: Option<QuickReadsStatus>,
    /// Until the first navigation key, the selection follows the newest
    /// article, which is what someone only watching wants highlighted.
    interacted: bool,
    poller: Poller,
    pacer: Pacer,
    notice_until: Option<Instant>,
    fresh_until: Vec<(String, Instant)>,
    next_spin: Option<Instant>,
    next_retick: Instant,
    /// The pane's scroll belongs to one article; a new selection starts at its top.
    pane_selected_id: Option<String>,
    /// Saves in flight, so a held-down key cannot send the same entry twice.
    saving: HashSet<String>,
    dirty: bool,
}

fn size() -> (usize, usize) {
    match terminal::size() {
        Ok((c, r)) if c > 0 && r > 0 => (c as usize, r as usize),
        _ => (80, 24),
    }
}

impl Live {
    fn now_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    fn cols(&self) -> usize {
        size().0
    }

    fn body_height(&self) -> usize {
        size().1.saturating_sub(4).max(1)
    }

    fn paint(&mut self, out: &mut impl Write) -> io::Result<()> {
        self.dirty = false;
        self.state.pending_count = self.pending.len() + self.pacer.size();
        self.state.status = status_for(self.failures);
        let current = self.state.selected.and_then(|i| self.state.items.get(i)).map(|e| e.id.clone());
        if current != self.pane_selected_id {
            self.pane_selected_id = current;
            self.state.pane_scroll = 0;
        }
        let (cols, rows) = size();
        let frame = render_frame(&self.state, Utc::now(), cols, rows);
        write!(out, "{HOME}")?;
        for (i, line) in frame.iter().enumerate() {
            if i > 0 {
                out.write_all(b"\r\n")?;
            }
            write!(out, "{line}{CLEAR_LINE}")?;
        }
        write!(out, "{CLEAR_BELOW}")?;
        out.flush()?;

        // The spinner exists only while something is genuinely in motion; a
        // live stream must not burn a repaint every 120ms for a static dot.
        let busy = self.state.loading || self.state.status == StreamStatus::Reconnecting;
        if !busy {
            self.next_spin = None;
        } else if self.next_spin.is_none() {
            self.next_spin = Some(Instant::now() + SPIN);
        }
        Ok(())
    }

    fn notice(&mut self, text: &str) {
        self.state.notice = Some(text.to_string());
        self.notice_until = Some(Instant::now() + NOTICE);
        self.dirty = true;
    }

    fn start_tick(&self) {
        let client = Arc::clone(&self.client);
        let folder = self.folder.clone();
        let tx = self.tx.clone();
        let Some(since) = self.known_newest.clone() else {
            thread::spawn(move || {
                let f = folder.as_deref();
                // All three at once. A failed Quick Reads status check must not
                // keep the stream from starting: it resolves to "unknown" and
                // the server settles it on the first save.
                let result = thread::scope(|s| {
                    let health = s.spawn(|| client.feed_health());
                    let qr = s.spawn(|| client.quick_reads_status().ok());
                    let page = client.entries(STREAM_PAGE, None, f);
                    let health = health.join().expect("feed-health thread");
                    let qr = qr.join().expect("quick reads thread");
                    Ok((health?, page?, qr))
                });
                let _ = tx.send(Msg::Initial(result));
            });
            return;
        };
        thread::spawn(move || {
            let f = folder.as_deref();
            let result = client.new_count(&since, f).and_then(|count| {
                if count == 0 { Ok(None) } else { client.entries(STREAM_PAGE, Some(&since), f).map(Some) }
            });
            let _ = tx.send(Msg::Poll(result));
        });
    }

    /// Fold a batch in directly, bypassing the pacer: the initial page, a gap
    /// rebuild, and the catch-up key all land as one repaint.
    fn adopt(&mut self, items: Vec<Entry>) {
        let selected_id = if self.interacted {
            self.state.selected.and_then(|i| self.state.items.get(i)).map(|e| e.id.clone())
        } else {
            None
        };
        let idx = selected_id.and_then(|id| items.iter().position(|e| e.id == id));
        self.state.selected = idx.or(if items.is_empty() { None } else { Some(0) });
        self.state.items = items;
        self.dirty = true;
    }

    fn apply_pace(&mut self, event: Option<PaceEvent>) {
        match event {
            Some(PaceEvent::Release(e)) => {
                let id = e.id.clone();
                self.state.items.insert(0, e);
                self.state.items.truncate(STREAM_CAP);
                // Stay on the same article once the reader has moved.
                let next = match self.state.selected {
                    Some(i) if self.interacted => i + 1,
                    _ => 0,
                };
                self.state.selected = Some(next.min(self.state.items.len() - 1));
                self.state.fresh_ids.insert(id.clone());
                self.fresh_until.push((id, Instant::now() + FRESH));
                self.dirty = true;
            }
            Some(PaceEvent::Hold(rest)) => {
                self.pending.extend(rest);
                self.dirty = true;
            }
            None => {}
        }
    }

    fn on_message(&mut self, msg: Msg) {
        let now = self.now_ms();
        let ok = match msg {
            Msg::Saved(id, result) => {
                self.saving.remove(&id);
                match result {
                    Ok(r) => {
                        self.state.saved_ids.insert(id);
                        self.notice(if r.already_saved { "Already saved to Quick Reads." } else { "Saved to Quick Reads." });
                    }
                    Err(e) => self.notice(save_error_text(&e)),
                }
                return;
            }
            Msg::Initial(Ok((health, page, qr))) => {
                self.state.quick_reads_connected = qr.as_ref().map(|q| q.available && q.connected);
                self.qr_status = qr;
                self.state.has_feeds = !health.is_empty();
                self.state.feed_titles = health.into_iter().map(|f| (f.feed_id, f.title)).collect();
                self.known_newest = newest_id(&page.items);
                self.state.loading = false;
                self.adopt(page.items);
                true
            }
            Msg::Poll(Ok(Some(page))) => {
                if let Some(top) = newest_id(&page.items) {
                    if self.known_newest.as_deref().is_none_or(|k| cmp_ids(&top, k).is_gt()) {
                        self.known_newest = Some(top);
                    }
                }
                let result = merge_stream(&self.state.items, &page.items);
                if result.rebuilt {
                    // The list was replaced around a gap; whatever the pacer or
                    // the pill was holding belongs to the world before the gap.
                    self.pacer.drain();
                    self.pending.clear();
                    self.adopt(result.items);
                } else {
                    let ready = self.state.scroll == 0;
                    let event = self.pacer.enqueue(result.added, now, ready);
                    self.apply_pace(event);
                }
                true
            }
            Msg::Poll(Ok(None)) => true,
            Msg::Initial(Err(_)) | Msg::Poll(Err(_)) => false,
        };
        if ok {
            self.failures = 0;
            self.state.last_ok_at = Some(Utc::now());
        } else {
            self.failures += 1;
        }
        self.dirty = true;
        // A failure is how the poller learns to back off.
        if self.poller.on_done(ok, now) {
            self.start_tick();
        }
    }

    /// Keep the selected entry inside the visible body. Scrolling is in
    /// body-line units (headings included), which is what "at the top" means.
    fn scroll_to_selection(&mut self) {
        let Some(sel) = self.state.selected else { return };
        let body = build_body(&self.state, Utc::now(), self.cols());
        let line = line_index_of_entry(&body, sel);
        let height = self.body_height();
        if line < self.state.scroll {
            self.state.scroll = line;
        } else if line >= self.state.scroll + height {
            self.state.scroll = line + 1 - height;
        }
        // The first heading rides along with the top row.
        if self.state.scroll <= 1 {
            self.state.scroll = 0;
        }
    }

    fn move_selection(&mut self, delta: isize) {
        if self.state.items.is_empty() {
            return;
        }
        self.interacted = true;
        let last = self.state.items.len() as isize - 1;
        let cur = self.state.selected.unwrap_or(0) as isize;
        self.state.selected = Some((cur + delta).clamp(0, last) as usize);
        self.scroll_to_selection();
        self.dirty = true;
    }

    /// Page the reading pane by nearly a screen; the one-line overlap keeps the
    /// reader oriented across the jump.
    fn scroll_pane(&mut self, down: bool) {
        let cols = self.cols();
        if !self.state.pane_open || cols < MIN_PANE_COLS {
            return;
        }
        let height = self.body_height();
        let page = height.saturating_sub(1).max(1);
        let max = pane_line_count(&self.state, Utc::now(), cols).saturating_sub(height);
        self.state.pane_scroll =
            if down { (self.state.pane_scroll + page).min(max) } else { self.state.pane_scroll.saturating_sub(page) };
        self.dirty = true;
    }

    fn catch_up(&mut self) {
        self.interacted = false;
        self.state.scroll = 0;
        let mut held = std::mem::take(&mut self.pending);
        held.extend(self.pacer.drain());
        if held.is_empty() {
            self.state.selected = if self.state.items.is_empty() { None } else { Some(0) };
            self.dirty = true;
        } else {
            let merged = merge_stream(&self.state.items, &held).items;
            self.adopt(merged);
        }
    }

    fn selected_entry(&self) -> Option<&Entry> {
        self.state.selected.and_then(|i| self.state.items.get(i))
    }

    fn save_selected(&mut self) {
        let Some(e) = self.selected_entry() else { return };
        let id = e.id.clone();
        // What the startup check already knows, it says without a round trip.
        // An unknown status lets the request through: the server answers with
        // the same codes and the same sentences.
        if let Some(qr) = &self.qr_status {
            if !qr.available {
                return self.notice(NOT_CONFIGURED);
            }
            if !qr.connected {
                return self.notice(NOT_CONNECTED);
            }
        }
        if self.state.saved_ids.contains(&id) {
            return self.notice("Already saved to Quick Reads.");
        }
        if !self.saving.insert(id.clone()) {
            return;
        }
        self.notice("Saving to Quick Reads…");
        let client = Arc::clone(&self.client);
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = client.save_to_quick_reads(&id);
            let _ = tx.send(Msg::Saved(id, result));
        });
    }

    /// Returns false when the key means quit.
    fn on_key(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('c') if ctrl => return false,
            KeyCode::Esc => return false,
            KeyCode::Up | KeyCode::Char('k') => self.move_selection(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_selection(1),
            KeyCode::Char('g') | KeyCode::Home => self.catch_up(),
            KeyCode::Char('r') => {
                if self.poller.tick_now(self.now_ms()) {
                    self.start_tick();
                }
            }
            KeyCode::Char('p') => {
                let cols = self.cols();
                if !self.state.pane_open && cols < MIN_PANE_COLS {
                    self.notice(&format!("The pane needs {MIN_PANE_COLS} columns; this terminal has {cols}."));
                } else {
                    self.state.pane_open = !self.state.pane_open;
                    self.state.pane_scroll = 0;
                    self.dirty = true;
                }
            }
            KeyCode::Char(' ') | KeyCode::PageDown => self.scroll_pane(true),
            KeyCode::Char('b') | KeyCode::PageUp => self.scroll_pane(false),
            KeyCode::Enter => match self.selected_entry().map(|e| e.url.clone()) {
                None => {}
                Some(None) => self.notice("This entry has no link."),
                Some(Some(url)) => {
                    open_url(&url);
                    self.notice("Opened in your browser.");
                }
            },
            KeyCode::Char('c') => match self.selected_entry().map(|e| e.url.clone()) {
                None => {}
                Some(None) => self.notice("This entry has no link."),
                // OSC 52 has gone out either way; only a confirming binary
                // lets us claim success out loud.
                Some(Some(url)) => self.notice(if copy_to_clipboard(&url) {
                    "Link copied."
                } else {
                    "Sent to the terminal clipboard (install wl-clipboard or xclip to be sure)."
                }),
            },
            // q matches the web stream's save shortcut; s stays as the alias
            // this CLI shipped with.
            KeyCode::Char('q') | KeyCode::Char('s') => self.save_selected(),
            _ => {}
        }
        true
    }

    /// Fire whatever timers are due.
    fn on_timers(&mut self) {
        let now = Instant::now();
        let ms = self.now_ms();

        if self.poller.on_timer(ms) {
            self.start_tick();
        }
        let ready = self.state.scroll == 0;
        let event = self.pacer.on_timer(ms, ready);
        self.apply_pace(event);

        if self.notice_until.is_some_and(|t| t <= now) {
            self.notice_until = None;
            self.state.notice = None;
            self.dirty = true;
        }
        let before = self.fresh_until.len();
        let fresh_ids = &mut self.state.fresh_ids;
        self.fresh_until.retain(|(id, until)| {
            let keep = *until > now;
            if !keep {
                fresh_ids.remove(id);
            }
            keep
        });
        if self.fresh_until.len() != before {
            self.dirty = true;
        }
        if self.next_spin.is_some_and(|t| t <= now) {
            self.state.spin += 1;
            self.next_spin = Some(now + SPIN);
            self.dirty = true;
        }
        if self.next_retick <= now {
            self.next_retick = now + RETICK;
            self.dirty = true;
        }
    }

    /// How long the loop may sleep before the next timer is due.
    fn wait(&self) -> Duration {
        let now = Instant::now();
        let ms = self.now_ms();
        let in_ms = |d: Option<u64>| d.map(|at| Duration::from_millis(at.saturating_sub(ms)));
        [
            in_ms(self.poller.deadline()),
            in_ms(self.pacer.deadline()),
            self.notice_until.map(|t| t.saturating_duration_since(now)),
            self.fresh_until.iter().map(|(_, t)| t.saturating_duration_since(now)).min(),
            self.next_spin.map(|t| t.saturating_duration_since(now)),
            Some(self.next_retick.saturating_duration_since(now)),
        ]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(MAX_WAIT)
        .min(MAX_WAIT)
    }
}

pub fn run_live(client: Client, flags: &Flags) -> Result<i32, ApiError> {
    if !io::stdout().is_terminal() || !io::stdin().is_terminal() {
        eprintln!("The live stream needs a terminal. Use --once, --json, or --plain in a pipe.");
        return Ok(2);
    }

    // Raw mode turns ^C into a key, but SIGTERM and SIGHUP still need to hand
    // the terminal back, so they only set a flag the loop checks.
    let stop = Arc::new(AtomicBool::new(false));
    for sig in [signal_hook::consts::SIGTERM, signal_hook::consts::SIGHUP, signal_hook::consts::SIGINT] {
        let _ = signal_hook::flag::register(sig, Arc::clone(&stop));
    }

    let (tx, rx): (Sender<Msg>, Receiver<Msg>) = mpsc::channel();
    let start = Instant::now();
    let mut live = Live {
        client: Arc::new(client),
        folder: flags.folder.clone(),
        tx,
        start,
        state: ViewState { pane_open: flags.pane, folder_scoped: flags.folder.is_some(), ..Default::default() },
        pending: vec![],
        known_newest: None,
        failures: 0,
        qr_status: None,
        interacted: false,
        poller: Poller::new(POLL_MS, DEFAULT_MAX_INTERVAL_MS, 0),
        pacer: Pacer::new(ARRIVAL_MS),
        notice_until: None,
        fresh_until: vec![],
        next_spin: None,
        next_retick: start + RETICK,
        pane_selected_id: None,
        saving: HashSet::new(),
        dirty: true,
    };

    let guard = TerminalGuard::enter().map_err(io_err)?;
    let mut out = BufWriter::new(io::stdout());
    live.paint(&mut out).map_err(io_err)?;
    if live.poller.tick_now(0) {
        live.start_tick();
    }

    loop {
        if stop.load(Ordering::Relaxed) {
            drop(out);
            drop(guard);
            std::process::exit(130);
        }
        while let Ok(msg) = rx.try_recv() {
            live.on_message(msg);
        }
        live.on_timers();
        if live.dirty {
            live.paint(&mut out).map_err(io_err)?;
        }

        if event::poll(live.wait()).map_err(io_err)? {
            match event::read().map_err(io_err)? {
                Event::Key(k) if k.kind != KeyEventKind::Release => {
                    if !live.on_key(k) {
                        break;
                    }
                }
                Event::Resize(..) => {
                    live.scroll_to_selection();
                    live.dirty = true;
                }
                _ => {}
            }
            if live.dirty {
                live.paint(&mut out).map_err(io_err)?;
            }
        }
    }

    live.poller.stop();
    drop(out);
    drop(guard);
    Ok(0)
}

fn io_err(e: io::Error) -> ApiError {
    ApiError { kind: crate::api::ApiErrorKind::Network, code: None, message: e.to_string() }
}
