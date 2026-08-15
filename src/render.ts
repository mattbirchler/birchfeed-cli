// Painting only. Every decision about what is on screen (what is held, what is
// pending, what counts as new) already happened in model.ts and live.ts; this
// file turns that state into lines of styled text. Kept pure — state in, lines
// out — so the tests can assert a whole frame without a terminal.
import type { Entry } from './types.ts';
import type { StreamStatus } from './model.ts';
import { bucketFor, freshness, pendingLabel, emptyLead, STATUS_TEXT } from './model.ts';
import { compactTime } from './format.ts';
import { htmlToText, wrapText } from './html.ts';
import { bold, dim, reverse, green, yellow, red, truncate, padEnd, stringWidth } from './ansi.ts';

// The narrowest terminal the reading pane makes sense in: below this the list
// alone gets everything and the p key says why.
export const MIN_PANE_COLS = 70;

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
}

export interface BodyLine {
  text: string;
  // Which entry this line is, or null for a heading.
  entryIndex: number | null;
}

const DOT_COLOR: Record<StreamStatus, (s: string) => string> = {
  live: green,
  reconnecting: yellow,
  offline: red,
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
      const label = `─ ${bucket.label} `;
      const rule = '─'.repeat(Math.max(0, cols - stringWidth(label) - 1));
      // Padded to exactly `cols` so pane composition can butt a border
      // against it without measuring styled text.
      lines.push({ text: dim(padEnd(label + rule, cols)), entryIndex: null });
    }
    lines.push({ text: entryRow(state, e, i === state.selected, now, cols), entryIndex: i });
  }
  return lines;
}

function entryRow(state: ViewState, e: Entry, selected: boolean, now: Date, cols: number): string {
  const title = e.title?.trim() || '(untitled)';
  const feed = state.feedTitles.get(e.feedId) ?? '';
  const age = compactTime(e.publishedAt ? new Date(e.publishedAt) : null, now);
  const seal = state.savedIds.has(e.id) ? '✓ ' : '';
  const meta = [feed, age].filter(Boolean).join(' · ');

  // The meta keeps its place on the right edge when there is room; a narrow
  // terminal gives the title everything and lets the meta go.
  const left = `  ${seal}${title}`;
  const gap = cols - stringWidth(left) - stringWidth(meta) - 2;
  const plain = gap >= 2 && meta !== ''
    ? `${left}${' '.repeat(gap)}${meta}  `
    : padEnd(left, cols);

  if (selected) return reverse(padEnd(plain, cols));
  if (gap >= 2 && meta !== '') {
    // Styled after layout: widths are measured on the plain string, then the
    // pieces are colored, so escape codes never count as columns.
    return `${bold(truncate(left, cols))}${' '.repeat(Math.max(0, gap))}${dim(meta)}  `;
  }
  return bold(padEnd(plain, cols));
}

/** The whole frame: header, visible body slice, footer. Exactly `rows` lines. */
export function renderFrame(state: ViewState, now: Date, cols: number, rows: number): string[] {
  const frame: string[] = [];

  // Header: name on the left, the stream's own vital signs on the right.
  // Widths are measured on the plain strings before any color is applied, so
  // escape codes never count as columns.
  const leftPlain = state.folderScoped ? ' BIRCHFEED · folder' : ' BIRCHFEED';
  const pendingPlain = state.pendingCount > 0 ? `▲ ${pendingLabel(state.pendingCount)} · g to view · ` : '';
  const vitalsPlain = state.status === 'live' ? freshness(state.lastOkAt, now) : STATUS_TEXT[state.status];
  const rightPlain = `${pendingPlain}● ${vitalsPlain} `;
  const headerGap = cols - stringWidth(leftPlain) - stringWidth(rightPlain);
  if (headerGap >= 1) {
    const right = `${pendingPlain === '' ? '' : bold(pendingPlain)}${DOT_COLOR[state.status]('●')} ${dim(vitalsPlain)} `;
    frame.push(`${bold(leftPlain)}${' '.repeat(headerGap)}${right}`);
  } else {
    frame.push(bold(truncate(leftPlain, cols)));
  }
  frame.push('');

  const bodyHeight = Math.max(1, rows - 4);
  const paneOn = state.paneOpen && cols >= MIN_PANE_COLS;
  const listCols = paneOn ? listWidth(cols) : cols;
  const body = buildBody(state, now, listCols);

  if (body.length === 0) {
    frame.push(`  ${dim(state.loading ? 'Connecting…' : emptyLead(state.hasFeeds, state.folderScoped))}`);
  } else if (!paneOn) {
    for (const line of body.slice(state.scroll, state.scroll + bodyHeight)) frame.push(line.text);
  } else {
    const paneCols = cols - listCols - 3;
    const pane = buildPane(state, now, paneCols);
    const visible = pane.slice(state.paneScroll, state.paneScroll + bodyHeight);
    for (let i = 0; i < bodyHeight; i++) {
      const left = body[state.scroll + i]?.text ?? ' '.repeat(listCols);
      const right = visible[i] ?? '';
      // The divider runs the full height even where both sides are short: a
      // border that stops mid-screen reads as a rendering glitch.
      frame.push(`${left} ${dim('│')} ${right}`);
    }
  }

  while (frame.length < rows - 1) frame.push('');
  frame.length = rows - 1;

  // The save hint only earns its spot when saving can actually work; the key
  // itself still answers when pressed, the way the web stream's q does.
  const save = state.quickReadsConnected === false ? '' : 'q save · ';
  const hints = state.notice ?? (paneOn
    ? `↑/↓ move · space/b read · ↵ open · ${save}c copy · p close · g top · esc quit`
    : `↑/↓ move · ↵ open · ${save}c copy · p pane · g top · r refresh · esc quit`);
  frame.push(dim(` ${truncate(hints, cols - 1)}`));
  return frame;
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

/**
 * The reading pane for the selected entry: title, source line, then the
 * article text wrapped to the pane. Styled lines, one per row.
 */
export function buildPane(state: ViewState, now: Date, width: number): string[] {
  const e = state.selected >= 0 ? state.items[state.selected] : undefined;
  if (!e) return [dim('Nothing selected.')];
  const title = e.title?.trim() || '(untitled)';
  const feed = state.feedTitles.get(e.feedId);
  const age = compactTime(e.publishedAt ? new Date(e.publishedAt) : null, now);
  const meta = [feed, age].filter(Boolean).join(' · ');

  const lines: string[] = [];
  for (const l of wrapText(title, width)) lines.push(bold(l));
  if (meta !== '') lines.push(dim(truncate(meta, width)));
  lines.push('');
  if (e.content === null || e.content.trim() === '') {
    lines.push(dim('No content in the feed. Press Enter to open the article.'));
  } else {
    for (const l of wrapText(htmlToText(e.content), width)) lines.push(l);
  }
  return lines;
}

/** How many lines the pane has, for clamping its scroll. */
export function paneLineCount(state: ViewState, now: Date, cols: number): number {
  if (cols < MIN_PANE_COLS) return 0;
  return buildPane(state, now, cols - listWidth(cols) - 3).length;
}
