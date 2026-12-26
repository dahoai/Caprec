// The simple Markdown Caprec writes in the panel: bold, italic, code, links, lists, headings, quotes.
// `parseMarkdown` is pure (tests/markdown.test.js); `renderMarkdown` builds elements and never sets
// HTML, so nothing an email or a web page says can become markup here. An image shows as its link:
// loading one would tell its server that the answer was read.
'use strict';

// Every length is bounded: an unclosed marker must not make each later one search the whole answer.
const INLINE = /`([^`\n]{1,400})`|!?\[([^\]\[\n]{0,300})\]\((https?:\/\/(?:[^\s()]|\([^\s()]{0,200}\)){1,2000})\)|(https?:\/\/(?:[^\s<>()]|\([^\s<>()]{0,200}\)){0,2000}(?:[^\s<>().,;:!?'"*_]|\([^\s<>()]{0,200}\)))|\*\*([^\s*](?:[^\n]{0,400}?[^\s])?)\*\*|(?<![\w*])[*_]([^\s*_](?:[^*_\n]{0,400}[^\s*_])?)[*_](?![\w*])/g;

function parseInline(text) {
  const out = [];
  let from = 0;
  for (const m of text.matchAll(INLINE)) {
    if (m.index > from) out.push({ kind: 'text', text: text.slice(from, m.index) });
    from = m.index + m[0].length;
    if (m[1] !== undefined) out.push({ kind: 'code', text: m[1] });
    else if (m[3]) out.push({ kind: 'link', text: m[2] || m[3], url: m[3] });
    else if (m[4]) out.push({ kind: 'link', text: m[4], url: m[4] });
    else if (m[5]) out.push({ kind: 'bold', children: parseInline(m[5]) });
    else out.push({ kind: 'italic', children: parseInline(m[6]) });
  }
  if (from < text.length) out.push({ kind: 'text', text: text.slice(from) });
  return out;
}

/** Blocks: paragraph, heading, quote (inline children), item (with its marker and depth), code, rule. */
function parseMarkdown(source) {
  const blocks = [];
  let code = null;
  let open = null; // the block the next plain line goes on in
  for (const line of source.replace(/\r\n?/g, '\n').split('\n')) {
    const fence = /^\s*```/.test(line);
    if (code) {
      if (fence) code = null;
      else code.lines.push(line);
      continue;
    }
    if (fence) { blocks.push(code = { kind: 'code', lines: [] }); open = null; continue; }
    if (!line.trim()) { open = null; continue; }
    let m;
    if (/^\s*([-*_])(?:\s*\1){2,}\s*$/.test(line)) { blocks.push({ kind: 'rule' }); open = null; }
    else if ((m = /^#{1,6}\s+(.*)$/.exec(line))) { blocks.push({ kind: 'heading', lines: [m[1]] }); open = null; }
    else if ((m = /^(\s*)([-*+•]|\d{1,3}[.)])\s+(.*)$/.exec(line)))
      blocks.push(open = { kind: 'item', marker: /\d/.test(m[2]) ? m[2] : '•', depth: Math.min(3, Math.floor(m[1].replace(/\t/g, '  ').length / 2)), lines: [m[3]] });
    else if ((m = /^\s*>\s?(.*)$/.exec(line))) {
      if (open?.kind === 'quote') open.lines.push(m[1]);
      else blocks.push(open = { kind: 'quote', lines: [m[1]] });
    }
    else if (open) open.lines.push(line.trim());
    else blocks.push(open = { kind: 'paragraph', lines: [line.trim()] });
  }
  return blocks.map(({ lines, ...b }) =>
    b.kind === 'rule' ? b : b.kind === 'code' ? { ...b, text: lines.join('\n') } : { ...b, children: parseInline(lines.join('\n')) });
}

/** An answer still being written, with bold its last line has opened closed: no stray `**`. */
function closeOpenBold(source) {
  const line = source.slice(source.lastIndexOf('\n') + 1);
  if (line.split('**').length % 2) return source;
  return /\*\*\s*$/.test(line) ? source.replace(/\*\*\s*$/, '') : source.trimEnd() + '**';
}

function renderMarkdown(source, openLink) {
  const el = (tag, className, ...children) => {
    const e = document.createElement(tag);
    if (className) e.className = className;
    e.append(...children);
    return e;
  };
  const inline = nodes => nodes.map(n => {
    if (n.kind === 'text') return n.text;
    if (n.kind === 'code') return el('code', '', n.text);
    if (n.kind === 'bold') return el('strong', '', ...inline(n.children));
    if (n.kind === 'italic') return el('em', '', ...inline(n.children));
    const a = el('a', '', n.text);
    // No href: the menu's Open Link would load the page inside this window.
    a.setAttribute('role', 'link');
    a.tabIndex = 0;
    a.title = n.url;
    a.addEventListener('click', () => openLink(n.url));
    a.addEventListener('keydown', event => { if (event.key === 'Enter') openLink(n.url); });
    return a;
  });
  const page = document.createDocumentFragment();
  let list = null;
  for (const b of parseMarkdown(source)) {
    if (b.kind === 'item') {
      if (!list) page.append(list = el('ul', 'md-list'));
      const marker = el('span', 'md-marker', b.marker);
      const item = el('li', '', marker, el('span', '', ...inline(b.children)));
      item.style.marginLeft = b.depth * 14 + 'px';
      list.append(item);
      continue;
    }
    list = null;
    if (b.kind === 'rule') page.append(el('hr'));
    else if (b.kind === 'code') page.append(el('pre', '', el('code', '', b.text)));
    else page.append(el({ heading: 'h3', quote: 'blockquote' }[b.kind] || 'p', '', ...inline(b.children)));
  }
  return page;
}

if (typeof module !== 'undefined') module.exports = { parseMarkdown, closeOpenBold };
