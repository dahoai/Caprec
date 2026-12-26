// Run: bun test ./tests
import { expect, test } from 'bun:test';
import { closeOpenBold, parseMarkdown } from '../ui/markdown.js';

const plain = nodes => nodes.map(n => n.text ?? plain(n.children)).join('');
const kinds = nodes => nodes.map(n => n.kind);

test('paragraphs, lists, headings and code become blocks', () => {
  const b = parseMarkdown('Two emails:\n\n- **Ana**: invoice\n  1. pay it\n- Bob\n\n## Next\n```js\nif (a < b) **no**\n```\nDone');
  expect(kinds(b)).toEqual(['paragraph', 'item', 'item', 'item', 'heading', 'code', 'paragraph']);
  expect(b.slice(1, 4).map(i => [i.marker, i.depth])).toEqual([['•', 0], ['1.', 1], ['•', 0]]);
  expect(b[1].children[0]).toEqual({ kind: 'bold', children: [{ kind: 'text', text: 'Ana' }] });
  expect(b[5].text).toBe('if (a < b) **no**');
});

test('only web links are links, and an image is just its link', () => {
  const inline = s => parseMarkdown(s)[0].children;
  expect(inline('See [it](https://a.com/x).')[1]).toEqual({ kind: 'link', text: 'it', url: 'https://a.com/x' });
  expect(inline('Go to https://caprec.com/agents/t_1.').map(n => n.text)).toEqual(['Go to ', 'https://caprec.com/agents/t_1', '.']);
  const wiki = 'https://en.wikipedia.org/wiki/Mercury_(planet)';
  expect(inline(`[it](${wiki})`)).toEqual([{ kind: 'link', text: 'it', url: wiki }]);
  expect(inline(`See ${wiki}.`)[1].url).toBe(wiki);
  expect(inline('(see https://a.com/b)')[1].url).toBe('https://a.com/b');
  expect(kinds(inline('[x](javascript:alert(1)) <img src=x onerror=y>'))).toEqual(['text']);
  expect(inline('![pic](https://a.com/p.png)')).toEqual([{ kind: 'link', text: 'pic', url: 'https://a.com/p.png' }]);
});

test('text that only looks like Markdown stays as it is', () => {
  for (const s of ['2 * 3 * 4', 'snake_case_name', 'email.messages_list', '5 ** 2', 'a**'])
    expect(plain(parseMarkdown(s)[0].children)).toBe(s);
});

test('bold still being written shows no stars', () => {
  expect(closeOpenBold('- **Ana**: x\n- **Upw')).toBe('- **Ana**: x\n- **Upw**');
  expect(closeOpenBold('a **')).toBe('a ');
  expect(closeOpenBold('**a** b')).toBe('**a** b');
});

test('a half-written answer still reads, and never hangs', () => {
  const full = 'Here:\n\n- **Bold** and `code`\n\n```\nx\n```\n[link](https://a.com)';
  for (let i = 0; i <= full.length; i++) parseMarkdown(full.slice(0, i));
  expect(parseMarkdown('**Bo')[0].children).toEqual([{ kind: 'text', text: '**Bo' }]);
  const t = performance.now();
  for (const s of ['*a '.repeat(10_000), '**a '.repeat(10_000), '['.repeat(30_000), '_'.repeat(30_000), '> '.repeat(10_000), 'https://a.'.repeat(5_000), 'https://a' + '('.repeat(20_000), 'https://a' + '(b)'.repeat(10_000) + '(', '[a](https://' + '(b)'.repeat(10_000), '[a]('.repeat(10_000)]) parseMarkdown(s);
  expect(performance.now() - t).toBeLessThan(500);
});
