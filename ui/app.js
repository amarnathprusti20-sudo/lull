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
  else if (m.t === 'notice') notice(m.text);
  else if (m.t === 'preview') gotPreview(m);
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
  renderLook();
  renderHint();
  renderVeils();
  renderSpaces();
  renderSplit();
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
  return out.concat(extDoors(), [moreDoor()]);
}

// Windows has no menu bar for Lull's commands, as the Mac does: they are
// here, with their keys.
function moreDoor() {
  const d = door('\uE712', 'more', null, 'More');
  d.addEventListener('click', () => {
    const r = d.getBoundingClientRect();
    const run = what => () => post({ t: 'do', what });
    const items = [
      ['New Tab', run('newTab'), true, null, null, 'Ctrl+T'],
      ['New Private Tab', run('newPrivateTab'), true, null, null, 'Ctrl+Shift+N'],
      ['Split View', run('splitView'), true, null, null, 'Ctrl+Alt+N'],
      ['Reopen Closed Tab', run('reopen'), true, null, null, 'Ctrl+Shift+T'],
      null,
      ['Bookmarks', run('bookmarks'), true, null, null, 'Ctrl+Shift+O'],
      ['Bookmark This Page', run('bookmark'), true, null, null, 'Ctrl+Shift+B'],
      ['Switch to a Tab…', run('searchTabs'), true, null, null, 'Ctrl+K'],
      ['Reading Mode', run('reader'), true, null, null, 'Ctrl+Shift+R'],
    ];
    const list = S.extensions || [];
    if (list.length) {
      items.push(null);
      for (const x of list) items.push([x.name + (x.ready ? '' : ' (loading)'), extPress(x), x.ready, x.icon || 'globe', x.pinned ? 'Pinned beside the address' : null]);
      for (const x of list) items.push([(x.pinned ? 'Unpin ' : 'Pin ') + x.name, () => post({ t: 'extPinUi', key: x.key, on: !x.pinned }), true]);
    }
    items.push(null, ['Find Extensions…', () => post({ t: 'extFind' }), true]);
    if (list.length) items.push(['Manage Extensions…', () => post({ t: 'extManage' }), true]);
    items.push(null, ['Settings', run('settings'), true, null, null, 'Ctrl+,']);
    showMenu(r.left, r.bottom + 4, items);
  });
  return d;
}

// Extensions (after Search's Extensions.swift): the pinned ones get a
// button; the More menu lists every one.
const extPress = x => () => { if (!x.popup) { notice(`${x.name} has no button page`); return; } post({ t: 'extPress', key: x.key }); };

function extDoors() {
  const list = S.extensions || [];
  if (!list.length) return [];
  const iconOf = (x, d) => {
    if (x.icon) { const img = el('img', 'exticon'); img.src = x.icon; d.textContent = ''; d.append(img); }
    else d.textContent = (x.name || '?').charAt(0).toUpperCase();
  };
  const out = [];
  for (const x of list.filter(x => x.pinned)) {
    const d = door('', 'ext', extPress(x), x.name);
    iconOf(x, d);
    d.addEventListener('contextmenu', e => {
      e.preventDefault();
      const r = d.getBoundingClientRect();
      showMenu(r.left, r.bottom + 4, [
        ['Unpin', () => post({ t: 'extPinUi', key: x.key, on: false }), true],
        ['Manage Extensions…', () => post({ t: 'extManage' }), true],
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

// The buttons are made again only when one of them changes: one swapped
// for a copy between a press and its release loses the click.
function renderHelm() {
  const doors = helmDoors();
  const key = [sidebar(), P('sidebar.width') < 176, !!P('toolbar.left'), S.maximized, ...doors.map(d => d.outerHTML)].join('|');
  if (key === ui.helmKey) return;
  ui.helmKey = key;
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
  const key = [t.title, t.icon, t.letter, t.blank, t.private, P('glyph'), JSON.stringify(t.rest)].join('|');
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
    // A private tab says so: an eye with a line through it.
    const shy = el('span', 'shy', '\uED1A'); shy.title = 'Private';
    row.replaceChildren(mark(t), label, ...(t.private ? [shy] : []), slot);
  }
  row.title = t.title;
  const c = row.classList;
  c.toggle('live', t.id === S.active);
  c.toggle('loading', !!t.loading);
  c.toggle('asleep', !!t.asleep);
  c.toggle('has-rest', !!t.rest);
  c.toggle('pinned', !!t.pin);
  const g = t.group && (S.groups || []).find(g => g.id === t.group);
  c.toggle('grouped', !!g);
  c.toggle('tucked', !!(g && g.collapsed));
  row.style.setProperty('--band', g && SPACE_RGB[g.colour] ? `rgb(${SPACE_RGB[g.colour]})` : '');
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

function syncRows(container, rows, before, list) {
  const seen = new Set();
  const order = [];
  for (const t of list || S.tabs) {
    seen.add(t.id);
    const row = rows.get(t.id) || makeRow(t, rows);
    fillRow(row, t);
    order.push(row);
  }
  for (const [id, row] of rows) if (!seen.has(id)) { row.remove(); rows.delete(id); }
  // Nothing moves when the order is already right: a row or group head
  // taken out and put back between a press and its release loses the click.
  const mine = new Set(order);
  const now = [...container.children].filter(c => mine.has(c));
  if (now.length === order.length && now.every((r, i) => r === order[i])) return;
  container.querySelectorAll(':scope > .ghead').forEach(h => h.remove());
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
  // A New tab row below the tabs stays where it is: taken out and put back
  // between a press and its release, it loses the click.
  const below = add && !top;
  if (add && !below) add.remove();
  if (below && add.parentNode !== list) list.append(add);
  syncRows(list, ui.rows, below ? add : null, S.tabs.filter(t => !t.pin));
  placeGroups(list, ui.rows);
  renderPins();
  if (add && !below) list.prepend(add);
  if (below && list.lastElementChild !== add) list.append(add);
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
  if (add.parentNode !== tabs) tabs.append(add);
  syncRows(tabs, ui.pills, add);
  placeGroups(tabs, ui.pills);
  if (tabs.lastElementChild !== add) tabs.append(add);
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
  box(blank, (S.split && S.split.pages.find(p => p.id === S.active)) || S.card);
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

// ---- reading mode's light and dark (Search's ReaderLook)

const LOOKS = [
  ['light', 'Light', '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"><circle cx="8" cy="8" r="2.8"/><path d="M8 1.5v1.6M8 12.9v1.6M1.5 8h1.6M12.9 8h1.6M3.4 3.4l1.1 1.1M11.5 11.5l1.1 1.1M3.4 12.6l1.1-1.1M11.5 4.5l1.1-1.1"/></svg>'],
  ['dark', 'Dark', '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round"><path d="M13.2 9.6A5.6 5.6 0 0 1 6.4 2.8a5.6 5.6 0 1 0 6.8 6.8z"/></svg>'],
  ['system', 'As the window is', '<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="5.6" fill="none" stroke="currentColor" stroke-width="1.3"/><path d="M8 2.4a5.6 5.6 0 0 1 0 11.2z" fill="currentColor"/></svg>'],
];

// While the page in front is its article, a quiet pill in the card's top
// right corner, in the article's own colours.
function renderLook() {
  const box = $('#look');
  box.hidden = !S.reader || S.fullscreen;
  if (box.hidden) return;
  const look = P('reader.look') || 'system';
  box.className = look === 'system' ? '' : 'as-' + look;
  box.replaceChildren(...LOOKS.map(([value, title, svg]) => {
    const b = el('button', value === look ? 'on' : '');
    b.innerHTML = svg;
    b.title = title;
    b.onclick = () => post({ t: 'readerLook', look: value });
    return b;
  }));
  box.style.top = (S.card.y + 14) + 'px';
  box.style.left = (S.card.x + S.card.w - 14) + 'px';
}

// ---- hiding things on the page (Search's Curtain and Hidden)

// While pointing: a dark pill that stays up as long as the mode does.
function renderHint() {
  const h = $('#hint');
  h.hidden = !S.picking || S.fullscreen;
  if (h.hidden) return;
  h.textContent = 'Click anything to hide it   Alt-click all like it   ↑↓ wider, narrower   Ctrl+Z undo   Esc done';
  h.style.left = (S.card.x + S.card.w / 2) + 'px';
  h.style.top = (S.card.y + S.card.h - 20) + 'px';
}

// Ctrl+Shift+U: what is hidden on this site, each one back with a click,
// and shown for as long as the pointer rests on its line.
function renderVeils() {
  const p = $('#veils');
  const H = S.hidden;
  p.hidden = !H || S.fullscreen;
  if (p.hidden) { ui.veilsAt = null; return; }
  const key = JSON.stringify(H);
  if (p._key !== key) {
    p._key = key;
    const head = el('div', 'head');
    head.append(el('span', 'title', H.host), door(G.close, 'x', () => post({ t: 'reviewClose' }), 'Close'));
    head.addEventListener('mousedown', e => {
      if (e.target.closest('.door')) return;
      const r = p.getBoundingClientRect();
      ui.veilDrag = { dx: e.clientX - r.left, dy: e.clientY - r.top };
      e.preventDefault();
    });
    const body = el('div', 'body');
    if (!H.veils.length) body.append(el('div', 'nothing', 'Nothing is hidden here.'));
    else {
      body.append(el('div', 'cap', 'Hidden on this site — rest on a line to see it'));
      const card = el('div', 'rows');
      for (const v of H.veils) {
        const row = el('div', 'vrow');
        const words = el('div', 'words');
        words.append(el('div', 'label', v.label));
        if (v.note) words.append(el('div', 'note', v.note));
        const back = el('button', 'quick', 'Restore');
        back.onclick = () => post({ t: 'veilRestore', selector: v.selector });
        row.append(words, back);
        row.addEventListener('mouseenter', () => post({ t: 'veilPeek', selector: v.selector }));
        card.append(row);
      }
      body.append(card);
    }
    const foot = el('div', 'foot');
    const pick = el('button', 'pill filled', 'Hide something…');
    pick.onclick = () => post({ t: 'hideStart' });
    foot.append(pick);
    if (H.veils.length) { const all = el('button', 'pill', 'Restore all'); all.onclick = () => post({ t: 'veilRestoreAll' }); foot.append(all); }
    p.replaceChildren(head, body, foot);
    p.onmouseleave = () => post({ t: 'veilUnpeek' });
  }
  if (!ui.veilsAt) {
    const w = 380;
    ui.veilsAt = { x: H.left ? S.card.x + 14 : S.card.x + S.card.w - w - 14, y: S.card.y + 14 };
  }
  p.style.left = ui.veilsAt.x + 'px';
  p.style.top = ui.veilsAt.y + 'px';
}

addEventListener('mousemove', e => {
  if (!ui.veilDrag) return;
  ui.veilsAt = { x: e.clientX - ui.veilDrag.dx, y: e.clientY - ui.veilDrag.dy };
  const p = $('#veils');
  p.style.left = ui.veilsAt.x + 'px'; p.style.top = ui.veilsAt.y + 'px';
});
addEventListener('mouseup', () => { if (ui.veilDrag) { ui.veilDrag = null; sendRegions(); } });

// ---- the line at the bottom that says one thing and goes (Search's announcement)

function notice(text) {
  const n = $('#notice');
  n.textContent = text;
  n.hidden = false;
  n.style.left = (S.card.x + S.card.w / 2) + 'px';
  n.style.top = (S.card.y + S.card.h - 20) + 'px';
  n.classList.remove('gone');
  void n.offsetWidth;
  n.classList.add('in');
  clearTimeout(ui.noticeTimer);
  ui.noticeTimer = setTimeout(() => {
    n.classList.remove('in');
    n.classList.add('gone');
    setTimeout(() => { if (n.classList.contains('gone')) { n.hidden = true; sendRegions(); } }, 220);
  }, 1700);
  sendRegions();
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
$('#sensor').addEventListener('pointerenter', () => { ui.slide = true; clearTimeout(ui.slideTimer); ui.slideAway = false; render(); setTimeout(slideAwayLater, 400); });
// Slides away once the pointer is off it, and not while a menu or the
// address is open there. Where the pointer is comes from every move, not
// from entering and leaving the panel: flicked in and straight out, it never
// entered, and would never have left.
const pointer = { x: -1, y: -1, in: false };
addEventListener('pointermove', e => { pointer.x = e.clientX; pointer.y = e.clientY; pointer.in = true; }, true);
function overPanel(panel) {
  const r = restRect(panel);
  return pointer.in && !!r && pointer.x >= r.x && pointer.x < r.x + r.w && pointer.y >= r.y && pointer.y < r.y + r.h;
}
function slideAway(panel) {
  if (!ui.slide || overPanel(panel) || ui.menu || ui.field && ui.field.kind !== 'blank' && ui.field.kind !== 'float') return;
  if (ui.slideAway) return; // already on its way
  ui.slideAway = true;
  clearTimeout(ui.slideTimer);
  ui.slideTimer = setTimeout(() => {
    ui.slideAway = false;
    if (overPanel(panel)) return;
    // Slide back out, then fold away.
    panel.classList.add('leaving');
    ui.slideTimer = setTimeout(() => { panel.classList.remove('leaving'); ui.slide = false; render(); }, LEAVE_MS);
  }, 350);
}
function slideAwayLater() {
  setTimeout(() => slideAway(sidebar() ? col : strip), 0);
}
for (const panel of [col, strip]) {
  panel.addEventListener('pointerleave', () => slideAway(panel));
  panel.addEventListener('pointerenter', () => { clearTimeout(ui.slideTimer); ui.slideAway = false; panel.classList.remove('leaving'); });
}
// Off the panel anywhere else in the window, or off the UI altogether (onto
// the page, or out of the window).
addEventListener('pointermove', () => { if (ui.slide) { const p = sidebar() ? col : strip; if (!overPanel(p)) slideAway(p); } });
document.documentElement.addEventListener('pointerleave', () => { pointer.in = false; slideAwayLater(); });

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
      post({ t: 'move', id, to, before: to < others.length ? +others[to].dataset.id : null });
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
  if (t.pin) return pinMenu(t, x, y);
  const i = S.tabs.indexOf(t);
  const sideways = !sidebar();
  const page = !t.blank;
  showMenu(x, y, [
    ['Rename…', () => startRename(id), true],
    ['Duplicate', () => post({ t: 'duplicate', id }), page],
    t.pin ? ['Unpin Tab', () => post({ t: 'unpin', id }), true] : ['Pin Tab', () => post({ t: 'pin', id }), page && !t.private],
    null,
    ['Add to New Group…', () => askText('New Group', 'Name', '', name => post({ t: 'groupNew', id, name })), true],
    ['Add to Group…', () => groupPicker(t, x, y), (S.groups || []).some(g => g.id !== t.group)],
    ['Remove from Group', () => post({ t: 'groupLeave', id }), !!t.group],
    null,
    inSplit(id) ? ['Remove from Split View', () => post({ t: 'splitLeave', id }), true]
      : ['Open in Split View', () => post({ t: 'splitAdd', id }), id !== S.active && !(S.split && S.split.full)],
    [S.tabs.find(x => x.id === id) && S.bookmarked && id === S.active ? 'Edit Bookmark…' : 'Bookmark Page…', () => post({ t: 'bmTab', tab: id }), page && !t.private],
    ['Move to Space…', () => setTimeout(() => showMenu(x, y, (S.spaces || []).filter(sp => sp.id !== S.space).map(sp => [sp.name, () => post({ t: 'toSpace', id, space: sp.id }), true])), 0), (S.spaces || []).length > 1 && page && !t.pin && !t.private],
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
    const [label, act, on, icon, tip, keys] = it;
    const mi = el('div', 'mi' + (on ? '' : ' off'));
    if (icon) {
      const g = el('span', 'mi-icon');
      if (icon === 'globe') { g.textContent = ''; g.classList.add('glyph'); }
      else { const img = el('img'); img.src = icon; img.onerror = () => { img.remove(); g.textContent = ''; g.classList.add('glyph'); }; g.append(img); }
      mi.append(g);
    }
    mi.append(el('span', 'mi-label', label));
    if (tip) mi.title = tip;
    if (keys) mi.append(el('span', 'mi-keys', keys));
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
  slideAwayLater();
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
  tabs: 'Switch to an open tab',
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
  f.input.addEventListener('keyup', e => { if (e.key === 'Control') letGoOfCtrl(f); });
  return f;
}

function fieldInput(f, e) {
  const v = f.input.value;
  f.typed = v.slice(0, f.input.selectionStart === f.input.selectionEnd ? v.length : f.input.selectionStart);
  f.pick = -1;
  f.complete = !(e && e.inputType && e.inputType.startsWith('delete'));
  if (f.kind === 'inline' || f.kind === 'line') placePop();
  if (f.kind === 'blank') post({ t: 'draft', id: S.active, has: v.length > 0 });
  if (f.tabs) { askTabs(f); return; }
  if (!f.typed.trim()) { f.items = []; f.search = false; drawList(f); return; }
  f.seq = ++ui.seq;
  post({ t: 'suggest', text: f.typed, seq: f.seq });
}

function gotSuggest(m) {
  const f = ui.field;
  if (!f || m.seq !== f.seq) return;
  if (f.tabs) {
    f.items = m.tabs || [];
    f.fallback = m.fallback || null;
    // The most recent page is already chosen: Ctrl+K then Enter is the whole gesture.
    f.pick = rowsOf(f).length ? 0 : -1;
    drawList(f);
    return;
  }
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
  if (f.tabs) {
    const rows = f.items.map(it => ({ tab: it.id, title: it.title, key: it.pretty, icon: it.icon, letter: it.letter }));
    if (f.fallback) rows.push({ fallback: true, title: f.fallback.title, how: f.fallback.how });
    return rows;
  }
  const rows = f.items.map(it => ({ url: it.url, title: it.title || it.key, key: it.key }));
  if (f.search && f.typed.trim()) rows.push({ search: true, title: f.typed.trim() });
  return rows;
}

function drawList(f) {
  const rows = rowsOf(f);
  f.list.replaceChildren(...rows.map((r, i) => {
    const item = el('div', 'item' + (i === f.pick ? ' pick' : ''));
    if (r.search || r.fallback) {
      item.append(el('span', 'glyph', G.search), el('span', 't', r.title));
      if (r.search) item.append(el('span', 'u', '— Search with ' + f.engine));
    } else if (r.tab != null) {
      const m = el('span', 'mark');
      if (r.icon) { const img = el('img'); img.src = r.icon; img.alt = ''; m.append(img); }
      else m.append(el('span', 'letter', r.letter || ''));
      item.append(m, el('span', 't', r.title), el('span', 'u', r.key));
    } else {
      const m = el('span', 'mark');
      m.append(el('span', 'letter', (r.key || '?').replace(/^www\./, '').charAt(0).toUpperCase()));
      item.append(m, el('span', 't', r.title), el('span', 'u', r.key));
    }
    item.addEventListener('mousedown', e => { e.preventDefault(); f.pick = i; submit(f, e); });
    return item;
  }));
  // An empty switcher says so, rather than looking as if it were still working.
  if (f.tabs && !rows.length) f.list.append(el('div', 'note', f.typed.trim() ? 'No open tab matches' : 'No other tabs open'));
  placePop();
  sendRegions();
}

function submit(f, e) {
  if (f.tabs) { submitTabs(f); return; }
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
  if (f.tabs && e.key !== 'Control' && !e.ctrlKey) f.held = false;
  if (f.tabs && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) {
    // Past either end nothing is chosen; from nothing, down is the first, up the last.
    e.preventDefault();
    if (n) { f.pick = stepPick(f.pick, n, e.key === 'ArrowDown' ? 1 : -1); drawList(f); }
    return;
  }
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
  if (mode === 'tabs' && ui.field && ui.field.tabs) { summonAgain(ui.field); return; }
  const a = active();
  closeField(false, true);
  const f = makeField('float', mode === 'tabs' ? PLACEHOLDER.tabs : PLACEHOLDER.float);
  const fl = $('#float');
  const center = el('div', 'center');
  center.append(f.root, f.list);
  fl.replaceChildren(el('div', 'cover'), center);
  fl.hidden = false;
  fl.querySelector('.cover').addEventListener('mousedown', e => { e.preventDefault(); closeField(true); });
  ui.field = f;
  placeFloat();
  if (mode === 'tabs') {
    f.tabs = true;
    // Raised by Ctrl+K, so Ctrl is down: another K steps, letting go lands.
    f.held = true;
    f.input.value = '';
    f.input.focus();
    askTabs(f);
    sendRegions();
    return;
  }
  f.input.value = a ? a.edit : '';
  f.input.focus();
  f.input.select();
  sendRegions();
}

// ---- Ctrl+K: switch to an open tab (Search's summon)

function askTabs(f) {
  f.seq = ++ui.seq;
  post({ t: 'suggest', tabs: true, text: f.typed, seq: f.seq });
}

function stepPick(pick, n, by) {
  if (pick < 0) return by > 0 ? 0 : n - 1;
  const next = pick + by;
  return next < 0 || next >= n ? -1 : next;
}

/// Ctrl+K again: with Ctrl still held from the press that raised the
/// switcher, a step down its list; pressed afresh, it is put away.
function summonAgain(f) {
  const n = rowsOf(f).length;
  if (f.held && n) {
    f.cycling = true;
    f.pick = stepPick(f.pick, n, 1);
    drawList(f);
  } else {
    closeField(true);
  }
}

/// Ctrl let go of: a walk with Ctrl+K lands on whatever it stopped at.
function letGoOfCtrl(f) {
  if (!f.tabs) return;
  f.held = false;
  if (!f.cycling) return;
  f.cycling = false;
  if (f.pick >= 0) submitTabs(f);
}

function submitTabs(f) {
  const rows = rowsOf(f);
  let r = f.pick >= 0 ? rows[f.pick] : null;
  // Words no open tab answers to go where the last row says.
  if (!r && f.typed.trim() && f.fallback) r = rows[rows.length - 1];
  if (!r) return;
  if (r.tab != null) post({ t: 'switch', id: r.tab });
  else post({ t: 'go', text: f.typed.trim(), how: r.how, shift: false });
  closeField(false);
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
  slideAwayLater();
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

// Where an element sits once its animation is over: a panel measured as it
// starts to slide out is still off the window, and clicks on it would go to
// the page under it.
function restRect(e) {
  if (!e || !e.offsetWidth || !e.offsetHeight) return null;
  let x = 0, y = 0;
  for (let n = e; n; n = n.offsetParent) { x += n.offsetLeft; y += n.offsetTop; }
  return { x, y, w: e.offsetWidth, h: e.offsetHeight };
}
addEventListener('animationend', () => { if (S) sendRegions(); });
addEventListener('transitionend', () => { if (S) sendRegions(); });

function sendRegions() {
  if (!S) return;
  const R = { drag: [], nodrag: [], capture: [], min: null, max: null, close: null, full: false };
  if (!S.fullscreen) {
    const panel = sidebar() ? col : strip;
    const band = sidebar() ? $('.band', col) : strip;
    const b = rect(band);
    if (b) R.drag.push(b);
    for (const d of panel.querySelectorAll('.door:not(.cap), .tab:not(.ghost), .line, .add, .sp')) {
      const r = rect(d); if (r) R.nodrag.push(r);
    }
    R.min = rect(panel.querySelector('.cap.min'));
    R.max = rect(panel.querySelector('.cap.max'));
    R.close = rect(panel.querySelector('.cap.close'));
    for (const e of ['#menu', '#chip', '#look', '#notice', '#veils', '#spacecard', '#pop', '#sensor.on', '#peek', '#pwcard']) {
      const n = $(e); if (n && !n.hidden) { const r = rect(n); if (r) R.capture.push(r); }
    }
    if (ui.slide) { const r = restRect(panel); if (r) R.capture.push(r); }
    for (const d of ui.seams || []) { const r = rect(d); if (r) R.capture.push(r); }
    R.full = ui.menu || !!(ui.field && ui.field.kind !== 'blank') || ui.renaming != null || !!ui.spaceCard || !!ui.spread || !!ui.bookmarks;
  }
  const json = JSON.stringify(R);
  if (json === ui.regions) return;
  ui.regions = json;
  post({ t: 'regions', ...R });
}

addEventListener('resize', () => { if (S) render(); });
new ResizeObserver(() => sendRegions()).observe(document.body);

post({ t: 'ready' });


// ---- spaces (after Search's Spaces.swift): a button for each at the foot
// of the column, Alt+1–9, and the wash of the space's colour on the frame.

const SPACE_RGB = [null, '66,133,245', '51,168,115', '245,158,51', '230,84,102', '158,102,230'];

function spaceOf(id) { return (S.spaces || []).find(s => s.id === id); }

// Colour maths after Search's SpaceGradient.swift (MIT, see LICENSE-Search).
const Lab = {
  fromRgb(r, g, b) {
    const lin = c => c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
    const [lr, lg, lb] = [lin(r), lin(g), lin(b)];
    const l = Math.cbrt(0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb);
    const m = Math.cbrt(0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb);
    const s = Math.cbrt(0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb);
    return { L: 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s, a: 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s, b: 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s };
  },
  fromHex(h) {
    const t = String(h || '').trim().replace(/^#/, '');
    if (!/^[0-9a-f]{6}$/i.test(t)) return null;
    const v = parseInt(t, 16);
    return Lab.fromRgb(((v >> 16) & 255) / 255, ((v >> 8) & 255) / 255, (v & 255) / 255);
  },
  lch(L, C, hue) { const h = hue * Math.PI / 180; return { L, a: C * Math.cos(h), b: C * Math.sin(h) }; },
  chroma: c => Math.hypot(c.a, c.b),
  linear(c) {
    const l = Math.pow(c.L + 0.3963377774 * c.a + 0.2158037573 * c.b, 3);
    const m = Math.pow(c.L - 0.1055613458 * c.a - 0.0638541728 * c.b, 3);
    const s = Math.pow(c.L - 0.0894841775 * c.a - 1.2914855480 * c.b, 3);
    return [4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s, -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s, -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s];
  },
  hex(c) {
    const ok = x => Lab.linear(x).every(v => v >= -1e-6 && v <= 1 + 1e-6);
    let col = c;
    if (!ok(c)) {
      let lo = 0, hi = 1;
      for (let i = 0; i < 16; i++) { const mid = (lo + hi) / 2; if (ok({ L: c.L, a: c.a * mid, b: c.b * mid })) lo = mid; else hi = mid; }
      col = { L: c.L, a: c.a * lo, b: c.b * lo };
    }
    const enc = v => { v = Math.min(Math.max(v, 0), 1); return v <= 0.0031308 ? 12.92 * v : 1.055 * Math.pow(v, 1 / 2.4) - 0.055; };
    return '#' + Lab.linear(col).map(v => Math.round(enc(v) * 255).toString(16).padStart(2, '0')).join('').toUpperCase();
  },
  held(c) {
    const L = Math.min(Math.max(c.L, 0.56), 0.80), ch = Lab.chroma(c), k = ch > 0.20 ? 0.20 / ch : 1;
    return { L, a: c.a * k, b: c.b * k };
  },
  mix(x, y, t) {
    const out = { L: x.L + (y.L - x.L) * t, a: x.a + (y.a - x.a) * t, b: x.b + (y.b - x.b) * t };
    const want = Lab.chroma(x) + (Lab.chroma(y) - Lab.chroma(x)) * t, has = Lab.chroma(out);
    if (has > 1e-4) { out.a *= want / has; out.b *= want / has; }
    return out;
  },
  along(list, t) {
    if (list.length < 2) return list[0];
    const spot = Math.min(Math.max(t, 0), 1) * (list.length - 1), at = Math.min(Math.floor(spot), list.length - 2);
    return Lab.mix(list[at], list[at + 1], spot - at);
  },
};

const STRENGTHS = ['subtle', 'rich', 'vivid', 'bold'];
const Strength = {
  opacity(s, dark) { return { subtle: dark ? 0.11 : 0.07, rich: dark ? 0.22 : 0.18, vivid: dark ? 0.40 : 0.30, bold: dark ? 0.72 : 0.86 }[s] ?? (dark ? 0.11 : 0.07); },
  tone(s, c, dark) {
    const [boost, lo, hi] = { subtle: [1, 0, 1], rich: [1.15, 0, dark ? 0.72 : 1], vivid: [1.3, dark ? 0.48 : 0.62, dark ? 0.58 : 1], bold: [1.6, dark ? 0.40 : 0.66, dark ? 0.52 : 0.82] }[s] || [1, 0, 1];
    const ch = Lab.chroma(c), want = Math.min(ch * boost, Math.max(ch, 0.20)), k = ch > 1e-9 ? want / ch : 1;
    return { L: Math.min(Math.max(c.L, lo), hi), a: c.a * k, b: c.b * k };
  },
  grain(s, dark) { const base = dark ? 0.04 : 0.035; return base * ({ subtle: 1, rich: 1.25, vivid: 1.5, bold: 1.75 }[s] || 1); },
};

/// Search's twelve hues at one lightness and chroma, and two quiet ones.
const SWATCHES = [['Red', 25], ['Orange', 55], ['Amber', 85], ['Lime', 125], ['Green', 150], ['Teal', 185], ['Cyan', 215], ['Blue', 250], ['Indigo', 275], ['Violet', 300], ['Magenta', 330], ['Pink', 355]]
  .map(([n, h]) => [n, Lab.hex(Lab.lch(0.70, 0.14, h))]).concat([['Graphite', Lab.hex(Lab.lch(0.62, 0.015, 260))], ['Sand', Lab.hex(Lab.lch(0.78, 0.045, 75))]]);
const sw = n => SWATCHES.find(s => s[0] === n)[1];
const PRESETS = [['Sunrise', ['Amber', 'Pink']], ['Lagoon', ['Teal', 'Blue']], ['Orchard', ['Lime', 'Teal']], ['Dusk', ['Indigo', 'Magenta', 'Orange']], ['Glacier', ['Cyan', 'Indigo']], ['Ember', ['Red', 'Amber']]]
  .map(([n, cs]) => [n, { colours: cs.map(sw), angle: 135, grain: false }]);
const SPACE_RGB_UNIT = [null, [0.26, 0.52, 0.96], [0.20, 0.66, 0.45], [0.96, 0.62, 0.20], [0.90, 0.33, 0.40], [0.62, 0.40, 0.90]];

/// A gradient's colours as drawn: the first three that read, held.
function drawn(g) { return ((g && g.colours) || []).map(Lab.fromHex).filter(Boolean).slice(0, 3).map(Lab.held); }

/// The colour a space's dot wears: its gradient's first, or its colour.
function spaceTint(sp) {
  const d = drawn(sp.gradient);
  if (d.length >= 2) return Lab.hex(d[0]);
  return SPACE_RGB[sp.colour] ? `rgb(${SPACE_RGB[sp.colour]})` : null;
}

const GRAIN = "url(\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='160' height='160'%3E%3Cfilter id='n'%3E%3CfeTurbulence type='fractalNoise' baseFrequency='.9' numOctaves='2' stitchTiles='stitch'/%3E%3CfeColorMatrix values='0 0 0 0 .5  0 0 0 0 .5  0 0 0 0 .5  0 0 0 1.4 -.45'/%3E%3C/filter%3E%3Crect width='100%25' height='100%25' filter='url(%23n)'/%3E%3C/svg%3E\")";

/// The space's colour or gradient over the chrome (the frame round the
/// page, the column, the strip), never over the page.
function washFrame() {
  const b = document.body;
  b.style.removeProperty('--frame');
  let w = $('#wash');
  if (!w) { w = el('div'); w.id = 'wash'; hole.after(w); }
  const sp = spaceOf(S.space);
  const dark = matchMedia('(prefers-color-scheme: dark)').matches;
  const strength = (sp && sp.strength) || 'subtle';
  const d = sp ? drawn(sp.gradient) : [];
  w.hidden = !(sp && d.length >= 2);
  if (!sp) return;
  if (d.length >= 2) {
    const toned = d.map(c => Strength.tone(strength, c, dark));
    const stops = Array.from({ length: 24 }, (_, i) => `${Lab.hex(Lab.along(toned, i / 23))} ${(i / 23 * 100).toFixed(1)}%`).join(', ');
    const layers = [`linear-gradient(${sp.gradient.angle ?? 135}deg, ${stops})`];
    w.style.background = layers.join(', ');
    w.style.opacity = Strength.opacity(strength, dark);
    w.classList.toggle('grain', !!sp.gradient.grain);
    w.style.setProperty('--grain-img', GRAIN);
    w.style.setProperty('--grain', Strength.grain(strength, dark) / Strength.opacity(strength, dark));
    // The page's card left clear: the whole window, less a rounded hole.
    const c = S.hole, r = sidebar() && P('layout.cards') && !S.fullscreen ? 10 : 0;
    const svg = `url("data:image/svg+xml,${encodeURIComponent(`<svg xmlns='http://www.w3.org/2000/svg' width='${c.w}' height='${c.h}'><rect width='${c.w}' height='${c.h}' rx='${r}'/></svg>`)}")`;
    w.style.maskImage = `linear-gradient(#000 0 0), ${svg}`;
    w.style.maskSize = `100% 100%, ${c.w}px ${c.h}px`;
    w.style.maskPosition = `0 0, ${c.x}px ${c.y}px`;
    return;
  }
  const unit = SPACE_RGB_UNIT[sp.colour];
  if (!unit) return;
  const base = getComputedStyle(b).getPropertyValue('--frame').trim();
  const colour = strength === 'subtle' ? `rgb(${SPACE_RGB[sp.colour]})` : Lab.hex(Strength.tone(strength, Lab.fromRgb(...unit), dark));
  b.style.setProperty('--frame', `color-mix(in srgb, ${colour} ${Math.round(Strength.opacity(strength, dark) * 100)}%, ${base})`);
}

function spaceButton(sp, i) {
  const b = el('button', 'sp' + (sp.id === S.space ? ' on' : ''), sp.glyph);
  b.title = sp.name + (i < 9 ? `  (Alt+${i + 1})` : '');
  const tint = spaceTint(sp);
  if (tint) b.style.setProperty('--tint', tint);
  b.addEventListener('click', () => post({ t: 'spaceGo', id: sp.id }));
  b.addEventListener('contextmenu', e => { e.preventDefault(); spaceMenu(sp, e.clientX, e.clientY); });
  return b;
}

/// Every space's tabs side by side over the page, after Search's spread: a
/// click on a tab goes to it in its space; on a space's name, to the space;
/// a tab carried onto another space's panel moves there.
function renderSpread() {
  let box = $('#spread');
  const want = !!S.spread && !S.fullscreen;
  if (!want) { if (box) { box.remove(); ui.spread = false; sendRegions(); } return; }
  if (!box) {
    box = el('div'); box.id = 'spread'; document.body.append(box);
    box.addEventListener('click', e => { if (e.target === box) post({ t: 'spread', on: false }); });
  }
  box.style.left = S.card.x + 'px'; box.style.top = S.card.y + 'px';
  box.style.width = S.card.w + 'px'; box.style.height = S.card.h + 'px';
  const key = JSON.stringify([S.spread, S.spaces, S.space]);
  if (box.dataset.key !== key) {
    box.dataset.key = key;
    const panels = S.spread.map(row => {
      const sp = spaceOf(row.space); if (!sp) return null;
      const p = el('div', 'panel' + (row.space === S.space ? ' here' : ''));
      const tint = spaceTint(sp); if (tint) p.style.setProperty('--tint', tint);
      const head = el('button', 'phead');
      head.append(el('span', 'glyph', (S.icons || []).find(i => i[0] === sp.icon)?.[2] || ''), el('span', null, sp.name));
      head.onclick = () => { post({ t: 'spaceGo', id: sp.id }); post({ t: 'spread', on: false }); };
      p.append(head);
      const list = el('div', 'plist');
      for (const t of row.tabs) {
        const r = el('button', 'prow' + (t.id === row.active ? ' on' : '') + (t.pin ? ' pinned' : ''));
        const ic = el('span', 'picon');
        if (t.icon) { const im = el('img'); im.src = t.icon; ic.append(im); } else ic.textContent = t.letter || '';
        r.append(ic, el('span', 'ptitle', t.blank ? 'New Tab' : (t.title || t.url)));
        r.title = t.url;
        r.onclick = () => post({ t: 'spreadGo', id: t.id });
        if (!t.pin && !t.private && !t.blank) {
          r.draggable = true;
          r.addEventListener('dragstart', e => { e.dataTransfer.setData('text/x-lull-tab', String(t.id)); e.dataTransfer.effectAllowed = 'move'; });
        }
        list.append(r);
      }
      if (!row.tabs.length) list.append(el('div', 'pnone', 'No tabs'));
      p.append(list);
      p.addEventListener('dragover', e => { if (e.dataTransfer.types.includes('text/x-lull-tab')) { e.preventDefault(); p.classList.add('drop'); } });
      p.addEventListener('dragleave', () => p.classList.remove('drop'));
      p.addEventListener('drop', e => {
        p.classList.remove('drop');
        const id = Number(e.dataTransfer.getData('text/x-lull-tab'));
        if (id) { e.preventDefault(); post({ t: 'toSpace', id, space: sp.id }); }
      });
      return p;
    }).filter(Boolean);
    box.replaceChildren(...panels);
  }
  if (!ui.spread) { ui.spread = true; sendRegions(); }
}

function renderSpaces() {
  renderSpread();
  renderBookmarks();
  renderPasswordCard();
  if (openSpaceCard.refresh) openSpaceCard.refresh();
  washFrame();
  const foot = $('.spaces', col);
  if (!sidebar()) { foot.replaceChildren(); renderSpaceDoor(); return; }
  const list = S.spaces || [];
  const key = JSON.stringify([list, S.space, S.profiles, S.profile]);
  if (foot.dataset.key === key) return;
  foot.dataset.key = key;
  foot.replaceChildren(...(S.profiles ? [profileBadge()] : []), ...list.map(spaceButton), door(G.plus, 'sp new', () => openSpaceCard(null), 'New Space'),
    door('\uE8A9', 'sp spreaddoor', () => post({ t: 'spread' }), 'Every space side by side'));
  const here = spaceOf(S.space);
  foot.classList.toggle('one', list.length < 2);
  foot.title = '';
  if (here && list.length > 1) foot.dataset.name = here.name;
}

/// The profile on screen, as a letter in a circle, once there are two: its
/// menu switches to another (Search's ProfileBadge).
function profileMenuItems() {
  return (S.profiles || []).map(p => [(p.id.toUpperCase() === String(S.profile).toUpperCase() ? '✓  ' : '    ') + p.name, () => post({ t: 'profileGo', id: p.id }), p.id.toUpperCase() !== String(S.profile).toUpperCase()]);
}
function profileBadge() {
  const here = (S.profiles || []).find(p => p.id.toUpperCase() === String(S.profile).toUpperCase());
  const b = el('button', 'sp profilebadge', ((here && here.name) || '?').trim().charAt(0).toUpperCase());
  b.title = (here ? here.name : '') + ' — switch profile';
  b.addEventListener('click', () => { const r = b.getBoundingClientRect(); showMenu(r.left, r.top - 8 - 30 * (S.profiles.length), profileMenuItems()); });
  return b;
}

/// In the tab bar, one button with the space's icon; its menu lists them.
function renderSpaceDoor() {
  const trail = $('.trail', strip);
  if (!trail) return;
  let d = trail.querySelector('.spacedoor');
  const here = spaceOf(S.space);
  if (!here) return;
  if (!d) {
    d = el('button', 'door spacedoor');
    d.addEventListener('click', e => {
      const r = d.getBoundingClientRect();
      showMenu(r.left, r.bottom + 4, [
        ...(S.profiles ? [...profileMenuItems(), null] : []),
        ...(S.spaces || []).map((sp, i) => [sp.name + (i < 9 ? `   Alt+${i + 1}` : ''), () => post({ t: 'spaceGo', id: sp.id }), sp.id !== S.space]),
        null,
        ['New Space…', () => openSpaceCard(null), true],
        ['Edit This Space…', () => openSpaceCard(spaceOf(S.space)), true],
      ]);
    });
    trail.prepend(d);
  }
  d.textContent = here.glyph;
  d.title = here.name;
}

function spaceMenu(sp, x, y) {
  const list = S.spaces || [];
  const i = list.indexOf(sp);
  showMenu(x, y, [
    ['Edit Space…', () => openSpaceCard(sp), true],
    null,
    ['Move Left', () => post({ t: 'spaceEdit', id: sp.id, to: i - 1 }), i > 0],
    ['Move Right', () => post({ t: 'spaceEdit', id: sp.id, to: i + 1 }), i < list.length - 1],
    null,
    ['Delete Space…', () => openSpaceCard(sp, true), list.length > 1],
  ]);
}

/// The card for a new space or for one's name, icon and colour; and the
/// question before one is deleted.
function openSpaceCard(sp, deleting) {
  const c = $('#spacecard');
  ui.spaceCard = true;
  const close = () => { c.hidden = true; ui.spaceCard = false; sendRegions(); };
  c.replaceChildren();
  if (deleting) {
    c.append(el('div', 'sc-title', `Delete “${sp.name}”?`),
      el('div', 'sc-note', sp.own ? 'Its tabs go, and so do its own cookies and sign-ins.' : 'Its tabs go. Its sign-ins are shared with your other spaces, so they stay.'));
    const row = el('div', 'sc-row');
    const no = el('button', 'pill', 'Cancel'); no.onclick = close;
    const yes = el('button', 'pill strong danger', 'Delete'); yes.onclick = () => { post({ t: 'spaceDelete', id: sp.id }); close(); };
    row.append(no, yes); c.append(row);
  } else {
    let icon = sp ? sp.icon : null, colour = sp ? sp.colour : 0, shares = true;
    c.append(el('div', 'sc-title', sp ? 'Edit Space' : 'New Space'));
    const name = el('input', 'sc-name'); name.placeholder = 'Name'; name.value = sp ? sp.name : ''; name.maxLength = 60;
    c.append(name);
    if (sp) {
      const grid = el('div', 'sc-icons');
      for (const [n, label, g] of S.icons || []) {
        const b = el('button', 'sc-icon' + (n === icon ? ' on' : ''), g); b.title = label;
        b.onclick = () => { icon = n; grid.querySelectorAll('.on').forEach(x => x.classList.remove('on')); b.classList.add('on'); };
        grid.append(b);
      }
      c.append(grid);
      const sw = el('div', 'sc-colours');
      (S.colours || []).forEach((label, k) => {
        const b = el('button', 'sc-colour' + (k === colour ? ' on' : '')); b.title = label;
        b.style.background = SPACE_RGB[k] ? `rgb(${SPACE_RGB[k]})` : 'transparent';
        b.onclick = () => { colour = k; sw.querySelectorAll('.on').forEach(x => x.classList.remove('on')); b.classList.add('on'); };
        sw.append(b);
      });
      c.append(sw);
      // A gradient over the colour, and how strongly the chrome wears it
      // (Search's Colour… picker).
      let grad = sp.gradient && drawn(sp.gradient).length >= 2 ? JSON.parse(JSON.stringify(sp.gradient)) : null;
      let strength = sp.strength || 'subtle';
      const look = el('div', 'sc-looks');
      const custom = el('div', 'sc-swatches');
      const extra = el('div', 'sc-gopts');
      const paint = () => {
        look.querySelectorAll('button').forEach(b => b.classList.toggle('on', b._g === null ? !grad : !!grad && JSON.stringify(b._g.colours) === JSON.stringify(grad.colours)));
        custom.querySelectorAll('button').forEach(b => { const k = grad ? grad.colours.indexOf(b._hex) : -1; b.classList.toggle('on', k >= 0); b.textContent = k >= 0 ? String(k + 1) : ''; });
        extra.hidden = !grad;
        dir.value = String(grad ? grad.angle ?? 135 : 135); grain.checked = !!(grad && grad.grain);
        const p = $('#sc-preview', c); if (p) p.style.background = grad ? `linear-gradient(${grad.angle ?? 135}deg, ${drawn(grad).map(Lab.hex).join(', ')})` : (SPACE_RGB[colour] ? `rgb(${SPACE_RGB[colour]})` : 'transparent');
      };
      const none = el('button', 'sc-look', 'None'); none._g = null; none.onclick = () => { grad = null; paint(); };
      look.append(none);
      for (const [n, g] of PRESETS) {
        const b = el('button', 'sc-look'); b._g = g; b.title = n;
        b.style.background = `linear-gradient(135deg, ${g.colours.join(', ')})`;
        b.onclick = () => { grad = { colours: [...g.colours], angle: grad ? grad.angle : 135, grain: grad ? grad.grain : false }; paint(); };
        look.append(b);
      }
      for (const [n, hex] of SWATCHES) {
        const b = el('button', 'sc-swatch'); b._hex = hex; b.title = n; b.style.background = hex;
        b.onclick = () => {
          const list = grad ? grad.colours.filter(h => h !== hex) : [];
          if (!grad || list.length === grad.colours.length) list.push(hex);
          const next = list.slice(-3);
          grad = next.length >= 2 ? { colours: next, angle: grad ? grad.angle : 135, grain: grad ? grad.grain : false } : (next.length ? { colours: next, angle: 135, grain: false, partial: true } : null);
          paint();
        };
        custom.append(b);
      }
      const dir = el('select', 'sc-dir');
      [[0, 'Up'], [45, 'Up and right'], [90, 'Right'], [135, 'Down and right'], [180, 'Down'], [225, 'Down and left'], [270, 'Left'], [315, 'Up and left']]
        .forEach(([a, n]) => { const o = el('option', null, n); o.value = String(a); dir.append(o); });
      dir.onchange = () => { if (grad) grad.angle = Number(dir.value); paint(); };
      const gl = el('label', 'sc-check'); const grain = el('input'); grain.type = 'checkbox';
      grain.onchange = () => { if (grad) grad.grain = grain.checked; };
      gl.append(grain, el('span', null, 'Grain'));
      extra.append(dir, gl);
      const strong = el('div', 'sc-strength');
      for (const st of STRENGTHS) {
        const b = el('button', 'pill' + (st === strength ? ' on' : ''), st[0].toUpperCase() + st.slice(1));
        b.onclick = () => { strength = st; strong.querySelectorAll('.on').forEach(x => x.classList.remove('on')); b.classList.add('on'); };
        strong.append(b);
      }
      const prev = el('div'); prev.id = 'sc-preview';
      const dl = el('div', 'sc-gopts');
      const dlName = el('span', 'sc-note', sp.downloads ? sp.downloads : 'Downloads go to the usual folder.');
      const dlPick = el('button', 'pill', 'Choose…'); dlPick.onclick = () => post({ t: 'spaceDownloads', id: sp.id });
      const dlClear = el('button', 'pill', 'Usual Folder'); dlClear.hidden = !sp.downloads; dlClear.onclick = () => post({ t: 'spaceDownloads', id: sp.id, clear: true });
      dl.append(dlName, dlPick, dlClear);
      openSpaceCard.refresh = () => { const now = spaceOf(sp.id); if (!now || c.hidden) return; dlName.textContent = now.downloads || 'Downloads go to the usual folder.'; dlClear.hidden = !now.downloads; };
      c.append(el('div', 'sc-label', 'Gradient'), look, el('div', 'sc-note', 'Or pick two or three colours:'), custom, extra, el('div', 'sc-label', 'Strength'), strong, prev, el('div', 'sc-label', 'Downloads'), dl);
      openSpaceCard.extra = () => ({ gradient: grad && !grad.partial ? { colours: grad.colours, angle: grad.angle ?? 135, grain: !!grad.grain } : {}, strength });
      paint();
    } else {
      const lab = el('label', 'sc-check');
      const box = el('input'); box.type = 'checkbox'; box.checked = true; box.onchange = () => { shares = box.checked; };
      lab.append(box, el('span', null, 'Signed in with your other spaces'));
      c.append(lab, el('div', 'sc-note', 'Off: this space starts with no cookies or sign-ins of its own.'));
    }
    const row = el('div', 'sc-row');
    const no = el('button', 'pill', 'Cancel'); no.onclick = close;
    const yes = el('button', 'pill strong', sp ? 'Done' : 'Create');
    const done = () => {
      if (sp) post({ t: 'spaceEdit', id: sp.id, name: name.value, icon, colour, ...openSpaceCard.extra() });
      else post({ t: 'spaceNew', name: name.value, shares });
      close();
    };
    yes.onclick = done;
    name.addEventListener('keydown', e => { if (e.key === 'Enter') done(); if (e.key === 'Escape') close(); });
    row.append(no, yes); c.append(row);
    setTimeout(() => name.focus(), 0);
  }
  c.hidden = false;
  sendRegions();
}


// ---- pins (after Search's Pins.swift and PinFolders.swift): squares in a
// grid at the top of the column, then the pinned rows and their folders.

function pinSquare(t) {
  const b = el('button', 'sq' + (t.id === S.active ? ' live' : '') + (t.asleep ? ' asleep' : ''));
  b.dataset.id = t.id;
  b.title = t.title;
  if (t.icon && P('glyph') !== 'letters') {
    const img = el('img'); img.src = t.icon;
    img.onerror = () => { b.replaceChildren(el('span', 'letter', t.pin.letter)); };
    b.append(img);
  } else b.append(el('span', 'letter', t.pin.letter));
  b.addEventListener('pointerdown', e => { if (e.button === 0) post({ t: 'activate', id: t.id }); });
  b.addEventListener('contextmenu', e => { e.preventDefault(); pinMenu(t, e.clientX, e.clientY); });
  return b;
}

function pinRow(t) {
  const row = el('div', 'tab pinned');
  row.dataset.id = t.id;
  fillRow(row, t);
  row.addEventListener('pointerdown', e => { if (e.button === 0 && !e.target.closest('.x')) post({ t: 'activate', id: t.id }); });
  row.addEventListener('contextmenu', e => { e.preventDefault(); pinMenu(t, e.clientX, e.clientY); });
  return row;
}

function folderRow(f, depth) {
  const r = el('div', 'folder' + (f.collapsed ? ' shut' : '') + (f.feed ? ' live' : ''));
  r.style.paddingLeft = (10 + 14 * depth) + 'px';
  r.append(el('span', 'chev', ''), el('span', 'fglyph', f.feed ? '' : ''), el('span', 'fname', f.name));
  r.dataset.folder = f.id;
  r.addEventListener('click', () => post({ t: 'folderEdit', id: f.id, collapsed: !f.collapsed }));
  r.addEventListener('contextmenu', e => { e.preventDefault(); folderMenu(f, e.clientX, e.clientY); });
  return r;
}

function feedRow(item, depth) {
  const r = el('div', 'post');
  r.style.paddingLeft = (24 + 14 * depth) + 'px';
  r.title = item.link;
  r.append(el('span', 'ptitle', item.title));
  r.addEventListener('click', () => post({ t: 'go', text: item.link, how: 'newTab', shift: false }));
  return r;
}

function renderPins() {
  const sq = $('.pins', col), rows = $('.pinrows', col);
  const pinned = S.tabs.filter(t => t.pin);
  const squares = pinned.filter(t => !t.pin.row);
  const listed = pinned.filter(t => t.pin.row);
  const folders = S.folders || [];
  const key = JSON.stringify([pinned.map(t => [t.id, t.title, t.icon, t.asleep, t.pin, t.id === S.active, t.loading]), folders, P('glyph')]);
  if (sq.dataset.key === key) return;
  sq.dataset.key = key;
  sq.replaceChildren(...squares.map(pinSquare));
  const out = [];
  const walk = (parent, depth) => {
    for (const f of folders.filter(f => (f.parent || null) === parent)) {
      out.push(folderRow(f, depth));
      if (f.collapsed) continue;
      if (f.feed) { for (const it of (f.items || [])) out.push(feedRow(it, depth)); continue; }
      walk(f.id, depth + 1);
    }
    for (const t of listed.filter(t => (t.pin.folder || null) === parent)) {
      const r = pinRow(t);
      r.style.marginLeft = (14 * depth) + 'px';
      out.push(r);
    }
  };
  walk(null, 0);
  rows.replaceChildren(...out);
  rows.classList.toggle('some', out.length > 0 || squares.length > 0);
}

function pinMenu(t, x, y) {
  const id = t.id, p = t.pin;
  const i = S.tabs.indexOf(t);
  const same = d => { const o = S.tabs[i + d]; return o && o.pin && o.pin.row === p.row; };
  showMenu(x, y, [
    ['Go to Pinned Page', () => post({ t: 'pinHome', id }), p.away],
    ['Pin This Page Instead', () => post({ t: 'pinEdit', id, here: true }), p.away && !t.blank],
    null,
    [p.row ? 'Show as Square' : 'Show as Row', () => post({ t: 'pinEdit', id, row: !p.row }), true],
    ['Move to Folder…', () => folderPicker(t, x, y), p.row || (S.folders || []).length > 0],
    [sidebar() ? 'Move Up' : 'Move Left', () => post({ t: 'pinEdit', id, by: -1 }), same(-1)],
    [sidebar() ? 'Move Down' : 'Move Right', () => post({ t: 'pinEdit', id, by: 1 }), same(1)],
    null,
    ['Copy Address', () => post({ t: 'copy', id, kind: 'address' }), !t.blank],
    ['Rename…', () => startRename(id), sidebar() && p.row],
    null,
    ['Unpin Tab', () => post({ t: 'unpin', id }), true],
    ['Close Page', () => post({ t: 'close', id }), !t.asleep],
  ]);
}

function folderPicker(t, x, y) {
  const fs = (S.folders || []).filter(f => !f.feed);
  setTimeout(() => showMenu(x, y, [
    ['Not in a Folder', () => post({ t: 'pinEdit', id: t.id, folder: null }), !!t.pin.folder],
    null,
    ...fs.map(f => [f.name, () => post({ t: 'pinEdit', id: t.id, folder: f.id }), t.pin.folder !== f.id]),
    null,
    ['New Folder…', () => askText('New Folder', 'Name', '', name => post({ t: 'folderNew', name })), true],
  ]), 0);
}

function folderMenu(f, x, y) {
  const fs = (S.folders || []).filter(o => o.id !== f.id && !o.feed);
  showMenu(x, y, [
    [f.collapsed ? 'Open' : 'Fold', () => post({ t: 'folderEdit', id: f.id, collapsed: !f.collapsed }), true],
    ['Rename…', () => askText('Rename Folder', 'Name', f.name, name => post({ t: 'folderEdit', id: f.id, name })), true],
    ['New Folder Inside…', () => askText('New Folder', 'Name', '', name => post({ t: 'folderNew', name, parent: f.id })), !f.feed],
    ['Move to Top', () => post({ t: 'folderEdit', id: f.id, parent: null }), !!f.parent],
    ...fs.slice(0, 8).map(o => ['Move into ' + o.name, () => post({ t: 'folderEdit', id: f.id, parent: o.id }), f.parent !== o.id]),
    f.feed ? ['Refresh Feed', () => post({ t: 'feedsRefresh' }), true] : null,
    null,
    ['Delete Folder', () => post({ t: 'folderDelete', id: f.id }), true],
  ].filter((it, k, a) => it || (k > 0 && a[k - 1])));
}

/// A small card that asks for one line of text (and for a live folder,
/// the feed's address).
function askText(title, placeholder, value, done, second) {
  const c = $('#spacecard');
  ui.spaceCard = true;
  const close = () => { c.hidden = true; ui.spaceCard = false; sendRegions(); };
  const name = el('input', 'sc-name'); name.placeholder = placeholder; name.value = value; name.maxLength = 200;
  const extra = second ? el('input', 'sc-name') : null;
  if (extra) { extra.placeholder = second; }
  const row = el('div', 'sc-row');
  const no = el('button', 'pill', 'Cancel'); no.onclick = close;
  const yes = el('button', 'pill strong', 'Done');
  const ok = () => { done(name.value, extra && extra.value); close(); };
  yes.onclick = ok;
  for (const i of [name, extra].filter(Boolean)) i.addEventListener('keydown', e => { if (e.key === 'Enter') ok(); if (e.key === 'Escape') close(); });
  row.append(no, yes);
  c.replaceChildren(el('div', 'sc-title', title), name, ...(extra ? [extra] : []), row);
  c.hidden = false;
  sendRegions();
  setTimeout(() => name.focus(), 0);
}

// The column's own menu, on its empty part: folders and live folders.
col.addEventListener('contextmenu', e => {
  if (e.target.closest('.tab, .sq, .folder, .post, .sp, .door, input')) return;
  e.preventDefault();
  showMenu(e.clientX, e.clientY, [
    ['New Tab', () => post({ t: 'newTab' }), true],
    ['New Private Tab', () => post({ t: 'newPrivateTab' }), true],
    null,
    ['New Folder…', () => askText('New Folder', 'Name', '', name => post({ t: 'folderNew', name })), true],
    ['New Live Folder…', () => askText('New Live Folder', 'Name', '', (name, feed) => post({ t: 'folderNew', name, feed }), 'Feed address (https://…)'), true],
  ]);
});


// ---- tab groups (after Search's TabGroups.swift): a quiet name above the
// tabs it holds; folded, only the name shows.

function groupHead(g, n) {
  const h = el('div', 'ghead' + (g.collapsed ? ' shut' : ''));
  h.dataset.group = g.id;
  const rgb = SPACE_RGB[g.colour];
  if (rgb) h.style.setProperty('--band', `rgb(${rgb})`);
  h.append(el('span', 'chev', ''), el('span', 'gname', g.name));
  if (g.collapsed) h.append(el('span', 'gcount', String(n)));
  h.title = g.name;
  h.addEventListener('click', () => post({ t: 'groupEdit', group: g.id, collapsed: !g.collapsed }));
  h.addEventListener('contextmenu', e => { e.preventDefault(); groupMenu(g, e.clientX, e.clientY); });
  return h;
}

// A group's head goes before its first tab; one already there, unchanged,
// stays (see syncRows).
function placeGroups(container, rows) {
  const seen = new Set();
  const keep = new Set();
  for (const t of S.tabs) {
    if (!t.group || t.pin || seen.has(t.group)) continue;
    const g = (S.groups || []).find(g => g.id === t.group);
    const row = rows.get(t.id);
    if (!g || !row) continue;
    seen.add(t.group);
    const n = S.tabs.filter(x => x.group === g.id).length;
    const sig = JSON.stringify([g.name, g.collapsed, g.colour, g.collapsed ? n : 0]);
    const prev = row.previousElementSibling;
    if (prev && prev.classList.contains('ghead') && prev.dataset.group === g.id && prev.dataset.sig === sig) { keep.add(prev); continue; }
    const h = groupHead(g, n);
    h.dataset.sig = sig;
    container.insertBefore(h, row);
    keep.add(h);
  }
  container.querySelectorAll(':scope > .ghead').forEach(h => { if (!keep.has(h)) h.remove(); });
}

function groupPicker(t, x, y) {
  setTimeout(() => showMenu(x, y, (S.groups || []).filter(g => g.id !== t.group).map(g =>
    [g.name, () => post({ t: 'groupJoin', id: t.id, group: g.id }), true])), 0);
}

function groupMenu(g, x, y) {
  showMenu(x, y, [
    [g.collapsed ? 'Open Group' : 'Fold Group', () => post({ t: 'groupEdit', group: g.id, collapsed: !g.collapsed }), true],
    ['Rename Group…', () => askText('Rename Group', 'Name', g.name, name => post({ t: 'groupEdit', group: g.id, name })), true],
    null,
    ...(S.colours || []).map((label, k) => [(g.colour || 0) === k ? '✓ ' + label : label, () => post({ t: 'groupEdit', group: g.id, colour: k || null }), true]),
    null,
    ['Ungroup', () => post({ t: 'groupUngroup', group: g.id }), true],
    ['Close Group', () => post({ t: 'groupClose', group: g.id }), true],
  ]);
}


// ---- split view: the dividers between the pages, which drag, and a ring
// round the page with the keys.

function inSplit(id) { return !!(S.split && S.split.pages.some(p => p.id === id)); }

function renderSplit() {
  let layer = $('#seams');
  if (!layer) { layer = el('div'); layer.id = 'seams'; document.body.insertBefore(layer, $('#sensor')); }
  const sp = S.split;
  if (!sp || S.fullscreen) { layer.replaceChildren(); ui.seams = []; return; }
  const key = JSON.stringify([sp, S.active]);
  if (layer.dataset.key === key) return;
  layer.dataset.key = key;
  const out = [];
  for (const s of sp.seams) {
    const d = el('div', 'seam' + (s.upright ? ' upright' : ''));
    // A wider grip than the gap it sits in.
    const pad = 4;
    box(d, s.upright ? { x: s.x - pad, y: s.y, w: s.w + 2 * pad, h: s.h } : { x: s.x, y: s.y - pad, w: s.w, h: s.h + 2 * pad });
    d.addEventListener('pointerdown', e => {
      e.preventDefault();
      d.setPointerCapture(e.pointerId);
      const card = S.card;
      const move = ev => post({ t: 'splitSeam', lane: s.lane, index: s.index, at: s.upright ? ev.clientX - card.x : ev.clientY - card.y });
      const up = () => { d.removeEventListener('pointermove', move); d.removeEventListener('pointerup', up); };
      d.addEventListener('pointermove', move);
      d.addEventListener('pointerup', up);
    });
    d.addEventListener('dblclick', () => post({ t: 'splitEven' }));
    d.addEventListener('contextmenu', e => { e.preventDefault(); splitMenu(e.clientX, e.clientY); });
    out.push(d);
  }
  for (const p of sp.pages) {
    const r = el('div', 'pane' + (p.id === S.active ? ' on' : ''));
    box(r, p);
    out.push(r);
  }
  layer.replaceChildren(...out);
  ui.seams = out.filter(d => d.classList.contains('seam'));
}

function splitMenu(x, y) {
  const sp = S.split;
  showMenu(x, y, [
    ['Add Page Beside', () => post({ t: 'splitAdd' }), !sp.full],
    ['Add Page Below', () => post({ t: 'splitAdd', stacked: true }), !sp.full],
    null,
    [sp.axis === 'horizontal' ? 'Stack Pages' : 'Pages Side by Side', () => post({ t: 'splitTurn' }), true],
    ['Even Out', () => post({ t: 'splitEven' }), true],
    null,
    ['Remove This Page', () => post({ t: 'splitLeave', id: S.active }), true],
    ['Close Split View', () => post({ t: 'splitEnd' }), true],
  ]);
}

// Esc puts the spread away.
addEventListener('keydown', e => { if (e.key === 'Escape' && S && S.spread) post({ t: 'spread', on: false }); });

// A sideways swipe over the column (two fingers on a touchpad): the next or
// previous space, as Search's swipe between spaces. Sideways only, so a
// scroll down the tabs never changes space; once per gesture.
(() => {
  let sum = 0, spent = false, quiet = null;
  col.addEventListener('wheel', e => {
    if (Math.abs(e.deltaX) <= Math.abs(e.deltaY) * 1.5 || e.ctrlKey) return;
    e.preventDefault();
    clearTimeout(quiet);
    quiet = setTimeout(() => { sum = 0; spent = false; col.style.translate = ''; }, 180);
    if (spent) return;
    sum += e.deltaX;
    const list = S.spaces || [];
    const i = list.findIndex(s => s.id === S.space);
    const to = list[i + Math.sign(sum)];
    col.style.translate = to ? `${Math.max(-24, Math.min(24, -sum / 6))}px 0` : '';
    if (to && Math.abs(sum) > 120) {
      spent = true; col.style.translate = '';
      post({ t: 'spaceGo', id: to.id });
    }
  }, { passive: false });
})();


// ---------------------------------------------------------------- glances
// After Search's PinPreview.swift and FolderPeek.swift (MIT, see
// LICENSE-Search).

/// The unread count a title gives: "(3) …" at its front, or a mailbox's
/// "Inbox (3) – … – Gmail"; null for none.
const MAIL_HOSTS = new Set(['mail.google.com', 'outlook.live.com', 'outlook.office.com', 'outlook.office365.com', 'mail.proton.me', 'app.fastmail.com', 'mail.yahoo.com', 'mail.zoho.com', 'app.hey.com']);
function unreadOf(title, url) {
  const count = t => { const m = /^\s*\((\d[\d,.\s ]*\+?)\)/.exec(t); if (!m) return null; const n = parseInt(m[1].replace(/[,.\s +]/g, ''), 10); return n > 0 ? (n > 99 ? '99+' : String(n)) : null; };
  const front = count(title || '');
  if (front) return front;
  let host = ''; try { host = new URL(url).hostname.toLowerCase(); } catch { }
  if (!MAIL_HOSTS.has(host)) return null;
  const part = (title.split(' - ')[0] || '').split(' – ')[0];
  const at = part.indexOf('(');
  return at < 0 ? null : count(part.slice(at));
}

/// A glance at a tab: resting on a pin (or any tab, if chosen) shows a card
/// beside the column with its page's picture as it last left the screen,
/// its title and what is waiting. Drawn only: clicks go through it.
const glance = { timer: null, id: null, anchor: null };
function glanceCard() {
  let c = $('#glance');
  if (!c) { c = el('div'); c.id = 'glance'; c.hidden = true; document.body.append(c); }
  return c;
}
function hideGlance() { clearTimeout(glance.timer); glance.id = null; glanceCard().hidden = true; }
function gotPreview(m) {
  if (m.id !== glance.id || !glance.anchor) return;
  const t = tabOf(m.id); if (!t) return;
  const c = glanceCard();
  c.replaceChildren();
  if (m.picture) { const im = el('img', 'gpic'); im.src = m.picture; c.append(im); }
  const text = el('div', 'gtext');
  text.append(el('div', 'gtitle', t.title || t.url));
  let host = ''; try { host = new URL(t.url).hostname.replace(/^www\./, ''); } catch { }
  const unread = t.asleep ? null : unreadOf(t.title, t.url);
  const line = el('div', 'ghost-host', host + (unread ? ` · ${unread} unread` : ''));
  text.append(line);
  c.append(text);
  const r = glance.anchor.getBoundingClientRect(), side = col.getBoundingClientRect();
  c.style.left = (sidebar() && P('sidebar.position') !== 'right' ? side.right + 8 : Math.max(8, r.left)) + 'px';
  c.style.top = Math.max(8, Math.min(innerHeight - 220, sidebar() ? r.top : r.bottom + 6)) + 'px';
  c.hidden = false;
}
function tabOf(id) { return (S.tabs || []).find(t => t.id === id); }
function wantsGlance(t) {
  if (!t || !P('pins.preview') || t.blank || ui.renaming != null) return false;
  if (!t.pin && !P('tabs.preview')) return false;
  if (t.id === S.active || (S.split && S.split.pages.some(p => p.id === t.id))) return false;
  return true;
}
document.addEventListener('mouseover', e => {
  const a = e.target.closest && e.target.closest('#col .sq[data-id], #col .tab[data-id], #strip .tab[data-id]');
  if (!a) { if (glance.id != null && !e.target.closest('#glance')) hideGlance(); return; }
  const id = +a.dataset.id;
  if (id === glance.id) return;
  const t = tabOf(id);
  if (!wantsGlance(t)) { hideGlance(); return; }
  const up = !glanceCard().hidden;
  clearTimeout(glance.timer);
  glance.anchor = a;
  // Moving along the tabs while one is up shows the next at once.
  glance.timer = setTimeout(() => { glance.id = id; post({ t: 'preview', id }); }, up ? 0 : 600);
});
document.addEventListener('pointerdown', hideGlance, true);
addEventListener('blur', hideGlance);

/// A look into a folded folder or group: resting on its heading, its pages
/// beside the column, the one looked at last first. A click goes to one;
/// the folder stays folded.
const peek = { timer: null, key: null, away: null };
function peekBox() {
  let p = $('#peek');
  if (!p) {
    p = el('div'); p.id = 'peek'; p.hidden = true; document.body.append(p);
    p.addEventListener('mouseenter', () => clearTimeout(peek.away));
    p.addEventListener('mouseleave', () => { peek.away = setTimeout(hidePeek, 300); });
  }
  return p;
}
function hidePeek() { clearTimeout(peek.timer); clearTimeout(peek.away); peek.key = null; const p = peekBox(); if (!p.hidden) { p.hidden = true; sendRegions(); } }
function showPeek(head, tabs) {
  const p = peekBox();
  p.replaceChildren();
  for (const t of tabs.slice().sort((a, b) => (b.touched || 0) - (a.touched || 0))) {
    const r = el('button', 'peekrow');
    const ic = el('span', 'picon');
    if (t.icon) { const im = el('img'); im.src = t.icon; ic.append(im); } else ic.textContent = (t.pin && t.pin.letter) || t.letter || '';
    r.append(ic, el('span', 'ptitle', t.title || t.url));
    r.onclick = () => { post({ t: 'activate', id: t.id }); hidePeek(); };
    p.append(r);
  }
  const r = head.getBoundingClientRect(), side = col.getBoundingClientRect();
  p.style.left = (side.right + 6) + 'px';
  p.style.top = Math.max(8, Math.min(innerHeight - 40 - tabs.length * 30, r.top)) + 'px';
  p.hidden = false;
  sendRegions();
}
document.addEventListener('mouseover', e => {
  if (!P('pins.peek') || !sidebar()) return;
  const head = e.target.closest && e.target.closest('#col .folder.shut[data-folder], #col .ghead.shut[data-group]');
  if (!head) {
    if (peek.key && !e.target.closest('#peek')) { clearTimeout(peek.timer); clearTimeout(peek.away); peek.away = setTimeout(hidePeek, 300); }
    return;
  }
  clearTimeout(peek.away);
  const key = head.dataset.folder ? 'f' + head.dataset.folder : 'g' + head.dataset.group;
  if (key === peek.key) return;
  clearTimeout(peek.timer);
  peek.timer = setTimeout(() => {
    const tabs = head.dataset.folder
      ? (S.tabs || []).filter(t => t.pin && t.pin.folder === head.dataset.folder)
      : (S.tabs || []).filter(t => String(t.group) === head.dataset.group);
    if (!tabs.length) return;
    peek.key = key;
    showPeek(head, tabs);
  }, 500);
});
addEventListener('keydown', () => hidePeek(), true);


// ---------------------------------------------------------------- bookmarks
// After Search's Bookmarks.swift (MIT, see LICENSE-Search): the list over
// the page, its folders opened in place; a card at its top for the page just
// kept, to name and file it.
const bm = { open: new Set(), filter: '', key: null, drag: null };

function bmIcon(url) {
  const span = el('span', 'bmicon');
  let host = ''; try { host = new URL(url).hostname.toLowerCase(); } catch { }
  if (host) {
    const im = el('img'); im.src = `https://lull-icons.example/${host}.png`;
    im.onerror = () => { im.remove(); span.textContent = host.replace(/^www\./, '').charAt(0).toUpperCase(); };
    span.append(im);
  }
  return span;
}
function bmPretty(url) { try { const u = new URL(url); return (u.host + u.pathname).replace(/^www\./, '').replace(/\/$/, ''); } catch { return url; } }
function bmFolders(nodes, depth = 0, out = []) {
  for (const n of nodes) if (!n.url) { out.push([n.id, n.title, depth]); bmFolders(n.children || [], depth + 1, out); }
  return out;
}
function bmFind(nodes, id, parent = null) {
  for (const [i, n] of nodes.entries()) {
    if (n.id === id) return { node: n, parent, index: i };
    if (n.children) { const f = bmFind(n.children, id, n); if (f) return f; }
  }
  return null;
}
function bmSites(nodes, out = []) { for (const n of nodes) { if (n.url) out.push(n); else bmSites(n.children || [], out); } return out; }

function folderMenuItems(id, act) {
  return [['Top Level', () => act(null), true], ...bmFolders(S.bookmarks).filter(f => f[0] !== id).map(([fid, name, d]) => ['  '.repeat(d) + name, () => act(fid), true])];
}

function bmMenu(n, x, y) {
  if (n.url) {
    showMenu(x, y, [
      ['Open', () => post({ t: 'bmOpen', id: n.id, how: 'here' }), true],
      ['Open in New Tab', () => post({ t: 'bmOpen', id: n.id, how: 'new' }), true],
      null,
      ['Rename…', () => askText('Rename Bookmark', 'Name', n.title, title => post({ t: 'bmEdit', id: n.id, title })), true],
      ['Edit Address…', () => askText('Edit Address', 'Address', n.url, url => post({ t: 'bmEdit', id: n.id, url })), true],
      ['Move to Folder…', () => setTimeout(() => showMenu(x, y, folderMenuItems(n.id, into => post({ t: 'bmMove', id: n.id, into }))), 0), true],
      null,
      ['Copy Address', () => navigator.clipboard && navigator.clipboard.writeText(n.url), true],
      ['Delete', () => post({ t: 'bmDelete', id: n.id }), true],
    ]);
  } else {
    showMenu(x, y, [
      ['Open All in Tabs', () => post({ t: 'bmOpenAll', id: n.id }), bmSites(n.children || []).length > 0],
      null,
      ['Rename…', () => askText('Rename Folder', 'Name', n.title, title => post({ t: 'bmEdit', id: n.id, title })), true],
      ['New Folder Inside…', () => askText('New Folder', 'Name', '', name => post({ t: 'bmFolder', name, into: n.id })), true],
      ['Move to Folder…', () => setTimeout(() => showMenu(x, y, folderMenuItems(n.id, into => post({ t: 'bmMove', id: n.id, into }))), 0), true],
      null,
      ['Delete Folder and All in It', () => post({ t: 'bmDelete', id: n.id }), true],
    ]);
  }
}

function bmRow(n, depth, parent, index) {
  const r = el('div', 'bmrow' + (n.url ? '' : ' folder' + (bm.open.has(n.id) ? ' opened' : '')));
  r.style.paddingLeft = (10 + depth * 18) + 'px';
  if (n.url) {
    r.append(bmIcon(n.url), el('span', 'bmtitle', n.title || bmPretty(n.url)), el('span', 'bmhost', bmPretty(n.url)));
    r.title = n.url;
    r.addEventListener('click', e => post({ t: 'bmOpen', id: n.id, how: e.ctrlKey || e.metaKey ? 'background' : 'here' }));
    r.addEventListener('auxclick', e => { if (e.button === 1) post({ t: 'bmOpen', id: n.id, how: 'background' }); });
  } else {
    r.append(el('span', 'chev', '\uE76C'), el('span', 'fglyph', '\uE8B7'), el('span', 'bmtitle', n.title), el('span', 'bmhost', String(bmSites(n.children || []).length)));
    r.addEventListener('click', () => { bm.open.has(n.id) ? bm.open.delete(n.id) : bm.open.add(n.id); bm.key = null; renderBookmarks(); });
  }
  r.addEventListener('contextmenu', e => { e.preventDefault(); bmMenu(n, e.clientX, e.clientY); });
  r.draggable = true;
  r.addEventListener('dragstart', e => { bm.drag = n.id; e.dataTransfer.effectAllowed = 'move'; e.dataTransfer.setData('text/plain', n.url || n.title); });
  r.addEventListener('dragover', e => { if (bm.drag && bm.drag !== n.id) { e.preventDefault(); r.classList.add(!n.url && e.offsetY > 6 && e.offsetY < r.offsetHeight - 6 ? 'into' : 'before'); } });
  r.addEventListener('dragleave', () => r.classList.remove('into', 'before'));
  r.addEventListener('drop', e => {
    e.preventDefault();
    const into = r.classList.contains('into');
    r.classList.remove('into', 'before');
    if (!bm.drag) return;
    if (into) post({ t: 'bmMove', id: bm.drag, into: n.id });
    else {
      // Before this row, in its folder; counted as the list reads before the move.
      const from = bmFind(S.bookmarks, bm.drag);
      let at = index;
      if (from && (from.parent ? from.parent.id : null) === (parent ? parent.id : null) && from.index < index) at -= 1;
      post({ t: 'bmMove', id: bm.drag, into: parent ? parent.id : null, index: at });
    }
    bm.drag = null;
  });
  return r;
}

function bmTree(nodes, depth, parent, out) {
  nodes.forEach((n, i) => {
    out.push(bmRow(n, depth, parent, i));
    if (!n.url && bm.open.has(n.id)) {
      if (!(n.children || []).length) { const none = el('div', 'bmnone', 'Empty'); none.style.paddingLeft = (28 + (depth + 1) * 18) + 'px'; out.push(none); }
      bmTree(n.children || [], depth + 1, n, out);
    }
  });
  return out;
}

function bmCard(n) {
  const c = el('div', 'bmcard');
  const found = bmFind(S.bookmarks, n.id);
  c.append(el('div', 'bmcard-title', found && found.parent ? `Bookmarked in ${found.parent.title}` : 'Bookmarked'));
  const name = el('input', 'bmname'); name.value = n.title; name.placeholder = 'Name';
  const sel = el('select', 'bmfolder');
  for (const [id, label, d] of [[null, 'Top Level', 0], ...bmFolders(S.bookmarks)]) {
    const o = el('option', null, '  '.repeat(d) + label); o.value = id || ''; if ((found && found.parent ? found.parent.id : '') === (id || '')) o.selected = true; sel.append(o);
  }
  const nf = el('option', null, 'New Folder…'); nf.value = '__new'; sel.append(nf);
  sel.onchange = () => {
    if (sel.value === '__new') { askText('New Folder', 'Name', '', name => post({ t: 'bmFolder', name, card: n.id })); return; }
    post({ t: 'bmEdit', id: n.id, into: sel.value || null });
  };
  const row = el('div', 'bmcard-row');
  const remove = el('button', 'pill', 'Remove'); remove.onclick = () => { post({ t: 'bmDelete', id: n.id }); post({ t: 'bookmarks', on: false }); };
  const done = el('button', 'pill strong', 'Done');
  const finish = () => { if (name.value.trim() !== n.title) post({ t: 'bmEdit', id: n.id, title: name.value }); post({ t: 'bookmarks', on: false }); };
  done.onclick = finish;
  name.addEventListener('keydown', e => { if (e.key === 'Enter') finish(); });
  row.append(remove, done);
  c.append(name, sel, row);
  setTimeout(() => { name.focus(); name.select(); }, 0);
  return c;
}

function renderBookmarks() {
  let box = $('#bookmarks');
  const want = !!S.bookmarks && !S.fullscreen;
  if (!want) { if (box) { box.remove(); ui.bookmarks = false; bm.key = null; sendRegions(); } return; }
  if (!box) {
    box = el('div'); box.id = 'bookmarks'; document.body.append(box);
    box.addEventListener('click', e => { if (e.target === box) post({ t: 'bookmarks', on: false }); });
    box.addEventListener('keydown', e => { if (e.key === 'Escape') { e.stopPropagation(); post({ t: 'bookmarks', on: false }); } });
  }
  box.style.left = S.card.x + 'px'; box.style.top = S.card.y + 'px'; box.style.width = S.card.w + 'px'; box.style.height = S.card.h + 'px';
  const key = JSON.stringify([S.bookmarks, S.bookmarkCard, bm.filter, [...bm.open]]);
  if (key !== bm.key) {
    bm.key = key;
    const plate = el('div', 'bmplate');
    const head = el('div', 'bmhead');
    const search = el('input', 'bmsearch'); search.placeholder = 'Search bookmarks'; search.value = bm.filter;
    search.oninput = () => { bm.filter = search.value; renderBookmarks(); const s2 = $('#bookmarks .bmsearch'); if (s2) { s2.focus(); s2.setSelectionRange(s2.value.length, s2.value.length); } };
    const nf = el('button', 'pill', 'New Folder'); nf.onclick = () => askText('New Folder', 'Name', '', name => post({ t: 'bmFolder', name }));
    const close = el('button', 'door', G.close); close.title = 'Close'; close.onclick = () => post({ t: 'bookmarks', on: false });
    head.append(el('div', 'bmheading', 'Bookmarks'), search, nf, close);
    plate.append(head);
    const card = S.bookmarkCard && bmFind(S.bookmarks, S.bookmarkCard);
    if (card) plate.append(bmCard(card.node));
    const list = el('div', 'bmlist');
    if (bm.filter.trim()) {
      const q = bm.filter.trim().toLowerCase();
      const hits = bmSites(S.bookmarks).filter(n => (n.title || '').toLowerCase().includes(q) || n.url.toLowerCase().includes(q));
      list.append(...(hits.length ? hits.map((n, i) => bmRow(n, 0, null, i)) : [el('div', 'bmnone', 'No bookmarks match')]));
    } else if (!S.bookmarks.length) {
      list.append(el('div', 'bmnone', 'No bookmarks yet. Ctrl+Shift+B keeps the page in front; you can also bring yours in from another browser in Settings.'));
    } else {
      // A top level that is one folder and nothing else opens with the list.
      if (S.bookmarks.length === 1 && !S.bookmarks[0].url && !bm.seenOnly) { bm.open.add(S.bookmarks[0].id); bm.seenOnly = true; }
      list.append(...bmTree(S.bookmarks, 0, null, []));
    }
    plate.append(list);
    box.replaceChildren(plate);
    if (!card && !ui.bookmarks) setTimeout(() => { const s2 = $('#bookmarks .bmsearch'); if (s2) s2.focus(); }, 0);
  }
  if (!ui.bookmarks) { ui.bookmarks = true; sendRegions(); }
}


// ---------------------------------------------------------------- passwords
// After Search's PageQuestions.swift (MIT, see LICENSE-Search): a password
// just sent is offered a place in the vault; a sign-in box with accounts
// kept for its site offers to fill one. A card at the page's top right.
function renderPasswordCard() {
  let card = $('#pwcard');
  const offer = !S.fullscreen && S.pwOffer;
  const fill = !S.fullscreen && !offer && S.pwFill && S.pwFill.accounts.length ? S.pwFill : null;
  if (!offer && !fill) { if (card) { card.remove(); sendRegions(); } return; }
  const key = JSON.stringify([offer, fill]);
  if (!card) { card = el('div'); card.id = 'pwcard'; document.body.append(card); }
  card.style.top = (S.card.y + 10) + 'px';
  card.style.left = (S.card.x + S.card.w - 10) + 'px';
  if (card.dataset.key === key) return;
  card.dataset.key = key;
  card.replaceChildren();
  if (offer) {
    const q = offer.changed ? `Update the password for ${offer.user} on ${offer.host}?`
      : offer.user ? `Save the password for ${offer.user} on ${offer.host}?` : `Save this password for ${offer.host}?`;
    const row = el('div', 'pwrow');
    const keep = el('button', 'pill strong', offer.changed ? 'Update' : 'Save'); keep.onclick = () => post({ t: 'pwKeep' });
    const drop = el('button', 'pill quiet', 'Not now'); drop.onclick = () => post({ t: 'pwDrop' });
    row.append(keep, drop);
    if (!offer.changed) { const never = el('button', 'pill quiet', 'Never here'); never.onclick = () => post({ t: 'pwNever' }); row.append(never); }
    card.append(el('div', 'pwq', q), row);
  } else {
    const head = el('div', 'pwhead');
    head.append(el('div', 'pwq', `Sign in to ${fill.host}`));
    const x = el('button', 'door', G.close); x.title = 'Not now'; x.onclick = () => post({ t: 'pwFillAway' });
    head.append(x);
    card.append(head);
    for (const a of fill.accounts) {
      const b = el('button', 'pwacct');
      b.append(el('span', 'pwkey', '🔑'), el('span', null, a || '(no account name)'));
      b.onclick = () => post({ t: 'pwFillGo', account: a });
      card.append(b);
    }
  }
  sendRegions();
}
