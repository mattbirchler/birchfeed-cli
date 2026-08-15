// Terminal escape helpers. Colors go through here so every caller degrades to
// plain text together when stdout is not a TTY (or NO_COLOR is set).

export const useColor = (): boolean =>
  process.stdout.isTTY === true && process.env['NO_COLOR'] === undefined;

const wrap = (code: string, reset: string) => (s: string): string =>
  useColor() ? `\x1b[${code}m${s}\x1b[${reset}m` : s;

export const bold = wrap('1', '22');
export const dim = wrap('2', '22');
export const reverse = wrap('7', '27');
export const green = wrap('32', '39');
export const yellow = wrap('33', '39');
export const red = wrap('31', '39');

export const ALT_SCREEN_ON = '\x1b[?1049h\x1b[?25l';
export const ALT_SCREEN_OFF = '\x1b[?25h\x1b[?1049l';
export const HOME = '\x1b[H';
// Erase from the cursor to the end of the line / screen. Rows are written with
// CLEAR_LINE at their end instead of clearing the whole screen first, so a
// repaint never shows a blank frame.
export const CLEAR_LINE = '\x1b[K';
export const CLEAR_BELOW = '\x1b[J';

/**
 * Cells a string occupies in the terminal, not code points: CJK and emoji take
 * two columns, and a truncation that miscounts them walks rows off the edge.
 */
export function stringWidth(s: string): number {
  let width = 0;
  for (const ch of s) {
    const cp = ch.codePointAt(0)!;
    // Control characters render as nothing (and should never be in a title,
    // but a feed can put anything in one).
    if (cp < 0x20 || (cp >= 0x7f && cp < 0xa0)) continue;
    width += isWide(cp) ? 2 : 1;
  }
  return width;
}

// The wide ranges that matter in practice: CJK, Hangul, full-width forms, and
// most emoji. Not exhaustive Unicode; a rare miss costs one column of drift on
// one row, which is recoverable, and the full table is not worth a dependency.
function isWide(cp: number): boolean {
  return (
    (cp >= 0x1100 && cp <= 0x115f) ||
    (cp >= 0x2e80 && cp <= 0xa4cf) ||
    (cp >= 0xac00 && cp <= 0xd7a3) ||
    (cp >= 0xf900 && cp <= 0xfaff) ||
    (cp >= 0xfe30 && cp <= 0xfe4f) ||
    (cp >= 0xff00 && cp <= 0xff60) ||
    (cp >= 0xffe0 && cp <= 0xffe6) ||
    (cp >= 0x1f300 && cp <= 0x1faff) ||
    (cp >= 0x20000 && cp <= 0x3fffd)
  );
}

/** Cut to `max` columns, with an ellipsis when something was lost. */
export function truncate(s: string, max: number): string {
  if (max <= 0) return '';
  if (stringWidth(s) <= max) return s;
  let out = '';
  let width = 0;
  for (const ch of s) {
    const w = stringWidth(ch);
    if (width + w > max - 1) break;
    out += ch;
    width += w;
  }
  return `${out}…`;
}

/** Pad with spaces on the right to exactly `width` columns (truncating if over). */
export function padEnd(s: string, width: number): string {
  const cut = truncate(s, width);
  return cut + ' '.repeat(Math.max(0, width - stringWidth(cut)));
}
