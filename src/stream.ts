import type { Flags } from './cli.ts';

export interface StreamContext {
  serverUrl: string;
  token: string;
  flags: Flags;
}

export async function runStream(_ctx: StreamContext): Promise<number> {
  process.stderr.write('The stream is not built yet; `birchfeed auth` is all this build does.\n');
  return 1;
}
