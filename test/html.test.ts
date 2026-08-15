import { test } from 'node:test';
import assert from 'node:assert/strict';
import { htmlToText, wrapText } from '../src/html.ts';

test('paragraphs and headings become blank-line breaks', () => {
  const text = htmlToText('<h1>Title</h1><p>One.</p><p>Two.</p>');
  assert.equal(text, 'Title\n\nOne.\n\nTwo.');
});

test('inline markup flattens away, entities decode', () => {
  const text = htmlToText('<p>Ben &amp; Jerry say <em>hi</em> &mdash; &quot;really&quot; &#8217;s &#x27;quoted&#x27;</p>');
  assert.equal(text, 'Ben & Jerry say hi — "really" ’s \'quoted\'');
});

test('br is a line break inside a paragraph, li gets a bullet', () => {
  assert.equal(htmlToText('<p>a<br>b</p>'), 'a\nb');
  const list = htmlToText('<ul><li>First</li><li>Second</li></ul>');
  assert.equal(list, '• First\n• Second');
});

test('whitespace collapses like HTML', () => {
  assert.equal(htmlToText('<p>a\n   b\t\tc</p>'), 'a b c');
});

test('images and links keep their text, lose their chrome', () => {
  const text = htmlToText('<p><a href="https://x.test">the link text</a> <img src="x.jpg" alt="ignored"></p>');
  assert.equal(text, 'the link text');
});

test('wrapText wraps greedily and preserves paragraph breaks', () => {
  const lines = wrapText('one two three four five\n\nsix', 10);
  assert.deepEqual(lines, ['one two', 'three four', 'five', '', 'six']);
});

test('a word longer than the pane breaks instead of overflowing', () => {
  const lines = wrapText('supercalifragilistic', 8);
  assert.ok(lines.every((l) => l.length <= 8));
  assert.equal(lines.join(''), 'supercalifragilistic');
});

test('CJK counts as two columns when wrapping', () => {
  const lines = wrapText('日本語のテキスト', 8);
  for (const l of lines) {
    let width = 0;
    for (const ch of l) width += 2;
    assert.ok(width <= 8);
  }
});
