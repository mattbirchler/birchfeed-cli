// Painting only. Every decision about what is on screen (what is held, what is
// pending, what counts as new) already happened in model.ts and live.ts; this
// file turns that state into lines of styled text. Kept pure — state in, lines
// out — so the tests can assert a whole frame without a terminal.
//
// The visual language is Birchfeed's own: no accent colour, hierarchy carried
// by ink weight (default ink, ink2, ink3) and hairline rules, with colour
// reserved for meaning — the status dot, the star-gold seal, a fresh arrival's
// brief green mark.
import type { Entry } from './types.ts';
import type { StreamStatus } from './model.ts';
import { bucketFor, freshness, pendingLabel, emptyLead, STATUS_TEXT } from './model.ts';
import { compactTime } from './format.ts';
import { htmlToText, wrapText } from './html.ts';
import { bold, reverse, ink2, ink3, ok, warn, err, star, truncate, padEnd, stringWidth } from './ansi.ts';

// The narrowest terminal the reading pane makes sense in: below this the list
// alone gets everything and the p key says why.
export const MIN_PANE_COLS = 70;

// While something is in motion (connecting, reconnecting) the status dot gives
// way to a spinner. The frame index comes from the controller so this stays a
// pure function of state.
const SPINNER = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

export interface ViewState {
  items: Entry[];
  feedTitles: Map<string, string>;
  // Index into items, or -1 while the list is empty.
  selected: number;
  // First visible body line. 0 means "at the top", which is what lets new
  // arrivals insert without moving what is being read.
  scroll: number;
  pendingCount: number;
  status: StreamStatus;
  lastOkAt: Date | null;
  folderScoped: boolean;
  hasFeeds: boolean;
  loading: boolean;
  savedIds: Set<string>;
  // A transient sentence (copied, saved, could not save) shown in the footer
  // until the next keypress or repaint clears it.
  notice: string | null;
  // The reading pane: article text beside the list. Off is the stream's pure
  // form; on is for terminals wide enough to earn it.
  paneOpen: boolean;
  // First visible pane line, reset whenever the selection changes.
  paneScroll: number;
  // Whether this account has Quick Reads connected, from the status endpoint
  // at startup. Null means the check has not answered (or failed), in which
  // case the save key stays visible and the server has the final word.
  quickReadsConnected: boolean | null;
  // Entries that just landed, still wearing their arrival mark. The
  // controller retires ids after a few seconds.
  freshIds: Set<string>;
  // Spinner frame counter, advanced by the controller only while something is
  // actually in motion.
  spin: number;
}

export interface BodyLine {
  text: string;
  // Which entry this line is, or null for a heading.
  entryIndex: number | null;
}

const DOT_COLOR: Record<StreamStatus, (s: string) => string> = {
  live: ok,
  reconnecting: warn,
  offline: err,
};

/** The flattened body: bucket headings interleaved with entry rows, unstyled widths respected. */
export function buildBody(state: ViewState, now: Date, cols: number): BodyLine[] {
  const lines: BodyLine[] = [];
  let run: string | null = null;
  for (let i = 0; i < state.items.length; i++) {
    const e = state.items[i]!;
    const bucket = bucketFor(new Date(e.insertedAt), now);
    if (bucket.key !== run) {
      run = bucket.key;
      // The label sits a shade above its rule, the way the web reader's
      // section titles sit above their hairlines.
      const lead = '─ ';
      const rule = ' ' + '─'.repeat(Math.max(0, cols - stringWidth(lead) - stringWidth(bucket.label) - 2));
      const pad = ' '.repeat(Math.max(0, cols - stringWidth(lead + bucket.label + rule)));
      lines.push({ text: `${ink3(lead)}${ink2(bucket.label)}${ink3(rule)}${pad}`, entryIndex: null });
    }
    lines.push({ text: entryRow(state, e, i === state.selected, now, cols), entryIndex: i });
  }
  return lines;
}

function entryRow(state: ViewState, e: Entry, selected: boolean, now: Date, cols: number): string {
  const title = e.title?.trim() || '(untitled)';
  const feed = state.feedTitles.get(e.feedId) ?? '';
  const age = compactTime(e.publishedAt ? new Date(e.publishedAt) : null, now);
  const sealed = state.savedIds.has(e.id);
  const fresh = state.freshIds.has(e.id);
  const seal = sealed ? '✓ ' : '';
  const meta = [feed, age].filter(Boolean).join(' · ');

  // Two columns of margin carry the row's state: a green mark for an arrival
  // still settling, plain space otherwise. The selection is the whole row
  // inverted; a margin bar alone proved too easy to lose.
  const markPlain = fresh && !selected ? '● ' : '  ';
  const mark = fresh && !selected ? ok('● ') : '  ';

  // The meta keeps its place on the right edge when there is room; a narrow
  // terminal gives the title everything and lets the meta go. Widths are
  // measured on plain strings, then the pieces are styled, so escape codes
  // never count as columns.
  const leftPlain = `${markPlain}${seal}${title}`;
  const gap = cols - stringWidth(leftPlain) - stringWidth(meta) - 2;

  if (selected) {
    const plain = gap >= 2 && meta !== ''
      ? `${leftPlain}${' '.repeat(gap)}${meta}  `
      : padEnd(leftPlain, cols);
    return reverse(padEnd(plain, cols));
  }

  const styledSeal = sealed ? star('✓ ') : '';
  const styledTitle = bold(truncate(title, Math.max(0, cols - stringWidth(markPlain) - stringWidth(seal))));

  if (gap >= 2 && meta !== '') {
    return `${mark}${styledSeal}${styledTitle}${' '.repeat(gap)}${ink3(meta)}  `;
  }
  const padding = ' '.repeat(Math.max(0, cols - stringWidth(truncate(leftPlain, cols))));
  return `${mark}${styledSeal}${bold(truncate(title, Math.max(0, cols - 2 - stringWidth(seal))))}${padding}`;
}

/** The whole frame: header, visible body slice, footer. Exactly `rows` lines. */
export function renderFrame(state: ViewState, now: Date, cols: number, rows: number): string[] {
  const frame: string[] = [];

  // Header: the wordmark on the left, the stream's vital signs on the right.
  const scope = state.folderScoped ? ' · folder' : '';
  const leftPlain = ` Birchfeed${scope}`;
  const pendingPlain = state.pendingCount > 0 ? `▲ ${pendingLabel(state.pendingCount)} · g to view · ` : '';
  const busy = state.loading || state.status === 'reconnecting';
  const dotPlain = busy ? SPINNER[state.spin % SPINNER.length]! : '●';
  const vitalsPlain = state.loading
    ? 'Connecting'
    : state.status === 'live' ? freshness(state.lastOkAt, now) : STATUS_TEXT[state.status];
  const rightPlain = `${pendingPlain}${dotPlain} ${vitalsPlain} `;
  const headerGap = cols - stringWidth(leftPlain) - stringWidth(rightPlain);
  if (headerGap >= 1) {
    const dot = busy ? warn(dotPlain) : DOT_COLOR[state.status](dotPlain);
    const right = `${pendingPlain === '' ? '' : bold(pendingPlain)}${dot} ${ink3(vitalsPlain)} `;
    frame.push(`${bold(' Birchfeed')}${ink2(scope)}${' '.repeat(headerGap)}${right}`);
  } else {
    frame.push(bold(truncate(leftPlain, cols)));
  }
  frame.push('');

  const bodyHeight = Math.max(1, rows - 4);
  const paneOn = state.paneOpen && cols >= MIN_PANE_COLS;
  const listCols = paneOn ? listWidth(cols) : cols;
  const body = buildBody(state, now, listCols);

  if (body.length === 0) {
    const spinner = state.loading ? `${warn(SPINNER[state.spin % SPINNER.length]!)} ` : '';
    frame.push(`  ${spinner}${ink3(state.loading ? 'Connecting…' : emptyLead(state.hasFeeds, state.folderScoped))}`);
  } else if (!paneOn) {
    for (const line of body.slice(state.scroll, state.scroll + bodyHeight)) frame.push(line.text);
  } else {
    // Two columns on the far right are the scroll gutter: empty when the
    // article fits, a quiet thumb when it does not.
    const paneCols = cols - listCols - 3 - 2;
    const pane = buildPane(state, now, paneCols);
    const visible = pane.slice(state.paneScroll, state.paneScroll + bodyHeight);
    const thumb = paneThumb(pane.length, state.paneScroll, bodyHeight);
    for (let i = 0; i < bodyHeight; i++) {
      const left = body[state.scroll + i]?.text ?? ' '.repeat(listCols);
      const line = visible[i];
      const rightPad = ' '.repeat(Math.max(0, paneCols - (line?.width ?? 0)));
      const gutter = thumb !== null && i >= thumb.from && i < thumb.to ? ink3('▐') : ' ';
      // The divider runs the full height even where both sides are short: a
      // border that stops mid-screen reads as a rendering glitch.
      frame.push(`${left} ${ink3('│')} ${line?.text ?? ''}${rightPad} ${gutter}`);
    }
  }

  while (frame.length < rows - 1) frame.push('');
  frame.length = rows - 1;

  // The save hint only earns its spot when saving can actually work; the key
  // itself still answers when pressed, the way the web stream's q does.
  const save = state.quickReadsConnected === false ? '' : 'q save · ';
  const hints = paneOn
    ? `↑/↓ move · space/b read · ↵ open · ${save}c copy · p close · g top · esc quit`
    : `↑/↓ move · ↵ open · ${save}c copy · p pane · g top · r refresh · esc quit`;
  // A notice speaks in full ink; the hints keep to the margin of attention.
  frame.push(state.notice !== null
    ? ` ${truncate(state.notice, cols - 1)}`
    : ink3(` ${truncate(hints, cols - 1)}`));
  return frame;
}

// Where the pane's scroll thumb sits, in visible-row coordinates, or null when
// everything fits and a scrollbar would just be furniture.
function paneThumb(total: number, scroll: number, height: number): { from: number; to: number } | null {
  if (total <= height) return null;
  const size = Math.max(1, Math.round((height * height) / total));
  const maxScroll = total - height;
  const from = Math.round((scroll / maxScroll) * (height - size));
  return { from, to: from + size };
}

/** Where an entry sits in the body, for keeping the selection on screen. */
export function lineIndexOfEntry(body: BodyLine[], entryIndex: number): number {
  for (let i = 0; i < body.length; i++) if (body[i]!.entryIndex === entryIndex) return i;
  return 0;
}

// How much of the screen the list keeps when the pane is open. The list needs
// enough for a headline; past 60 columns extra width serves the article better.
export function listWidth(cols: number): number {
  return Math.max(30, Math.min(60, Math.floor(cols * 0.42)));
}

export interface PaneLine {
  text: string;
  // The unstyled width, so composition can pad without measuring escapes.
  width: number;
}

/**
 * The reading pane for the selected entry: title, source line, then the
 * article text wrapped to the pane.
 */
export function buildPane(state: ViewState, now: Date, width: number): PaneLine[] {
  const e = state.selected >= 0 ? state.items[state.selected] : undefined;
  if (!e) return [{ text: ink3('Nothing selected.'), width: 17 }];
  const title = e.title?.trim() || '(untitled)';
  const feed = state.feedTitles.get(e.feedId);
  const age = compactTime(e.publishedAt ? new Date(e.publishedAt) : null, now);
  const meta = [feed, age].filter(Boolean).join(' · ');

  const lines: PaneLine[] = [];
  for (const l of wrapText(title, width)) lines.push({ text: bold(l), width: stringWidth(l) });
  if (meta !== '') {
    const cut = truncate(meta, width);
    lines.push({ text: ink3(cut), width: stringWidth(cut) });
  }
  lines.push({ text: '', width: 0 });
  if (e.content === null || e.content.trim() === '') {
    const note = 'No content in the feed. Press Enter to open the article.';
    for (const l of wrapText(note, width)) lines.push({ text: ink3(l), width: stringWidth(l) });
  } else {
    for (const l of wrapText(htmlToText(e.content), width)) lines.push({ text: l, width: stringWidth(l) });
  }
  return lines;
}

/** How many lines the pane has, for clamping its scroll. */
export function paneLineCount(state: ViewState, now: Date, cols: number): number {
  if (cols < MIN_PANE_COLS) return 0;
  return buildPane(state, now, cols - listWidth(cols) - 3 - 2).length;
}
