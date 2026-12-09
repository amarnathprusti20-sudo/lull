// Lull's window UI: the tab column or strip, the address field and menus.
// Behaviour follows Search for Mac (MIT, see LICENSE-Search). Rust owns the
// state; this page draws it and reports clicks, keys and where things are.
'use strict';

const wv = window.chrome && window.chrome.webview;
const post = m => wv && wv.postMessage(m);
window.addEventListener('error', e => post({ t: 'log', text: e.message + ' @' + e.lineno }));
const $ = (s, r = document) => r.querySelector(s);
const el = (tag, cls, text) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
};
const G = { back: '', fwd: '', reload: '', stop: '', min: '', max: '', restore: '', close: '', plus: '', search: '', clock: '' };
const RING = '<svg viewBox="0 0 10 10"><circle cx="5" cy="5" r="4.3" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-dasharray="21.07 27.02"/></svg>';

let S = null;          // last state from Rust
const ui = {
  field: null,         // the address field in use
  menu: false,
  slide: false,
  slideTimer: 0,
  renaming: null,
  seq: 0,
  regions: '',
  rows: new Map(),     // tab id -> row element (column)
  pills: new Map(),    // tab id -> pill element (strip)
  drag: null,
};

const col = $('#col'), strip = $('#strip'), hole = $('#hole');

// ---------------------------------------------------------------- messages

wv && wv.addEventListener('message', e => {
  const m = e.data;
  if (m.t === 'state') { S = m; render(); }
  else if (m.t === 'field') openField(m.mode);
  else if (m.t === 'suggest') gotSuggest(m);
  else if (m.t === 'closeField') closeField(true);
  else if (m.t === 'rewind') gotRewind(m);
});

const active = () => S && S.tabs.find(t => t.id === S.active);
const P = k => S ? S.prefs[k] : undefined;
const sidebar = () => !!P('sidebar');

// ---------------------------------------------------------------- render

function render() {
  if (!S) return;
  const b = document.body.classList;
  b.toggle('full', !!S.fullscreen);
  b.toggle('top', !sidebar());
  b.toggle('cards', sidebar() && !!P('layout.cards'));
  // Folded with Ctrl+S, the card goes edge to edge with square corners.
  b.toggle('e2e', sidebar() && !!P('layout.cards') && S.folded && !P('sidebar.hides'));
  b.toggle('edge', sidebar() && !P('layout.cards'));
  b.toggle('roomy', !!P('sidebar.roomy'));
  b.toggle('compact', !!P('tabs.compact'));
  b.toggle('contrast', !!P('tabs.highContrast'));
  b.toggle('dim', !!P('tabs.sleep.dim'));

  placeHole();
  renderHelm();
  if (sidebar()) renderColumn(); else renderStrip();
  renderLine();
  renderBlank();
  renderChip();
  renderSensor();
  if (ui.field && ui.field.kind === 'float') placeFloat();
  sendRegions();
}

function box(e, r) {
  e.style.left = r.x + 'px'; e.style.top = r.y + 'px';
  e.style.width = r.w + 'px'; e.style.height = r.h + 'px';
}

// The page's way in and out as the column folds: the same timing as Rust's.
const FOLD_EASE = 'cubic-bezier(.25, .8, .25, 1)';

function placeHole() {
  hole.style.transition = S.anim
    ? ['left', 'top', 'width', 'height', 'border-radius'].map(p => `${p} ${S.anim}ms ${FOLD_EASE}`).join(', ')
    : 'none';
  box(hole, S.hole);
  const row = $('#row');
  const page = sidebar() && P('layout.cards') && P('address.shown') && P('address.place') === 'page';
  row.hidden = !page || S.fullscreen;
  if (page) box(row, { x: S.hole.x, y: S.hole.y, w: S.hole.w, h: S.card.y - S.hole.y });
}

function door(glyph, cls, onClick, title) {
  const d = el('button', 'door ' + (cls || ''), glyph);
  if (title) d.title = title;
  if (onClick) d.addEventListener('click', onClick);
  return d;
}

function helmDoors() {
  const a = active();
  const out = [];
  if (!P('helm.back.hidden')) out.push(rewindable(door(G.back, 'back' + (S.back ? '' : ' dim'), null, 'Back'), true));
  if (!P('helm.forward.hidden')) out.push(rewindable(door(G.fwd, 'fwd' + (S.forward ? '' : ' dim'), null, 'Forward'), false));
  if (!P('helm.reload.hidden')) {
    const loading = a && a.loading;
    const d = door(loading ? G.stop : G.reload, 'reload' + (a && !a.blank ? '' : ' dim'), () => post({ t: loading ? 'stop' : 'reload' }), loading ? 'Stop' : 'Reload');
    // Its menu's second item is the reason for it: a hard reload has no button.
    if (!loading && a && !a.blank) d.addEventListener('contextmenu', e => {
      e.preventDefault();
      const r = d.getBoundingClientRect();
      showMenu(r.left, r.bottom + 4, [
        ['Reload Page', () => post({ t: 'reload' }), true],
        ['Reload Page Without Cache', () => post({ t: 'reloadHard' }), true],
      ]);
    });
    out.push(d);
  }
  return out;
}

/// Back or Forward: a click goes one page; held or right-clicked, a list of
/// every page that way, nearest at the top.
function rewindable(d, back) {
  let timer = 0, held = false;
  const ask = () => {
    held = true;
    const r = d.getBoundingClientRect();
    post({ t: 'rewind', back, x: r.left, y: r.bottom + 4 });
  };
  d.addEventListener('pointerdown', e => {
    if (e.button !== 0) return;
    held = false;
    clearTimeout(timer);
    timer = setTimeout(ask, 450);
  });
  const stop = () => clearTimeout(timer);
  d.addEventListener('pointerup', stop);
  d.addEventListener('pointerleave', stop);
  d.addEventListener('click', e => {
    if (held) { held = false; return; }
    post({ t: back ? 'back' : 'forward', how: e.ctrlKey ? (e.shiftKey ? 'new' : 'background') : 'here' });
  });
  d.addEventListener('contextmenu', e => { e.preventDefault(); stop(); ask(); });
  return d;
}

function gotRewind(m) {
  showMenu(m.x, m.y, m.items.map(it => [it.title, e => post({
    t: 'rewindGo', entry: it.entry, steps: it.steps, back: m.back, url: it.url,
    how: e && e.ctrlKey ? (e.shiftKey ? 'new' : 'background') : 'here',
  }), true, it.icon || 'globe', it.url]));
}

function capDoors() {
  return [
    door(G.min, 'cap min', null, 'Minimise'),
    door(S.maximized ? G.restore : G.max, 'cap max', null, S.maximized ? 'Restore' : 'Maximise'),
    door(G.close, 'cap close', null, 'Close'),
  ];
}

function renderHelm() {
  const doors = helmDoors();
  if (sidebar()) {
    const narrow = P('sidebar.width') < 176;
    $('.helm', col).replaceChildren(...(narrow ? [] : doors));
    $('.helmrow', col).replaceChildren(...(narrow ? doors : []));
    $('.caps', col).replaceChildren(...capDoors());
    $('.caps', strip).replaceChildren();
  } else {
    const left = !!P('toolbar.left');
    $('.lead', strip).replaceChildren(...(left ? doors : []));
    $('.trail', strip).replaceChildren(...(left ? [] : doors));
    $('.caps', strip).replaceChildren(...capDoors());
    $('.caps', col).replaceChildren();
  }
}

// ---- tab marks and labels

function mark(t) {
  const m = el('span', 'mark');
  if (t.blank) return m;
  if (t.icon && P('glyph') !== 'letters') {
    const img = el('img');
    img.src = t.icon;
    img.onerror = () => { m.replaceChildren(el('span', 'letter', t.letter)); };
    m.append(img);
  } else {
    m.append(el('span', 'letter', t.letter));
  }
  return m;
}

function restSpan(rest) {
  const r = el('span', 'rest');
  if (!rest) return r;
  if (rest.insecure) r.append(el('span', 'insecure', 'Not secure'));
  r.append(el('span', 'lead', rest.lead), el('span', 'name', rest.name), el('span', 'tail', rest.tail));
  return r;
}

function fillRow(row, t) {
  const key = [t.title, t.icon, t.letter, t.blank, P('glyph'), JSON.stringify(t.rest)].join('|');
  if (row.dataset.key !== key && !row.querySelector('input')) {
    row.dataset.key = key;
    const label = el('span', 'label');
    label.append(el('span', 'title', t.title), restSpan(t.rest));
    const slot = el('span', 'slot');
    const ring = el('span', 'ring'); ring.innerHTML = RING;
    const x = el('button', 'x'); x.title = 'Close Tab';
    x.addEventListener('pointerdown', e => e.stopPropagation());
    x.addEventListener('click', e => { e.stopPropagation(); post({ t: 'close', id: t.id }); });
    slot.append(ring, x);
    row.replaceChildren(mark(t), label, slot);
  }
  row.title = t.title;
  const c = row.classList;
  c.toggle('live', t.id === S.active);
  c.toggle('loading', !!t.loading);
  c.toggle('asleep', !!t.asleep);
  c.toggle('has-rest', !!t.rest);
}

function makeRow(t, rows) {
  const row = el('div', 'tab');
  row.dataset.id = t.id;
  row.addEventListener('pointerdown', e => tabDown(e, row));
  row.addEventListener('auxclick', e => { if (e.button === 1) post({ t: 'close', id: +row.dataset.id }); });
  row.addEventListener('mousedown', e => { if (e.button === 1) e.preventDefault(); });
  row.addEventListener('contextmenu', e => { e.preventDefault(); tabMenu(+row.dataset.id, e.clientX, e.clientY); });
  rows.set(t.id, row);
  return row;
}

// A tab closing: it fades where it was, and the rows after it slide into
// its place rather than jumping.
const CLOSE_MS = matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : 180;
const CLOSE_EASE = 'cubic-bezier(.2, .9, .25, 1)';

/// Before the rows change: if a tab has gone, note where everything was and
/// leave a fading copy of its row. Hand the result to slideFrom afterwards.
function closingStart(container, rows) {
  if (!CLOSE_MS) return null;
  const open = new Set(S.tabs.map(t => t.id));
  const gone = [...rows].filter(([id]) => !open.has(id)).map(([, row]) => row);
  if (!gone.length) return null;
  const was = new Map();
  for (const c of container.children) if (!c.classList.contains('ghost')) was.set(c, c.getBoundingClientRect());
  for (const row of gone) fadeGhost(row);
  return was;
}

/// A copy of the closed row, left where it was, fading out.
function fadeGhost(row) {
  if (!row.offsetWidth) return;
  const g = row.cloneNode(true);
  g.classList.add('ghost');
  g.removeAttribute('data-id');
  Object.assign(g.style, { position: 'absolute', left: row.offsetLeft + 'px', top: row.offsetTop + 'px', width: row.offsetWidth + 'px', height: row.offsetHeight + 'px', margin: '0', pointerEvents: 'none' });
  row.parentNode.append(g);
  g.animate([{ opacity: 1, transform: 'scale(1)' }, { opacity: 0, transform: 'scale(.96)' }], { duration: CLOSE_MS, easing: 'ease-out' })
    .finished.then(() => g.remove(), () => g.remove());
}

/// Rows that moved play the move back from where they were.
function slideFrom(was) {
  if (!was) return;
  for (const [c, r] of was) {
    if (!c.isConnected) continue;
    const n = c.getBoundingClientRect();
    const dx = r.left - n.left, dy = r.top - n.top;
    if (dx || dy) c.animate([{ transform: `translate(${dx}px, ${dy}px)` }, { transform: 'none' }], { duration: CLOSE_MS, easing: CLOSE_EASE });
  }
}

function syncRows(container, rows, before) {
  const seen = new Set();
  const order = [];
  for (const t of S.tabs) {
    seen.add(t.id);
    const row = rows.get(t.id) || makeRow(t, rows);
    fillRow(row, t);
    order.push(row);
  }
  for (const [id, row] of rows) if (!seen.has(id)) { row.remove(); rows.delete(id); }
  order.forEach((row, i) => {
    const at = container.children[i];
    if (at !== row) container.insertBefore(row, at || before || null);
  });
}

function newTabRow() {
  const q = el('div', 'quiet newtab');
  q.append(el('span', 'plus', G.plus), el('span', null, 'New tab'));
  q.addEventListener('click', () => post({ t: 'newTab' }));
  return q;
}

function renderColumn() {
  ui.pills.forEach(p => p.remove()); ui.pills.clear();
  const w = P('sidebar.width');
  const right = P('sidebar.position') === 'right';
  col.style.width = w + 'px';
  col.classList.toggle('right', right);
  const folded = S.folded;
  foldPanel(col, folded);
  col.classList.toggle('slid', folded && ui.slide);
  if (folded && ui.slide) col.style.width = w + 'px';

  const list = $('.list', col);
  let add = list.querySelector('.newtab');
  const top = P('tabs.newPlace') === 'top';
  if (P('column.newTab.hidden')) { add && add.remove(); add = null; }
  else if (!add) { add = newTabRow(); }
  const was = closingStart(list, ui.rows);
  if (add) { add.remove(); }
  // Keep only tab rows while syncing, then put the New tab row back.
  syncRows(list, ui.rows, null);
  if (add) {
    if (top) list.prepend(add); else list.append(add);
  }
  slideFrom(was);
}

/// Fold or unfold a panel; on Ctrl+S it slides, alongside the page.
function foldPanel(panel, folded) {
  if (ui.lastFold === undefined) ui.lastFold = S.folded;
  if (S.folded !== ui.lastFold) {
    ui.lastFold = S.folded;
    if (S.anim && !ui.slide) {
      clearTimeout(ui.foldTimer);
      panel.classList.remove('folding', 'unfolding', 'folded');
      panel.classList.add(S.folded ? 'folding' : 'unfolding');
      panel.style.setProperty('--fold', S.anim + 'ms');
      ui.folding = panel;
      ui.foldTimer = setTimeout(() => {
        ui.folding = null;
        panel.classList.remove('folding', 'unfolding');
        render();
      }, S.anim);
      return;
    }
  }
  if (ui.folding === panel) return;
  panel.classList.toggle('folded', folded && !ui.slide);
}

function renderStrip() {
  ui.rows.forEach(r => r.remove()); ui.rows.clear();
  foldPanel(strip, S.folded);
  strip.classList.toggle('slid', S.folded && ui.slide);
  const tabs = $('.tabs', strip);
  let add = tabs.querySelector('.add');
  if (!add) {
    add = door(G.plus, 'add', () => post({ t: 'newTab' }), 'New tab');
  }
  const was = closingStart(tabs, ui.pills);
  add.remove();
  syncRows(tabs, ui.pills, null);
  tabs.append(add);
  // Fixed 186 wide; give way evenly when crowded; mark only under 104; 36 at least.
  const avail = strip.clientWidth - [...strip.children].filter(c => c !== tabs).reduce((s, c) => s + c.offsetWidth, 0) - 8 * (strip.children.length) - 30;
  const n = S.tabs.length;
  const w = Math.max(36, Math.min(186, (avail - 2 * (n - 1)) / Math.max(1, n)));
  for (const p of ui.pills.values()) {
    p.style.width = w + 'px';
    p.classList.toggle('narrow', w < 104);
  }
  slideFrom(was);
}

// ---- address line (address.shown)

function renderLine() {
  const want = !!P('address.shown') && !S.fullscreen;
  const where = sidebar() ? (P('address.place') === 'page' && P('layout.cards') ? $('#row') : $('.line-slot', col)) : $('.line-slot', strip);
  for (const slot of [$('.line-slot', col), $('.line-slot', strip), $('#row')]) {
    if (slot !== where || !want) {
      const old = slot.querySelector('.line');
      if (old && !(ui.field && ui.field.root === old)) old.remove();
    }
  }
  if (!want) return;
  let line = where.querySelector('.line');
  if (!line) {
    line = el('div', 'line');
    const shown = el('span', 'shown');
    line.append(shown);
    line.addEventListener('mousedown', e => {
      if (ui.field && ui.field.root === line) return;
      e.preventDefault();
      startLineEdit(line);
    });
    where.append(line);
  }
  line.classList.toggle('medium', P('address.width') === 'medium');
  if (!(ui.field && ui.field.root === line)) {
    const a = active();
    const shown = el('span', 'shown');
    if (a && a.rest) shown.append(...restSpan(a.rest).childNodes);
    else shown.textContent = a && !a.blank ? a.edit : '';
    if (!shown.textContent) { shown.textContent = 'Enter a web address'; shown.style.opacity = .5; }
    line.replaceChildren(shown);
  }
}

// ---- blank tab page

function renderBlank() {
  const a = active();
  const blank = $('#blank');
  const show = a && a.blank && !S.fullscreen;
  blank.hidden = !show;
  if (!show) {
    if (ui.field && ui.field.kind === 'blank') { ui.field = null; }
    blank.replaceChildren();
    return;
  }
  box(blank, S.card);
  const cards = sidebar() && P('layout.cards');
  const rowAbove = S.card.y > S.hole.y;
  blank.style.borderRadius = cards ? (rowAbove ? '0 0 10px 10px' : '10px') : '0';
  if (!blank.firstChild || blank.dataset.tab !== String(a.id)) {
    blank.dataset.tab = a.id;
    const center = el('div', 'center');
    center.style.top = `calc(50% - 85px)`;
    const f = makeField('blank', 'Enter a web address');
    center.append(f.root, f.list);
    blank.replaceChildren(center);
    blank._field = f;
    if (!ui.field) ui.field = f;
  }
}

// ---- site card: what a click on the tab you're on shows under its address
// (Search's SiteCard): the site, its connection, Copy Address and whether
// the blocker works there. It goes when you type or use one of its lines.

function siteCard() {
  const a = active(), site = S && S.site;
  if (!a || !site) return null;
  const card = el('div', 'card');
  card.addEventListener('mousedown', e => e.preventDefault());
  const row = (title, keys, act) => {
    const r = el('div', 'ci');
    r.append(el('span', 'ci-t', title));
    if (keys) r.append(el('span', 'ci-k', keys));
    r.addEventListener('click', () => { closeField(true); act(); });
    return r;
  };
  card.append(el('div', 'ch', site.name));
  if (site.secure !== null) {
    const c = el('div', 'ci plain' + (site.secure ? '' : ' warn'));
    c.append(el('span', 'ci-t', site.secure ? 'Connection is secure' : 'Connection is not secure'));
    card.append(c);
  }
  card.append(row('Copy Address', 'Ctrl+Shift+C', () => post({ t: 'copy', id: a.id, kind: 'address' })));
  if (site.blocker) {
    card.append(el('div', 'sep'));
    const r = el('div', 'ci');
    r.title = 'Turn off here if the site breaks; the page reloads';
    const sw = el('span', 'switch' + (site.blocking ? ' on' : ''));
    sw.setAttribute('role', 'switch');
    sw.setAttribute('aria-checked', String(site.blocking));
    sw.setAttribute('aria-label', 'Block Ads and Trackers on ' + site.blocker);
    r.append(el('span', 'ci-t', 'Block Ads and Trackers'), sw);
    r.addEventListener('click', () => {
      const on = !site.blocking;
      sw.classList.toggle('on', on);
      post({ t: 'cardBlocker', id: a.id, on });
      setTimeout(() => closeField(true), 150);
    });
    card.append(r);
  }
  return card;
}

// ---- blocked pop-up sign

function renderChip() {
  const a = active();
  const chip = $('#chip');
  chip.hidden = !(a && a.blocked) || S.fullscreen;
  if (chip.hidden) return;
  chip.replaceChildren();
  const open = el('button', 'open', 'Open');
  open.onclick = () => post({ t: 'openBlocked', id: a.id });
  chip.append(el('span', null, 'Pop-up blocked'), open, door(G.close, '', () => post({ t: 'dismissBlocked', id: a.id }), 'Dismiss'));
  chip.style.top = (S.card.y + 10) + 'px';
  chip.style.left = (S.card.x + S.card.w - 10) + 'px';
  chip.style.transform = 'translateX(-100%)';
}

// ---- folded column / strip

function renderSensor() {
  const sensor = $('#sensor');
  const folded = S.folded;
  sensor.classList.toggle('on', folded && !S.fullscreen && !ui.slide);
  if (!folded) { ui.slide = false; return; }
  if (sidebar()) {
    const right = P('sidebar.position') === 'right';
    const w = P('layout.cards') ? 8 : 6;
    box(sensor, { x: right ? innerWidth - w : 0, y: 0, w, h: innerHeight });
  } else {
    box(sensor, { x: 0, y: 0, w: innerWidth, h: 6 });
  }
}

// Matches the slide-out in app.css; none when Windows' animation effects are off.
const LEAVE_MS = matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : 160;
$('#sensor').addEventListener('pointerenter', () => { ui.slide = true; clearTimeout(ui.slideTimer); render(); });
for (const panel of [col, strip]) {
  panel.addEventListener('pointerleave', () => {
    if (!ui.slide || ui.menu || ui.field && ui.field.kind !== 'blank' && ui.field.kind !== 'float') return;
    clearTimeout(ui.slideTimer);
    ui.slideTimer = setTimeout(() => {
      // Slide back out, then fold away.
      panel.classList.add('leaving');
      ui.slideTimer = setTimeout(() => { panel.classList.remove('leaving'); ui.slide = false; render(); }, LEAVE_MS);
    }, 350);
  });
  panel.addEventListener('pointerenter', () => { clearTimeout(ui.slideTimer); panel.classList.remove('leaving'); });
}

// ---------------------------------------------------------------- tabs: click, drag, menu

function tabDown(e, row) {
  if (e.button !== 0 || e.target.closest('.x') || row.querySelector('input')) return;
  const id = +row.dataset.id;
  const wasLive = id === S.active;
  const vertical = sidebar();
  const start = vertical ? e.clientY : e.clientX;
  const container = row.parentElement;
  ui.drag = { id, row, start, moved: false };
  row.setPointerCapture(e.pointerId);
  if (!wasLive) post({ t: 'activate', id });     // selected on mouse-down

  const move = ev => {
    const d = (vertical ? ev.clientY : ev.clientX) - start;
    if (!ui.drag.moved && Math.abs(d) < 4) return;
    ui.drag.moved = true;
    row.classList.add('dragging');
    row.style.transform = vertical ? `translateY(${d}px)` : `translateX(${d}px)`;
  };
  const up = ev => {
    row.removeEventListener('pointermove', move);
    row.removeEventListener('pointerup', up);
    row.removeEventListener('pointercancel', up);
    const drag = ui.drag; ui.drag = null;
    row.classList.remove('dragging');
    row.style.transform = '';
    if (drag && drag.moved) {
      const pos = vertical ? ev.clientY : ev.clientX;
      const others = [...container.querySelectorAll('.tab:not(.ghost)')].filter(r => r !== row);
      let to = others.length;
      for (let i = 0; i < others.length; i++) {
        const r = others[i].getBoundingClientRect();
        const mid = vertical ? r.top + r.height / 2 : r.left + r.width / 2;
        if (pos < mid) { to = i; break; }
      }
      post({ t: 'move', id, to });
    } else if (wasLive && ev.type === 'pointerup') {
      startTabEdit(row);                            // the live tab: edit its address
    }
  };
  row.addEventListener('pointermove', move);
  row.addEventListener('pointerup', up);
  row.addEventListener('pointercancel', up);
}

for (const area of [$('.list', col), $('.tabs', strip), $('.band', col)]) {
  area.addEventListener('dblclick', e => {
    if (e.target === area || e.target.classList.contains('spring')) post({ t: 'newTab' });
  });
}
strip.addEventListener('dblclick', e => { if (e.target === strip) post({ t: 'newTab' }); });

function tabMenu(id, x, y) {
  const t = S.tabs.find(t => t.id === id);
  if (!t) return;
  const i = S.tabs.indexOf(t);
  const sideways = !sidebar();
  const page = !t.blank;
  showMenu(x, y, [
    ['Rename…', () => startRename(id), true],
    ['Duplicate', () => post({ t: 'duplicate', id }), page],
    null,
    ['Copy Address', () => post({ t: 'copy', id, kind: 'address' }), page],
    ['Copy as Markdown Link', () => post({ t: 'copy', id, kind: 'markdown' }), page],
    ['Copy Clean Link', () => post({ t: 'copy', id, kind: 'clean' }), page],
    null,
    [t.muted ? 'Unmute Tab' : 'Mute Tab', () => post({ t: 'mute', id }), page],
    null,
    ['Close Tab', () => post({ t: 'close', id }), true],
    ['Close Other Tabs', () => post({ t: 'closeOthers', id }), S.tabs.length > 1],
    [sideways ? 'Close Tabs to the Left' : 'Close Tabs Above', () => post({ t: 'closeAbove', id }), i > 0],
    [sideways ? 'Close Tabs to the Right' : 'Close Tabs Below', () => post({ t: 'closeBelow', id }), i < S.tabs.length - 1],
    null,
    ['Reopen Closed Tab', () => post({ t: 'reopen' }), S.canReopen],
  ]);
}

function showMenu(x, y, items) {
  const m = $('#menu');
  m.replaceChildren();
  for (const it of items) {
    if (!it) { m.append(el('div', 'sep')); continue; }
    const [label, act, on, icon, tip] = it;
    const mi = el('div', 'mi' + (on ? '' : ' off'));
    if (icon) {
      const g = el('span', 'mi-icon');
      if (icon === 'globe') { g.textContent = ''; g.classList.add('glyph'); }
      else { const img = el('img'); img.src = icon; img.onerror = () => { img.remove(); g.textContent = ''; g.classList.add('glyph'); }; g.append(img); }
      mi.append(g);
    }
    mi.append(el('span', 'mi-label', label));
    if (tip) mi.title = tip;
    mi.addEventListener('click', e => { hideMenu(); act(e); });
    m.append(mi);
  }
  m.hidden = false;
  const r = m.getBoundingClientRect();
  m.style.left = Math.min(x, innerWidth - r.width - 6) + 'px';
  m.style.top = Math.min(y, innerHeight - r.height - 6) + 'px';
  ui.menu = true;
  sendRegions();
}

function hideMenu() {
  $('#menu').hidden = true;
  ui.menu = false;
  sendRegions();
}

document.addEventListener('pointerdown', e => {
  if (ui.menu && !e.target.closest('#menu')) { hideMenu(); e.stopPropagation(); }
}, true);
document.addEventListener('contextmenu', e => e.preventDefault());

function startRename(id) {
  const row = (sidebar() ? ui.rows : ui.pills).get(id);
  const t = S.tabs.find(t => t.id === id);
  if (!row || !t) return;
  const input = el('input', 'rename');
  input.value = t.named ? t.title : '';
  input.placeholder = t.title;
  const label = row.querySelector('.label');
  label.replaceWith(input);
  ui.renaming = id;
  sendRegions();
  input.focus();
  input.select();
  const done = save => {
    if (ui.renaming !== id) return;
    ui.renaming = null;
    if (save) post({ t: 'rename', id, text: input.value });
    row.dataset.key = '';
    render();
  };
  input.addEventListener('keydown', e => {
    if (e.key === 'Enter') done(true);
    else if (e.key === 'Escape') done(false);
    e.stopPropagation();
  });
  input.addEventListener('blur', () => done(true));
}

// ---------------------------------------------------------------- address field

const PLACEHOLDER = {
  blank: 'Enter a web address',
  float: 'This tab: enter a web address',
};

/// A field and its suggestion list. kind: blank | float | inline | line
function makeField(kind, placeholder) {
  const f = { kind, typed: '', items: [], search: false, engine: '', pick: -1, seq: 0, complete: true };
  if (kind === 'inline') {
    f.input = el('input', 'edit');
    f.root = f.input;
  } else if (kind === 'line') {
    f.input = el('input');
    f.root = null;
  } else {
    f.root = el('div', 'field');
    f.input = el('input');
    f.root.append(f.input);
  }
  f.input.placeholder = placeholder || '';
  f.input.spellcheck = false;
  f.input.autocomplete = 'off';
  f.list = el('div', 'sugg');
  f.input.addEventListener('focus', () => { if (f.kind === 'blank' && (!ui.field || ui.field.kind === 'blank')) ui.field = f; });
  f.input.addEventListener('input', e => fieldInput(f, e));
  f.input.addEventListener('keydown', e => fieldKey(f, e));
  return f;
}

function fieldInput(f, e) {
  const v = f.input.value;
  f.typed = v.slice(0, f.input.selectionStart === f.input.selectionEnd ? v.length : f.input.selectionStart);
  f.pick = -1;
  f.complete = !(e && e.inputType && e.inputType.startsWith('delete'));
  if (f.kind === 'inline' || f.kind === 'line') placePop();
  if (f.kind === 'blank') post({ t: 'draft', id: S.active, has: v.length > 0 });
  if (!f.typed.trim()) { f.items = []; f.search = false; drawList(f); return; }
  f.seq = ++ui.seq;
  post({ t: 'suggest', text: f.typed, seq: f.seq });
}

function gotSuggest(m) {
  const f = ui.field;
  if (!f || m.seq !== f.seq) return;
  f.items = m.items || [];
  f.search = m.search;
  f.engine = m.engine;
  const input = f.input;
  if (f.complete && m.completion && input.value === f.typed && input.selectionEnd === input.value.length) {
    input.value = f.typed + m.completion;
    input.setSelectionRange(f.typed.length, input.value.length);
  }
  drawList(f);
}

function rowsOf(f) {
  const rows = f.items.map(it => ({ url: it.url, title: it.title || it.key, key: it.key }));
  if (f.search && f.typed.trim()) rows.push({ search: true, title: f.typed.trim() });
  return rows;
}

function drawList(f) {
  const rows = rowsOf(f);
  f.list.replaceChildren(...rows.map((r, i) => {
    const item = el('div', 'item' + (i === f.pick ? ' pick' : ''));
    if (r.search) {
      item.append(el('span', 'glyph', G.search), el('span', 't', r.title), el('span', 'u', '— Search with ' + f.engine));
    } else {
      const m = el('span', 'mark');
      m.append(el('span', 'letter', (r.key || '?').replace(/^www\./, '').charAt(0).toUpperCase()));
      item.append(m, el('span', 't', r.title), el('span', 'u', r.key));
    }
    item.addEventListener('mousedown', e => { e.preventDefault(); f.pick = i; submit(f, e); });
    return item;
  }));
  placePop();
  sendRegions();
}

function submit(f, e) {
  const rows = rowsOf(f);
  const picked = f.pick >= 0 ? rows[f.pick] : null;
  const text = picked ? (picked.search ? f.typed : picked.url) : f.input.value;
  if (!text.trim()) return;
  const how = e.ctrlKey ? (e.shiftKey ? 'new' : 'background') : 'here';
  const shift = e.shiftKey && !e.ctrlKey && !picked;
  post({ t: 'go', text, how, shift });
  if (f.kind === 'blank') { post({ t: 'draft', id: S.active, has: false }); }
  closeField(false);
}

function fieldKey(f, e) {
  const n = rowsOf(f).length;
  if (e.key === 'ArrowDown') { e.preventDefault(); if (n) { f.pick = (f.pick + 1) % n; drawList(f); } }
  else if (e.key === 'ArrowUp') { e.preventDefault(); if (n) { f.pick = f.pick <= 0 ? n - 1 : f.pick - 1; drawList(f); } }
  else if (e.key === 'Enter') { e.preventDefault(); submit(f, e); }
  else if (e.key === 'Backspace' && f.input.selectionStart !== f.input.selectionEnd && f.input.selectionEnd === f.input.value.length && f.input.value.startsWith(f.typed) && f.input.selectionStart === f.typed.length) {
    // Backspace takes the completion away, nothing more.
    e.preventDefault();
    f.input.value = f.typed;
    f.complete = false;
  }
  else if (e.key === 'Escape') {
    e.preventDefault();
    if (f.pick >= 0) { f.pick = -1; drawList(f); }
    else if (f.kind === 'blank' && f.input.value) {
      f.input.value = ''; f.typed = ''; f.items = []; drawList(f);
      post({ t: 'draft', id: S.active, has: false });
    }
    else if (f.kind === 'blank') post({ t: 'escapeBlank' });
    else closeField(true);
  }
}

/// Rust asked for the field: on a blank tab, the centred one; over a page, floating.
function openField(mode) {
  if (!S) return;
  if (mode === 'blank') {
    closeField(false, true);
    renderBlank();
    const f = $('#blank')._field;
    ui.field = f || null;
    if (f && f.kind === 'blank') {
      f.input.focus();
      const end = f.input.value.length;
      f.input.setSelectionRange(end, end);
    }
    return;
  }
  const a = active();
  closeField(false, true);
  const f = makeField('float', PLACEHOLDER.float);
  const fl = $('#float');
  const center = el('div', 'center');
  center.append(f.root, f.list);
  fl.replaceChildren(el('div', 'cover'), center);
  fl.hidden = false;
  fl.querySelector('.cover').addEventListener('mousedown', e => { e.preventDefault(); closeField(true); });
  ui.field = f;
  placeFloat();
  f.input.value = a ? a.edit : '';
  f.input.focus();
  f.input.select();
  sendRegions();
}

function placeFloat() {
  const fl = $('#float');
  box(fl.querySelector('.cover'), S.card);
  const c = fl.querySelector('.center');
  c.style.left = S.card.x + 'px';
  c.style.width = S.card.w + 'px';
  c.style.right = 'auto';
  c.style.top = (S.card.y + S.card.h / 2 - 85) + 'px';
}

function startTabEdit(row) {
  const a = active();
  if (!a || ui.field && ui.field.kind === 'inline') return;
  closeField(false, true);
  const f = makeField('inline', 'Enter a web address');
  f.anchor = row;
  const label = row.querySelector('.label');
  if (!label) return;
  label.replaceWith(f.input);
  ui.field = f;
  f.input.value = a.edit;
  f.input.focus();
  f.input.select();
  f.input.addEventListener('blur', () => { if (ui.field === f) closeField(false); });
  post({ t: 'field', open: true });
  placePop();
  sendRegions();
}

function startLineEdit(line) {
  const a = active();
  closeField(false, true);
  const f = makeField('line', 'Enter a web address');
  f.root = line;
  f.anchor = line;
  line.replaceChildren(f.input);
  ui.field = f;
  f.input.value = a && !a.blank ? a.edit : '';
  f.input.focus();
  f.input.select();
  f.input.addEventListener('blur', () => { if (ui.field === f) closeField(false); });
  post({ t: 'field', open: true });
  placePop();
  sendRegions();
}

/// The list under an inline or line field floats over everything. Before
/// anything is typed, the site card stands in its place.
function placePop() {
  const pop = $('#pop');
  const f = ui.field;
  if (!f || !(f.kind === 'inline' || f.kind === 'line')) {
    pop.hidden = true;
    return;
  }
  if (!f.list.firstChild) {
    const card = !f.input.value || f.input.value === (active() || {}).edit ? siteCard() : null;
    if (!card) { pop.hidden = true; return; }
    pop.replaceChildren(card);
    const r = f.anchor.getBoundingClientRect();
    pop.style.left = Math.min(r.left, innerWidth - 240 - 8) + 'px';
    pop.style.top = (r.bottom + 6) + 'px';
    pop.style.width = 'auto';
    pop.hidden = false;
    return;
  }
  if (f.list.parentElement !== pop) pop.replaceChildren(f.list);
  const r = f.anchor.getBoundingClientRect();
  const w = Math.max(r.width, 360);
  pop.style.left = Math.min(r.left, innerWidth - w - 8) + 'px';
  pop.style.top = (r.bottom + 6) + 'px';
  pop.style.width = w + 'px';
  pop.hidden = false;
}

function closeField(refocusPage, quiet) {
  const f = ui.field;
  $('#pop').hidden = true;
  $('#pop').replaceChildren();
  if (!f) return;
  if (f.kind === 'blank') {
    if (!quiet) f.input.blur();
    return;
  }
  ui.field = null;
  if (f.kind === 'float') { $('#float').hidden = true; $('#float').replaceChildren(el('div', 'cover')); }
  // The row gets its label back: fillRow leaves a row holding an input alone.
  if (f.kind === 'inline' && f.anchor) { f.input.remove(); f.anchor.dataset.key = ''; }
  if (!quiet) post({ t: 'field', open: false });
  if (S) render();
  sendRegions();
}

// ---------------------------------------------------------------- sidebar resize

{
  const grip = $('.grip', col);
  grip.addEventListener('pointerdown', e => {
    if (e.button !== 0) return;
    grip.setPointerCapture(e.pointerId);
    grip.classList.add('on');
    const right = P('sidebar.position') === 'right';
    let frame = 0, w = P('sidebar.width');
    const move = ev => {
      w = Math.round(Math.max(120, Math.min(440, right ? innerWidth - ev.clientX : ev.clientX)));
      if (!frame) frame = requestAnimationFrame(() => { frame = 0; post({ t: 'sidebarWidth', w }); });
    };
    const up = () => {
      grip.classList.remove('on');
      grip.removeEventListener('pointermove', move);
      grip.removeEventListener('pointerup', up);
      post({ t: 'sidebarWidth', w, done: true });
    };
    grip.addEventListener('pointermove', move);
    grip.addEventListener('pointerup', up);
  });
  grip.addEventListener('dblclick', () => post({ t: 'sidebarWidth', w: 232, done: true }));
}

// ---------------------------------------------------------------- regions for hit-testing

function rect(e) {
  if (!e) return null;
  const r = e.getBoundingClientRect();
  if (!r.width || !r.height) return null;
  return { x: r.left, y: r.top, w: r.width, h: r.height };
}

function sendRegions() {
  if (!S) return;
  const R = { drag: [], nodrag: [], capture: [], min: null, max: null, close: null, full: false };
  if (!S.fullscreen) {
    const panel = sidebar() ? col : strip;
    const band = sidebar() ? $('.band', col) : strip;
    const b = rect(band);
    if (b) R.drag.push(b);
    for (const d of panel.querySelectorAll('.door:not(.cap), .tab:not(.ghost), .line, .add')) {
      const r = rect(d); if (r) R.nodrag.push(r);
    }
    R.min = rect(panel.querySelector('.cap.min'));
    R.max = rect(panel.querySelector('.cap.max'));
    R.close = rect(panel.querySelector('.cap.close'));
    for (const e of ['#menu', '#chip', '#pop', '#sensor.on']) {
      const n = $(e); if (n && !n.hidden) { const r = rect(n); if (r) R.capture.push(r); }
    }
    if (ui.slide) { const r = rect(panel); if (r) R.capture.push(r); }
    R.full = ui.menu || !!(ui.field && ui.field.kind !== 'blank') || ui.renaming != null;
  }
  const json = JSON.stringify(R);
  if (json === ui.regions) return;
  ui.regions = json;
  post({ t: 'regions', ...R });
}

addEventListener('resize', () => { if (S) render(); });
new ResizeObserver(() => sendRegions()).observe(document.body);

post({ t: 'ready' });
