import type { Flags } from './cli.ts';
import type { Entry } from './types.ts';
import { createClient, ApiError, type Client } from './api.ts';
import { STREAM_PAGE, bucketFor, emptyLead } from './model.ts';
import { compactTime } from './format.ts';
import { ink2, ink3, bold } from './ansi.ts';

export interface StreamContext {
  serverUrl: string;
  token: string;
  flags: Flags;
}

export async function runStream(ctx: StreamContext): Promise<number> {
  const client = createClient(ctx.serverUrl, ctx.token);
  try {
    // --json and --plain exist for pipes, and a pipe wants the data and the
    // prompt back; only the bare TTY invocation stays and streams.
    if (ctx.flags.once || ctx.flags.json || ctx.flags.plain) {
      return await runOnce(client, ctx.flags);
    }
    const { runLive } = await import('./live.ts');
    return await runLive(client, ctx.flags);
  } catch (err) {
    if (err instanceof ApiError && err.kind === 'unauthorized') {
      process.stderr.write('The server rejected this token. Run `birchfeed auth` again.\n');
    } else {
      process.stderr.write(`${err instanceof Error ? err.message : String(err)}\n`);
    }
    return 1;
  }
}

async function runOnce(client: Client, flags: Flags): Promise<number> {
  const folderId = flags.folder ?? undefined;
  // Titles first: the page render needs feed names, and feed-health doubles as
  // the "does this account have feeds at all" answer for the empty state.
  const [health, page] = await Promise.all([
    client.feedHealth(),
    client.entries({ limit: STREAM_PAGE, folderId }),
  ]);
  const feedTitles = new Map(health.map((f) => [f.feedId, f.title]));

  if (flags.json) {
    for (const e of page.items) process.stdout.write(`${JSON.stringify(e)}\n`);
    return 0;
  }
  if (flags.plain) {
    // Tab-separated and stable: insertedAt, feed, title, url. Greppable and
    // cut-able, which is the whole audience of --plain.
    for (const e of page.items) {
      const feed = feedTitles.get(e.feedId) ?? '';
      process.stdout.write(`${e.insertedAt}\t${feed}\t${e.title ?? ''}\t${e.url ?? ''}\n`);
    }
    return 0;
  }

  if (page.items.length === 0) {
    process.stdout.write(`${emptyLead(health.length > 0, flags.folder !== null)}\n`);
    return 0;
  }

  const now = new Date();
  let run: string | null = null;
  for (const e of page.items) {
    const bucket = bucketFor(new Date(e.insertedAt), now);
    if (bucket.key !== run) {
      run = bucket.key;
      process.stdout.write(`${ink3('─ ')}${ink2(bucket.label)}\n`);
    }
    process.stdout.write(`  ${formatRow(e, feedTitles, now)}\n`);
  }
  return 0;
}

export function formatRow(e: Entry, feedTitles: Map<string, string>, now: Date): string {
  const title = e.title?.trim() || '(untitled)';
  const feed = feedTitles.get(e.feedId);
  const age = compactTime(e.publishedAt ? new Date(e.publishedAt) : null, now);
  const meta = [feed, age].filter(Boolean).join(' · ');
  return meta === '' ? bold(title) : `${bold(title)}  ${ink3(meta)}`;
}
