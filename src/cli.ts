import { DEFAULT_SERVER, loadConfig, saveConfig, getToken, storeToken, normalizeServerUrl, configPath } from './config.ts';
import { verifyToken, ApiError } from './api.ts';

const HELP = `birchfeed: the Birchfeed News Stream in your terminal

Usage:
  birchfeed [stream] [options]   Live stream (the default command)
  birchfeed auth [options]       Connect an account with an app token
  birchfeed help                 Show this help
  birchfeed version              Show the version

Stream options:
  --once             Print the current stream and exit
  --json             One JSON entry per line, then exit
  --plain            One tab-separated line per article, then exit
  --pane             Start with the reading pane open: article text beside
                     the list (toggle any time with p)
  --folder <id>      Only articles from one folder (the id from the web
                     stream's ?folder= URL parameter)
  --server <url>     Birchfeed server (default: ${DEFAULT_SERVER})

Auth options:
  --server <url>     Birchfeed server to connect to
  --token <token>    Provide the app token non-interactively

Create an app token in Birchfeed under Settings, then run \`birchfeed auth\`.
The token is stored in the macOS Keychain, or in ${'~'}/.config/birchfeed/config.json
(mode 0600) on platforms without one. BIRCHFEED_TOKEN overrides both.
`;

export interface Flags {
  once: boolean;
  json: boolean;
  plain: boolean;
  pane: boolean;
  folder: string | null;
  server: string | null;
  token: string | null;
}

export function parseArgs(argv: string[]): { command: string; flags: Flags; error: string | null } {
  const flags: Flags = { once: false, json: false, plain: false, pane: false, folder: null, server: null, token: null };
  let command: string | null = null;
  let error: string | null = null;

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i]!;
    const takesValue = (name: string): string | null => {
      const value = argv[++i];
      if (value === undefined) { error = `${name} needs a value.`; return null; }
      return value;
    };
    if (arg === '--once') flags.once = true;
    else if (arg === '--pane') flags.pane = true;
    else if (arg === '--json') flags.json = true;
    else if (arg === '--plain') flags.plain = true;
    else if (arg === '--folder') flags.folder = takesValue('--folder');
    else if (arg === '--server') flags.server = takesValue('--server');
    else if (arg === '--token') flags.token = takesValue('--token');
    else if (arg === '--help' || arg === '-h') command = command ?? 'help';
    else if (arg === '--version' || arg === '-v') command = command ?? 'version';
    else if (!arg.startsWith('-') && command === null) command = arg;
    else error = `Unknown option: ${arg}`;
  }

  return { command: command ?? 'stream', flags, error };
}

/**
 * Read a secret from the terminal without echoing it. A piped stdin just reads
 * the line, which is what scripts want.
 */
async function promptHidden(question: string): Promise<string> {
  process.stderr.write(question);
  const stdin = process.stdin;
  if (!stdin.isTTY) {
    const chunks: Buffer[] = [];
    for await (const chunk of stdin) chunks.push(chunk as Buffer);
    return Buffer.concat(chunks).toString('utf8').split('\n')[0]!.trim();
  }
  stdin.setRawMode(true);
  stdin.resume();
  let entered = '';
  const value = await new Promise<string>((resolve) => {
    const onData = (chunk: Buffer) => {
      for (const byte of chunk) {
        if (byte === 0x03) { // Ctrl-C during a prompt is still Ctrl-C.
          process.stderr.write('\n');
          process.exit(130);
        }
        if (byte === 0x0d || byte === 0x0a) {
          stdin.off('data', onData);
          resolve(entered);
          return;
        }
        if (byte === 0x7f || byte === 0x08) entered = entered.slice(0, -1);
        else entered += String.fromCharCode(byte);
      }
    };
    stdin.on('data', onData);
  });
  stdin.setRawMode(false);
  stdin.pause();
  process.stderr.write('\n');
  return value.trim();
}

async function runAuth(flags: Flags): Promise<number> {
  const existing = loadConfig();
  const serverUrl = normalizeServerUrl(flags.server ?? existing?.serverUrl ?? DEFAULT_SERVER);

  let token = flags.token?.trim() ?? '';
  if (token === '') {
    process.stderr.write(`Connecting to ${serverUrl}\n`);
    process.stderr.write('Create an app token in Birchfeed under Settings, then paste it here.\n');
    token = await promptHidden('App token (bf_...): ');
  }
  if (token === '') {
    process.stderr.write('No token entered.\n');
    return 1;
  }

  try {
    await verifyToken(serverUrl, token);
  } catch (err) {
    if (err instanceof ApiError && err.kind === 'unauthorized') {
      process.stderr.write('That token was rejected. Check it in Birchfeed Settings and try again.\n');
    } else {
      process.stderr.write(`${err instanceof Error ? err.message : String(err)}\n`);
    }
    return 1;
  }

  const config = { ...(existing ?? {}), serverUrl };
  const where = storeToken(config, token);
  process.stderr.write(
    where === 'keychain'
      ? 'Connected. Token stored in the macOS Keychain.\n'
      : `Connected. Token stored in ${configPath()} (readable only by you).\n`,
  );
  return 0;
}

export async function main(argv: string[]): Promise<number> {
  const { command, flags, error } = parseArgs(argv);
  if (error !== null) {
    process.stderr.write(`${error}\nRun \`birchfeed help\` for usage.\n`);
    return 2;
  }

  switch (command) {
    case 'help':
      process.stdout.write(HELP);
      return 0;
    case 'version': {
      const { readFileSync } = await import('node:fs');
      const pkg = JSON.parse(readFileSync(new URL('../package.json', import.meta.url), 'utf8')) as { version: string };
      process.stdout.write(`${pkg.version}\n`);
      return 0;
    }
    case 'auth':
      return runAuth(flags);
    case 'stream': {
      const config = loadConfig();
      // --server on the stream command is an override for this run, not a
      // reconfiguration; auth is what changes the stored server.
      const serverUrl = normalizeServerUrl(flags.server ?? config?.serverUrl ?? DEFAULT_SERVER);
      const token = getToken(config);
      if (token === null) {
        process.stderr.write('No account connected. Run `birchfeed auth` first.\n');
        return 1;
      }
      const { runStream } = await import('./stream.ts');
      return runStream({ serverUrl, token, flags });
    }
    default:
      process.stderr.write(`Unknown command: ${command}\nRun \`birchfeed help\` for usage.\n`);
      return 2;
  }
}
