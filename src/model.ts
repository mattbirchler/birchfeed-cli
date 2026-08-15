// The stream's model, ported from the Birchfeed web client's stream-model.ts
// (BIR-406): which articles are held, in what order, and what counts as new.
// No terminal and no fetch, so every decision the stream makes is testable
// without either.
//
// The stream is view-only. Nothing here marks anything read, and nothing here
// writes: the whole module is a function of what was held and what arrived.
import type { Entry } from './types.ts';

// One request's worth of stream, and the gap threshold. A poll that comes back
// full may have left entries behind; see mergeStream.
export const STREAM_PAGE = 50;

// The most rows the stream keeps. A terminal left open across a weekend has to
// stop growing somewhere, and the web reader is where history lives.
export const STREAM_CAP = 200;

export interface MergeResult {
  // The whole list, newest first, capped.
  items: Entry[];
  // The rows to animate in, newest first.
  added: Entry[];
  // The list was replaced rather than spliced, so the caller re-renders whole
  // and paces nothing.
  rebuilt: boolean;
}

// Ids arrive as decimal strings of sequential bigints, so every comparison goes
// through BigInt: as strings, "9" sorts after "10".
const desc = (a: Entry, b: Entry) => (BigInt(a.id) < BigInt(b.id) ? 1 : BigInt(a.id) > BigInt(b.id) ? -1 : 0);

export function newestId(items: Entry[]): string | null {
  let max: string | null = null;
  for (const e of items) if (max === null || BigInt(e.id) > BigInt(max)) max = e.id;
  return max;
}

// Fold one poll's response into what is on screen.
//
// The gap case is the one worth reading twice. The poll asks for entries above
// the newest id we hold, and the API answers with the NEWEST page of those, not
// the oldest. So a response that fills the page may have left entries between
// its last row and what is held. Splicing it on top would put a hole in the
// middle of the list, and the stream does not paginate, so nothing could ever
// fill it. Rebuilding from that page is both correct and cheap: it is the
// newest fifty either way.
export function mergeStream(held: Entry[], fetched: Entry[]): MergeResult {
  const seen = new Set(held.map((e) => e.id));
  const fresh = fetched.filter((e) => !seen.has(e.id)).sort(desc);
  if (fresh.length === 0) return { items: held, added: [], rebuilt: false };
  if (fetched.length >= STREAM_PAGE) {
    // Nothing is paced on a rebuild: fifty rows arriving one after another is
    // not an arrival, it is a page load.
    return { items: fresh.slice(0, STREAM_CAP), added: [], rebuilt: true };
  }
  return { items: [...fresh, ...held].slice(0, STREAM_CAP), added: fresh, rebuilt: false };
}

// The pill, which is only ever shown while the reader is scrolled away from the
// top, so it has to say how much it is holding back.
export function pendingLabel(n: number): string {
  return n === 1 ? '1 new article' : `${n} new articles`;
}

// What an empty stream says. Three different situations, and telling them apart
// is the whole value of the sentence: an account with no feeds has something to
// do about it, a folder with nothing in it might be the wrong folder, and an
// everything-stream that is quiet is simply quiet.
export function emptyLead(hasFeeds: boolean, folderScoped: boolean): string {
  if (!hasFeeds) return 'No feeds yet. Add one in Birchfeed and it will show up here.';
  if (folderScoped) return 'Nothing in this folder yet. New articles from its feeds will appear here.';
  return 'Nothing yet. New articles will appear here as they arrive.';
}

export type StreamStatus = 'live' | 'reconnecting' | 'offline';

// A stream that has quietly died must not look like a stream that is merely
// quiet. One failure is a blip and says so; three in a row is an outage.
export function statusFor(consecutiveFailures: number): StreamStatus {
  if (consecutiveFailures === 0) return 'live';
  return consecutiveFailures >= 3 ? 'offline' : 'reconnecting';
}

export const STATUS_TEXT: Record<Exclude<StreamStatus, 'live'>, string> = {
  reconnecting: 'Reconnecting',
  offline: 'Offline',
};

// The heading above each run of articles that landed in roughly the same
// stretch of time, so a glance says what has happened in the last quarter hour
// without reading a single timestamp.
//
// Measured from when Birchfeed first saw an article, NOT from when its
// publisher says it was written. The list is ordered by entry id, and ids are
// assigned in insertion order, so buckets built this way can only ever descend
// as you read down: a heading can never repeat and the ladder can never run
// backwards. The two timestamps then carry different jobs: the heading says
// when it reached you, the row says when it was written.
export interface Bucket {
  // Stable across reticks, so the renderer can tell "same run" from "new run"
  // without comparing the display strings.
  key: string;
  label: string;
}

// Upper bound in minutes, exclusive, and what to call everything under it.
// Read top to bottom; the last entry catches everything else.
const BUCKETS: { under: number; key: string; label: string }[] = [
  { under: 15, key: 'now', label: 'Just now' },
  { under: 30, key: '15m', label: '15 minutes ago' },
  { under: 60, key: '30m', label: '30 minutes ago' },
  { under: 3 * 60, key: '1h', label: 'An hour ago' },
  { under: 6 * 60, key: '3h', label: '3 hours ago' },
  { under: 12 * 60, key: '6h', label: '6 hours ago' },
  { under: 24 * 60, key: '12h', label: '12 hours ago' },
  { under: 48 * 60, key: '1d', label: 'A day ago' },
];

const OLDER: Bucket = { key: 'older', label: 'Older' };

export function bucketFor(arrivedAt: Date, now: Date): Bucket {
  const mins = Math.floor((now.getTime() - arrivedAt.getTime()) / 60_000);
  // A clock that disagrees with the server's by a few seconds must not read as
  // the future, which would otherwise fall through every bound to "Older".
  const age = Math.max(0, mins);
  for (const b of BUCKETS) if (age < b.under) return { key: b.key, label: b.label };
  return OLDER;
}

// What the header says while polling is working.
export function freshness(lastOkAt: Date | null, now: Date): string {
  if (lastOkAt === null) return 'Connecting';
  const mins = Math.floor((now.getTime() - lastOkAt.getTime()) / 60_000);
  if (mins < 1) return 'Updated just now';
  if (mins < 60) return `Updated ${mins}m ago`;
  const hours = Math.floor(mins / 60);
  if (hours < 24) return `Updated ${hours}h ago`;
  return 'Updated a while ago';
}
