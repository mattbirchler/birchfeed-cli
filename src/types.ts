// Wire shapes, mirroring the JSON Birchfeed's /v1 API returns.
//
// 'publishedAt' is when the publisher says an article was written and is what a
// row displays. 'insertedAt' is when Birchfeed first saw it, which is what the
// stream is ordered by and what the time headings group by. Ids are decimal
// strings of sequential server-side bigints, so ordering comparisons must go
// through BigInt: as strings, "9" sorts after "10".
export interface Entry {
  id: string;
  feedId: string;
  url: string | null;
  title: string | null;
  author: string | null;
  content: string | null;
  imageUrl: string | null;
  publishedAt: string | null;
  insertedAt: string;
  read: boolean;
  starred: boolean;
}

export interface EntriesPage {
  items: Entry[];
  nextCursor: string | null;
}

// One row of GET /v1/feed-health. That endpoint accepts bearer tokens (unlike
// /v1/subscriptions, which is session-cookie only), and it carries the one thing
// the stream needs from the subscription list: a title for each feedId.
export interface FeedHealthRow {
  feedId: string;
  title: string;
  feedUrl: string;
  status: string;
  health: string;
}

export interface QuickReadsSave {
  alreadySaved: boolean;
  readerUrl: string | null;
}
