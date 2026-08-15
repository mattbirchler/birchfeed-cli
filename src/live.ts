import type { Flags } from './cli.ts';
import type { Client } from './api.ts';

export async function runLive(_client: Client, _flags: Flags): Promise<number> {
  process.stderr.write('The live stream lands in the next milestone. Try `birchfeed --once` for now.\n');
  return 1;
}
