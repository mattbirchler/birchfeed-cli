// The live stream: wiring between the poller, the pacer, the model, and the
// terminal. Decisions live in model.ts/pace.ts/poll.ts; this file owns the
// screen, the keyboard, and the state they share.
import type { Flags } from './cli.ts';
import type { Client } from './api.ts';
import type { Entry } from './types.ts';
import { STREAM_PAGE, STREAM_CAP, mergeStream, newestId, statusFor } from './model.ts';
import { startPolling, type Poller } from './poll.ts';
import { createPacer, type Pacer } from './pace.ts';
import { renderFrame, buildBody, lineIndexOfEntry, paneLineCount, MIN_PANE_COLS, type ViewState } from './render.ts';
import { ALT_SCREEN_ON, ALT_SCREEN_OFF, HOME, CLEAR_LINE, CLEAR_BELOW } from './ansi.ts';
import { openUrl, copyToClipboard } from './platform.ts';
import { saveErrorText, NOT_CONNECTED, NOT_CONFIGURED } from './quickreads.ts';
import type { QuickReadsStatus } from './api.ts';

// Faster than the web reader's 90s, because this view exists to feel current.
// The feeds themselves are fetched on the server's own cadence, so this is the
// ceiling on freshness rather than the floor.
const POLL_MS = 30_000;
// How often the header's "Updated 2m ago" and the bucket headings are redrawn.
const RETICK_MS = 15_000;
// How long a footer notice (copied, saved, failed) stays before the hints return.
const NOTICE_MS = 4_000;
// How long a new arrival wears its green mark before settling into the list.
const FRESH_MS = 4_000;
// Spinner cadence while connecting or reconnecting. Runs only then; a live
// stream repaints on its own slower clock.
const SPIN_MS = 120;

export async function runLive(client: Client, flags: Flags): Promise<number> {
  if (!process.stdout.isTTY || !process.stdin.isTTY) {
    process.stderr.write('The live stream needs a terminal. Use --once, --json, or --plain in a pipe.\n');
    return 2;
  }

  const state: ViewState = {
    items: [],
    feedTitles: new Map(),
    selected: -1,
    scroll: 0,
    pendingCount: 0,
    status: 'live',
    lastOkAt: null,
    folderScoped: flags.folder !== null,
    hasFeeds: true,
    loading: true,
    savedIds: new Set(),
    notice: null,
    paneOpen: flags.pane,
    paneScroll: 0,
    quickReadsConnected: null,
    freshIds: new Set(),
    spin: 0,
  };
  const folderId = flags.folder ?? undefined;

  // Arrivals held back while the reader is scrolled away from the top,
  // oldest first (the order the pacer hands them back in).
  let pending: Entry[] = [];
  // The highest id ever fetched, queued or shown. The poll asks "anything
  // above this?", so it must count entries still sitting in the pacer or in
  // `pending`, not just what is on screen.
  let knownNewest: string | null = null;
  let failures = 0;
  // The startup answer from /v1/integrations/quickreads, or null if it never
  // came. Read by the save key to explain itself without a network round trip.
  let qrStatus: QuickReadsStatus | null = null;
  // Until the first navigation key, the selection follows the newest article,
  // which is what someone who is only watching wants highlighted.
  let interacted = false;
  let noticeTimer: NodeJS.Timeout | null = null;

  const cols = () => process.stdout.columns ?? 80;
  const rows = () => process.stdout.rows ?? 24;
  const bodyHeight = () => Math.max(1, rows() - 4);

  // The pane's scroll belongs to one article; a new selection starts at its top.
  let paneSelectedId: string | undefined;
  let spinTimer: NodeJS.Timeout | null = null;

  function paint(): void {
    state.pendingCount = pending.length + pacer.size();
    state.status = statusFor(failures);
    const currentId = state.selected >= 0 ? state.items[state.selected]?.id : undefined;
    if (currentId !== paneSelectedId) {
      paneSelectedId = currentId;
      state.paneScroll = 0;
    }
    const frame = renderFrame(state, new Date(), cols(), rows());
    process.stdout.write(HOME + frame.map((l) => l + CLEAR_LINE).join('\r\n') + CLEAR_BELOW);
    ensureSpinner();
  }

  // The spinner exists only while something is genuinely in motion; a live
  // stream must not burn a repaint every 120ms for a static dot.
  function ensureSpinner(): void {
    const busy = state.loading || state.status === 'reconnecting';
    if (busy && spinTimer === null) {
      spinTimer = setInterval(() => { state.spin += 1; paint(); }, SPIN_MS);
    } else if (!busy && spinTimer !== null) {
      clearInterval(spinTimer);
      spinTimer = null;
    }
  }

  // A new arrival wears its mark for a few seconds, then settles. The timer is
  // unref'd so a quit never waits on a cooling row.
  function markFresh(id: string): void {
    state.freshIds.add(id);
    setTimeout(() => {
      if (state.freshIds.delete(id)) paint();
    }, FRESH_MS).unref();
  }

  function notice(text: string): void {
    state.notice = text;
    if (noticeTimer !== null) clearTimeout(noticeTimer);
    noticeTimer = setTimeout(() => { state.notice = null; paint(); }, NOTICE_MS);
    paint();
  }

  // Keep the selected entry inside the visible body. Scrolling is in body-line
  // units (headings included), which is also what "at the top" means.
  function scrollToSelection(): void {
    const body = buildBody(state, new Date(), cols());
    const line = lineIndexOfEntry(body, state.selected);
    if (line < state.scroll) state.scroll = line;
    else if (line >= state.scroll + bodyHeight()) state.scroll = line - bodyHeight() + 1;
    if (state.scroll <= 1) state.scroll = 0; // the first heading rides along with the top row
  }

  const pacer: Pacer = createPacer<NodeJS.Timeout>({
    release(e) {
      state.items = [e, ...state.items].slice(0, STREAM_CAP);
      if (interacted && state.selected >= 0) state.selected += 1; // stay on the same article
      else state.selected = 0;
      if (state.selected >= state.items.length) state.selected = state.items.length - 1;
      markFresh(e.id);
      paint();
    },
    ready: () => state.scroll === 0,
    hold(remaining) {
      pending.push(...remaining);
      paint();
    },
    setTimer: (fn, ms) => setTimeout(fn, ms),
    clearTimer: (t) => clearTimeout(t),
  });

  // Fold a batch in directly, bypassing the pacer: the initial page, a gap
  // rebuild, and the catch-up key all land as one repaint.
  function adopt(items: Entry[]): void {
    const selectedId = interacted && state.selected >= 0 ? state.items[state.selected]?.id : undefined;
    state.items = items;
    const idx = selectedId === undefined ? -1 : items.findIndex((e) => e.id === selectedId);
    state.selected = idx >= 0 ? idx : (items.length > 0 ? 0 : -1);
    paint();
  }

  async function tick(): Promise<void> {
    try {
      if (knownNewest === null) {
        const [health, page, qr] = await Promise.all([
          client.feedHealth(),
          client.entries({ limit: STREAM_PAGE, folderId }),
          // A failed status check must not keep the stream from starting; it
          // resolves to "unknown" and the server settles it on the first save.
          client.quickReadsStatus().catch(() => null),
        ]);
        qrStatus = qr;
        state.quickReadsConnected = qr === null ? null : qr.available && qr.connected;
        state.feedTitles = new Map(health.map((f) => [f.feedId, f.title]));
        state.hasFeeds = health.length > 0;
        knownNewest = newestId(page.items);
        state.loading = false;
        adopt(page.items);
      } else {
        const count = await client.newCount(knownNewest, folderId);
        if (count > 0) {
          const page = await client.entries({ limit: STREAM_PAGE, after: knownNewest, folderId });
          const top = newestId(page.items);
          if (top !== null && (knownNewest === null || BigInt(top) > BigInt(knownNewest))) knownNewest = top;
          const result = mergeStream(state.items, page.items);
          if (result.rebuilt) {
            // The list was replaced around a gap; whatever the pacer or the
            // pill was holding belongs to the world before the gap.
            pacer.drain();
            pending = [];
            adopt(result.items);
          } else {
            pacer.enqueue(result.added);
          }
        }
      }
      failures = 0;
      state.lastOkAt = new Date();
      paint();
    } catch (err) {
      failures += 1;
      paint();
      throw err; // the poller reads a rejection as "back off"
    }
  }

  return new Promise<number>((resolve) => {
    let poller: Poller | null = null;
    let reticker: NodeJS.Timeout | null = null;

    const teardown = (code: number) => {
      poller?.stop();
      if (reticker !== null) clearInterval(reticker);
      if (noticeTimer !== null) clearTimeout(noticeTimer);
      if (spinTimer !== null) clearInterval(spinTimer);
      pacer.drain();
      process.stdin.off('data', onKey);
      process.stdin.setRawMode(false);
      process.stdin.pause();
      // Hand the tab title back before leaving the alt screen.
      process.stdout.write('\x1b]0;\x07');
      process.stdout.write(ALT_SCREEN_OFF);
      resolve(code);
    };

    // Page the reading pane by nearly a screen; the one-line overlap keeps the
    // reader oriented across the jump.
    const scrollPane = (direction: 1 | -1) => {
      if (!state.paneOpen || cols() < MIN_PANE_COLS) return;
      const page = Math.max(1, bodyHeight() - 1);
      const max = Math.max(0, paneLineCount(state, new Date(), cols()) - bodyHeight());
      state.paneScroll = Math.min(max, Math.max(0, state.paneScroll + direction * page));
      paint();
    };

    const moveSelection = (delta: number) => {
      if (state.items.length === 0) return;
      interacted = true;
      state.selected = Math.min(state.items.length - 1, Math.max(0, state.selected + delta));
      scrollToSelection();
      paint();
    };

    const catchUp = () => {
      interacted = false;
      state.scroll = 0;
      const held = [...pending, ...pacer.drain()];
      pending = [];
      if (held.length > 0) adopt(mergeStream(state.items, held).items);
      else { state.selected = state.items.length > 0 ? 0 : -1; paint(); }
    };

    const selectedEntry = () => (state.selected >= 0 ? state.items[state.selected] : undefined);

    const onKey = (chunk: Buffer) => {
      const key = chunk.toString('utf8');
      // A bare escape byte is the Esc key; sequences like arrows arrive as
      // longer chunks and never match this.
      if (key === '\x03' || key === '\x1b') return teardown(0);
      if (key === '\x1b[A' || key === 'k') return moveSelection(-1);
      if (key === '\x1b[B' || key === 'j') return moveSelection(1);
      if (key === 'g' || key === '\x1b[H') return catchUp();
      if (key === 'r') return poller?.tickNow();
      if (key === 'p') {
        if (!state.paneOpen && cols() < MIN_PANE_COLS) {
          return notice(`The pane needs ${MIN_PANE_COLS} columns; this terminal has ${cols()}.`);
        }
        state.paneOpen = !state.paneOpen;
        state.paneScroll = 0;
        return paint();
      }
      if (key === ' ' || key === '\x1b[6~') return scrollPane(1);
      if (key === 'b' || key === '\x1b[5~') return scrollPane(-1);
      if (key === '\r' || key === '\n') {
        const e = selectedEntry();
        if (!e) return;
        if (e.url === null) return notice('This entry has no link.');
        openUrl(e.url);
        return notice('Opened in your browser.');
      }
      if (key === 'c') {
        const e = selectedEntry();
        if (!e) return;
        if (e.url === null) return notice('This entry has no link.');
        // OSC 52 has already gone out either way; only a confirming binary
        // lets us claim success out loud.
        return notice(copyToClipboard(e.url)
          ? 'Link copied.'
          : 'Sent to the terminal clipboard (install wl-clipboard or xclip to be sure).');
      }
      // q matches the web stream's save shortcut; s stays as the alias this
      // CLI shipped with.
      if (key === 'q' || key === 's') return saveSelected();
    };

    // Saves in flight, so a held-down s cannot send the same entry twice. The
    // id stays in savedIds on success, which is what seals the row.
    const saving = new Set<string>();
    const saveSelected = () => {
      const e = selectedEntry();
      if (!e) return;
      // What the startup status check already knows, it says without a round
      // trip. An unknown status lets the request through: the server answers
      // with the same codes and the same sentences.
      if (qrStatus !== null && !qrStatus.available) return notice(NOT_CONFIGURED);
      if (qrStatus !== null && !qrStatus.connected) return notice(NOT_CONNECTED);
      if (state.savedIds.has(e.id)) return notice('Already saved to Quick Reads.');
      if (saving.has(e.id)) return;
      saving.add(e.id);
      notice('Saving to Quick Reads…');
      client.saveToQuickReads(e.id).then(
        (result) => {
          saving.delete(e.id);
          state.savedIds.add(e.id);
          notice(result.alreadySaved ? 'Already saved to Quick Reads.' : 'Saved to Quick Reads.');
        },
        (err) => {
          saving.delete(e.id);
          notice(saveErrorText(err));
        },
      );
    };

    process.stdout.write(ALT_SCREEN_ON);
    // Name the tab while the stream owns it.
    process.stdout.write('\x1b]0;birchfeed\x07');
    process.stdin.setRawMode(true);
    process.stdin.resume();
    process.stdin.on('data', onKey);
    process.stdout.on('resize', () => { scrollToSelection(); paint(); });

    paint();
    poller = startPolling({ intervalMs: POLL_MS, onTick: tick });
    poller.tickNow();
    reticker = setInterval(paint, RETICK_MS);
  });
}
