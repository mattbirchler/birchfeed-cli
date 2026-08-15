// The one place HTTP happens. Callers get JSON or an ApiError whose `kind`
// they can switch on; nobody else parses status codes.
import type { EntriesPage, Entry, FeedHealthRow, QuickReadsSave } from './types.ts';

export type ApiErrorKind = 'unauthorized' | 'rate_limited' | 'server' | 'network';

export class ApiError extends Error {
  kind: ApiErrorKind;
  // The server's { error } code when it sent one ('not_connected', ...). The
  // Quick Reads save is the caller that reads this: the server owns the codes,
  // the caller owns the English.
  code: string | null;

  constructor(kind: ApiErrorKind, code: string | null, message: string) {
    super(message);
    this.kind = kind;
    this.code = code;
  }
}

export interface QuickReadsStatus {
  // False when the server has integrations switched off entirely.
  available: boolean;
  connected: boolean;
  account: string | null;
}

export interface Client {
  entries(params: { limit?: number; after?: string; folderId?: string }): Promise<EntriesPage>;
  newCount(since: string, folderId?: string): Promise<number>;
  feedHealth(): Promise<FeedHealthRow[]>;
  quickReadsStatus(): Promise<QuickReadsStatus>;
  saveToQuickReads(entryId: string): Promise<QuickReadsSave>;
}

// No hung request may outlive the poll interval by much: the poller queues at
// most one catch-up tick, and a fetch that dangles for minutes would hold that
// slot the whole time.
const TIMEOUT_MS = 15_000;

export function createClient(serverUrl: string, token: string, fetchImpl: typeof fetch = fetch): Client {
  async function request<T>(method: 'GET' | 'POST', path: string, body?: unknown): Promise<T> {
    let res: Response;
    try {
      res = await fetchImpl(`${serverUrl}${path}`, {
        method,
        headers: {
          authorization: `Bearer ${token}`,
          ...(body !== undefined ? { 'content-type': 'application/json' } : {}),
        },
        ...(body !== undefined ? { body: JSON.stringify(body) } : {}),
        signal: AbortSignal.timeout(TIMEOUT_MS),
      });
    } catch {
      throw new ApiError('network', null, `Could not reach ${serverUrl}`);
    }

    if (res.ok) return res.json() as Promise<T>;

    // The body's { error } code, when the server sent one.
    let code: string | null = null;
    try {
      const parsed = await res.json() as Record<string, unknown>;
      if (typeof parsed['error'] === 'string') code = parsed['error'];
    } catch {
      // An HTML error page from a proxy has no code; the status is enough.
    }

    if (res.status === 401) throw new ApiError('unauthorized', code, 'The server rejected this token.');
    if (res.status === 429) throw new ApiError('rate_limited', code, 'Rate limited; slowing down.');
    throw new ApiError('server', code, `The server answered ${res.status}.`);
  }

  return {
    async entries(params) {
      const q = new URLSearchParams({ limit: String(params.limit ?? 50) });
      if (params.after !== undefined) q.set('after', params.after);
      if (params.folderId !== undefined) q.set('folder_id', params.folderId);
      return request<EntriesPage>('GET', `/v1/entries?${q.toString()}`);
    },
    async newCount(since, folderId) {
      const q = new URLSearchParams({ since });
      if (folderId !== undefined) q.set('folder_id', folderId);
      const { count } = await request<{ count: number }>('GET', `/v1/entries/new-count?${q.toString()}`);
      return count;
    },
    async feedHealth() {
      return request<FeedHealthRow[]>('GET', '/v1/feed-health');
    },
    async quickReadsStatus() {
      return request<QuickReadsStatus>('GET', '/v1/integrations/quickreads');
    },
    async saveToQuickReads(entryId) {
      return request<QuickReadsSave>('POST', '/v1/integrations/quickreads/save', { entry_id: entryId });
    },
  };
}

// What `birchfeed auth` calls to prove a pasted token works: the cheapest
// bearer-authenticated read the API has. (/v1/me would be the natural choice,
// but it is session-cookie only.)
export async function verifyToken(serverUrl: string, token: string, fetchImpl: typeof fetch = fetch): Promise<void> {
  await createClient(serverUrl, token, fetchImpl).entries({ limit: 1 });
}

export type { Entry };
