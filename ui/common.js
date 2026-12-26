// Shared helpers for every Caprec page (Tauri globals are enabled in tauri.conf.json).
const T = window.__TAURI__;
const invoke = T.core.invoke;
const listen = T.event.listen;
const qs = new URLSearchParams(location.search);
const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];
// Files are served through Tauri's asset protocol; `v` busts the cache after edits.
const fileSrc = (p, v = Date.now()) => T.core.convertFileSrc(p) + '?v=' + v;
// Without `v`: the player on Linux takes it as part of the file name. An edited video is a new file.
const videoSrc = p => T.core.convertFileSrc(p);
const closeWindow = () => T.window.getCurrentWindow().close();

function toast(msg, ms = 2200) {
  let t = $('#toast');
  if (!t) { t = document.createElement('div'); t.id = 'toast'; document.body.append(t); }
  t.textContent = msg;
  t.classList.add('show');
  clearTimeout(t._h);
  t._h = setTimeout(() => t.classList.remove('show'), ms);
}

async function call(cmd, args, okMsg) {
  try {
    const r = await invoke(cmd, args);
    if (okMsg) toast(okMsg);
    return r;
  } catch (e) {
    toast('⚠ ' + e, 4000);
    throw e;
  }
}

// "⌘" on a Mac, "Ctrl+" elsewhere, for shortcuts named in messages.
const IS_MAC = /Mac/.test(navigator.platform);
const MOD_KEY = IS_MAC ? '⌘' : 'Ctrl+';

// The pages name keys and places the Mac way (⌥S, ⇧⌘Z, Finder). Elsewhere, say them the local way:
// a run of modifier symbols becomes "Ctrl+Alt+Shift+" (⌘ is Ctrl there, as the key handlers treat it).
function platformText(s) {
  if (IS_MAC || !s) return s;
  return s
    .replace(/[⌃⌥⇧⌘]+/g, run => ['Ctrl', 'Alt', 'Shift']
      .filter(m => run.includes({ Ctrl: '⌘', Alt: '⌥', Shift: '⇧' }[m]) || (m === 'Ctrl' && run.includes('⌃')))
      .map(m => m + '+').join(''))
    .replace(/Show in Finder/g, 'Show in folder')
    .replace(/in Finder/g, 'in the file manager')
    .replace(/macOS default input/g, 'Default input')
    .replace(/\b(this|your) Mac\b/g, 'this computer');
}

// Rewrite the page's own words once it has loaded (text, tooltips and placeholders).
function localizePage() {
  if (IS_MAC) return;
  const walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT, {
    acceptNode: n => /^(SCRIPT|STYLE)$/.test(n.parentNode.nodeName) ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT,
  });
  for (let n = walk.nextNode(); n; n = walk.nextNode()) {
    const t = platformText(n.nodeValue);
    if (t !== n.nodeValue) n.nodeValue = t;
  }
  for (const el of document.querySelectorAll('[title], [placeholder], [aria-label]')) {
    for (const a of ['title', 'placeholder', 'aria-label']) {
      const v = el.getAttribute(a);
      if (v && platformText(v) !== v) el.setAttribute(a, platformText(v));
    }
  }
}
if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', localizePage);
else localizePage();

// Copy a link; if the app can't, select it in `input` and let the page's own copy try. True when copied.
async function copyOrSelect(text, input) {
  if (await invoke('copy_text', { text }).then(() => true, () => false)) return true;
  if (!input) return false;
  input.focus(); input.select();
  try { return document.execCommand('copy'); } catch { return false; }
}

// A new share link, shown with its own Copy and Open buttons whatever the clipboard did, so the
// link is never only in a "copied" message. `r` is what share_capture / share_image_data return.
function showLink(r) {
  let p = $('#linkPanel');
  if (!p) {
    p = document.createElement('div'); p.id = 'linkPanel'; p.setAttribute('role', 'dialog'); p.setAttribute('aria-label', 'Share link');
    p.innerHTML = '<div class="lp-title">Your share link is ready</div><input class="lp-url" type="text" readonly aria-label="Share link">'
      + '<div class="lp-status" role="status"></div><div class="lp-row"><button class="lp-copy primary">Copy link</button>'
      + '<button class="lp-open">Open in browser</button><button class="lp-close">Close</button></div>';
    document.body.append(p);
    const url = $('.lp-url', p);
    url.onfocus = () => url.select();
    $('.lp-copy', p).onclick = async () => linkStatus(p, await copyOrSelect(url.value, url));
    $('.lp-open', p).onclick = () => invoke('open_link', { url: url.value }).catch(e => toast('⚠ ' + e, 4000));
    $('.lp-close', p).onclick = () => p.classList.remove('show');
    p.addEventListener('keydown', e => { if (e.key === 'Escape') { e.stopPropagation(); p.classList.remove('show'); } });
  }
  $('.lp-url', p).value = r.url;
  linkStatus(p, r.copied);
  p.classList.add('show');
  $('.lp-url', p).focus();
}

function linkStatus(p, copied) {
  const s = $('.lp-status', p);
  s.classList.toggle('bad', !copied);
  s.textContent = copied ? `Copied. Paste it anywhere with ${MOD_KEY}V.`
    : `Couldn't copy it automatically. The link is selected: press ${MOD_KEY}C to copy it.`;
  if (!copied) $('.lp-url', p).select();
}

// An image for Ask AI: scaled so its long side is at most `max` pixels (enough to read screen
// text, and within every vision server's limits), PNG unless that is too big.
async function aiImage(dataUrl, max = 2000) {
  const img = new Image(); img.src = dataUrl; await img.decode();
  const k = Math.min(1, max / Math.max(img.naturalWidth, img.naturalHeight));
  const c = document.createElement('canvas');
  c.width = Math.max(1, Math.round(img.naturalWidth * k)); c.height = Math.max(1, Math.round(img.naturalHeight * k));
  const g = c.getContext('2d'); g.imageSmoothingQuality = 'high'; g.drawImage(img, 0, 0, c.width, c.height);
  const png = c.toDataURL('image/png');
  return png.length < 4.5e6 ? png : c.toDataURL('image/jpeg', 0.9);
}

function fmtTime(ms) {
  const s = Math.floor(ms / 1000);
  return `${String(Math.floor(s / 60)).padStart(2, '0')}:${String(s % 60).padStart(2, '0')}`;
}

// The actions every capture has, in the same place and order wherever one is shown (gallery and
// editor; image, video and GIF). An action that a kind does not have is greyed out, not moved.
// `on` maps each name to its handler; returns the buttons by name, plus `set` and `resetDelete`.
const CAPTURE_ACTIONS = [
  ['copy', '⧉', 'Copy (⌘C)'],
  ['text', 'Aa', 'Copy the text in this image (read on this Mac)'],
  ['ask', '✦', 'Ask AI about this screenshot'],
  ['share', '🔗', 'Upload and copy a public link'],
  ['print', '⎙', 'Print (⌘P)'],
  ['open', '⤴︎', 'Open in the default app'],
  ['reveal', '📂', 'Show in Finder'],
  ['remove', '🗑', 'Move to Trash'],
];
function captureBar(root, on) {
  root.classList.add('acts');
  const bar = {
    /** Change what a button says and whether it can be used. */
    set(name, title, enabled = true) {
      const b = bar[name];
      b.title = platformText(title); b.setAttribute('aria-label', b.title); b.disabled = !enabled;
    },
    resetDelete() {
      bar.remove.classList.remove('primary', 'confirm');
      bar.remove.textContent = '🗑';
      bar.set('remove', 'Move to Trash');
    },
  };
  for (const [name, glyph, title] of CAPTURE_ACTIONS) {
    const b = document.createElement('button');
    b.className = 'icon' + (name === 'remove' ? ' danger' : '');
    b.textContent = glyph; b.onclick = on[name];
    bar[name] = b; bar.set(name, title);
    root.append(b);
  }
  // Delete asks for a second click.
  bar.remove.onclick = () => {
    if (bar.remove.classList.contains('confirm')) return on.remove();
    const linked = on.linked?.();
    bar.remove.classList.add('primary', 'confirm');
    bar.remove.textContent = linked ? 'Delete + link?' : 'Delete?';
    bar.set('remove', linked ? 'Click again to move it to Trash and remove its link' : 'Click again to move it to Trash');
  };
  return bar;
}
