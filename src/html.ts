// Entry content arrives as sanitized HTML (the server caps it at 512 KB).
// The pane needs plain paragraphs, so this converts just enough HTML for
// article prose: block elements become paragraph breaks, <br> a line break,
// list items get a bullet, entities are decoded, everything else is dropped.
// Not a general HTML parser, and it does not need to be: the input has already
// been through sanitize-html on the server, so there are no scripts, no
// comments-with-tricks, and no unquoted attribute soup to survive.
import { stringWidth } from './ansi.ts';

// Elements whose end (or self-closing presence) means "paragraph break here".
const BLOCK = /<\/(?:p|div|section|article|h[1-6]|blockquote|pre|table|tr|ul|ol|figure|figcaption)\s*>/gi;
const BREAK = /<br\s*\/?>/gi;
const LIST_ITEM = /<li(?:\s[^>]*)?>/gi;

const NAMED: Record<string, string> = {
  amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: ' ',
  mdash: '—', ndash: '–', hellip: '…', rsquo: '’', lsquo: '‘',
  rdquo: '”', ldquo: '“', copy: '©', trade: '™', reg: '®',
};

function decodeEntities(s: string): string {
  return s.replace(/&(#x?[0-9a-fA-F]+|[a-zA-Z]+);/g, (whole, body: string) => {
    if (body.startsWith('#x') || body.startsWith('#X')) {
      const cp = Number.parseInt(body.slice(2), 16);
      return Number.isNaN(cp) ? whole : String.fromCodePoint(cp);
    }
    if (body.startsWith('#')) {
      const cp = Number.parseInt(body.slice(1), 10);
      return Number.isNaN(cp) ? whole : String.fromCodePoint(cp);
    }
    return NAMED[body.toLowerCase()] ?? whole;
  });
}

/**
 * HTML to readable plain text: paragraphs separated by one blank line, list
 * items bulleted, all inline markup flattened away.
 */
export function htmlToText(html: string): string {
  // Raw whitespace in HTML source (newlines, indentation) is just word
  // spacing, so it collapses FIRST; the only newlines that survive are the
  // ones the structural replacements below put in on purpose.
  let s = html.replace(/\s+/g, ' ');
  s = s.replace(BREAK, '\n');
  s = s.replace(LIST_ITEM, '\n• ');
  s = s.replace(BLOCK, '\n\n');
  s = s.replace(/<[^>]+>/g, '');
  s = decodeEntities(s);
  const paragraphs = s
    .split(/\n(?: *\n)+/)
    .map((p) => p.split('\n').map((line) => line.trim()).filter((l) => l !== '').join('\n'))
    .filter((p) => p !== '');
  return paragraphs.join('\n\n');
}

/**
 * Greedy word wrap to `width` columns, paragraph breaks preserved. A word
 * longer than the width is broken rather than overflowing the pane.
 */
export function wrapText(text: string, width: number): string[] {
  if (width <= 0) return [];
  const out: string[] = [];
  for (const paragraph of text.split('\n')) {
    if (paragraph === '') { out.push(''); continue; }
    let line = '';
    let lineWidth = 0;
    for (const word of paragraph.split(' ')) {
      let w = word;
      // Break words that could never fit on a line of their own.
      while (measure(w) > width) {
        if (line !== '') { out.push(line); line = ''; lineWidth = 0; }
        let head = '';
        let headWidth = 0;
        for (const ch of w) {
          const cw = measure(ch);
          if (headWidth + cw > width) break;
          head += ch;
          headWidth += cw;
        }
        out.push(head);
        w = w.slice(head.length);
      }
      if (w === '') continue;
      const needed = measure(w) + (line === '' ? 0 : 1);
      if (lineWidth + needed > width && line !== '') {
        out.push(line);
        line = w;
        lineWidth = measure(w);
      } else {
        line = line === '' ? w : `${line} ${w}`;
        lineWidth += needed;
      }
    }
    if (line !== '') out.push(line);
  }
  return out;
}

const measure = stringWidth;
