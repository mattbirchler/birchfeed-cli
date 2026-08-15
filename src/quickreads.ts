// The sentences for the ways a Quick Reads save can fail, ported from the web
// client so two clients looking at the same account cannot explain the same
// failure two different ways. The server owns the codes; this file owns the
// English.
import { ApiError } from './api.ts';

const ERRORS: Record<string, string> = {
  not_connected: 'Connect Quick Reads in Birchfeed Settings first.',
  reconnect_required: 'Reconnect Quick Reads in Birchfeed Settings.',
  entry_has_no_url: 'This entry has no link to save.',
  quickreads_unauthorized: 'Quick Reads rejected your key. Reconnect it in Birchfeed Settings.',
  quickreads_unavailable: 'Could not reach Quick Reads. Try again in a moment.',
  integrations_not_configured: 'Integrations are switched off on this server.',
};

export function saveErrorText(err: unknown): string {
  const code = err instanceof ApiError ? err.code : null;
  return (code !== null ? ERRORS[code] : undefined) ?? 'Could not save to Quick Reads.';
}

// For the caller that has to say it before there is anything to send: the q
// key fires whether or not a key is connected, and has to say why nothing
// happened. Same sentences the server's codes would earn, said locally.
export const NOT_CONNECTED = ERRORS['not_connected']!;
export const NOT_CONFIGURED = ERRORS['integrations_not_configured']!;
