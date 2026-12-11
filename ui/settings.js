// Lull Settings. Wording follows Search for Mac's own settings (MIT, see
// LICENSE-Search), with Ctrl for Cmd. Every change is sent to Rust, which
// saves settings.json and answers with the new values.
'use strict';

const wv = window.chrome && window.chrome.webview;
const post = m => wv && wv.postMessage(m);
const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };
let P = null, ENGINES = [], FILTERS = null, SPACES = [], PROFILES = [];
// What is being typed, kept across redraws.
const typing = { site: '', list: '', mine: null, route: '', profile: '' };

const set = (key, value) => post({ t: 'set', key, value });

function item(title, detail, control, opts = {}) {
  const row = el('div', 'item' + (opts.sub ? ' sub' : ''));
  const text = el('div', 'text');
  text.append(el('div', 'title', title));
  if (detail) text.append(el('div', 'detail', detail));
  if (opts.below) text.append(opts.below);
  row.append(text);
  if (control) row.append(control);
  return row;
}

function toggle(key, invert) {
  const on = invert ? !P[key] : !!P[key];
  const b = el('button', 'switch' + (on ? ' on' : ''));
  b.setAttribute('role', 'switch');
  b.setAttribute('aria-checked', on);
  b.onclick = () => set(key, invert ? on : !on);
  return b;
}

function seg(choices, current, pick) {
  const s = el('div', 'seg');
  for (const [value, label] of choices) {
    const b = el('button', value === current ? 'on' : '', label);
    b.onclick = () => pick(value);
    s.append(b);
  }
  return s;
}

function choose(key, choices) {
  return seg(choices, P[key], v => set(key, v));
}

function engineSelect(key, withNone) {
  const s = el('select');
  const opts = withNone ? [['none', 'Off']] : [];
  for (const e of ENGINES) opts.push([e.key, e.name]);
  opts.push(['custom', 'Custom…']);
  for (const [v, label] of opts) {
    const o = el('option', null, label); o.value = v; if (P[key] === v) o.selected = true; s.append(o);
  }
  s.onchange = () => set(key, s.value);
  return s;
}

/// A list of numbers to pick from: [[value, label], ...].
function numberSelect(key, choices) {
  const s = el('select');
  for (const [v, label] of choices) {
    const o = el('option', null, label); o.value = v; if (P[key] === v) o.selected = true; s.append(o);
  }
  s.onchange = () => set(key, Number(s.value));
  return s;
}

/// A small button, as Search's pills.
function pill(label, act, off) {
  const b = el('button', 'pill', label);
  b.disabled = !!off;
  b.onclick = act;
  return b;
}

/// A field and its Add button, on one line under a setting.
function adder(id, placeholder, key, add) {
  const box = el('div', 'adder');
  const input = el('input');
  input.type = 'text'; input.id = id; input.placeholder = placeholder; input.spellcheck = false;
  input.value = typing[key];
  input.oninput = () => { typing[key] = input.value; input.classList.remove('bad'); };
  const go = () => { if (add(input.value.trim())) { typing[key] = ''; input.value = ''; } else input.classList.add('bad'); };
  input.onkeydown = e => { if (e.key === 'Enter') go(); };
  box.append(input, pill('Add', go));
  return box;
}

const siteOf = text => {
  let v = text.trim().toLowerCase();
  try { if (/^[a-z][a-z0-9+.-]*:\/\//.test(v)) v = new URL(v).hostname; } catch (e) { return null; }
  v = v.replace(/^\*\./, '').replace(/^www\./, '').replace(/[/?#].*$/, '').replace(/\.$/, '');
  return /^[a-z0-9.-]+$/.test(v) && v.includes('.') ? v : null;
};

function when(secs) {
  return new Date(secs * 1000).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
}

/// The blocker's settings: Search's Blocking group and its own filters.
function blocking() {
  const items = [
    item('Block ads and trackers', 'Stops companies that only track you, and YouTube’s ads', toggle('shield')),
  ];
  if (!P.shield) return items;
  const paused = P['shield.paused'] || [];
  items.push(item('Sites it’s off for', 'Includes subdomains. Open pages change when reloaded.', null, {
    sub: true,
    below: adder('site', 'example.com', 'site', v => {
      const site = siteOf(v);
      if (!site) return false;
      set('shield.paused', [...paused, site]);
      return true;
    }),
  }));
  for (const host of paused) {
    const b = pill('Remove', () => set('shield.paused', paused.filter(p => p !== host)));
    b.setAttribute('aria-label', 'Remove ' + host + ' from sites blocking is off for');
    items.push(item(host, null, b, { sub: true }));
  }
  items.push(item('Use my own filters', 'Add rules and filter lists in uBlock Origin or Adblock Plus syntax.', toggle('shield.custom'), { sub: true }));
  if (!P['shield.custom']) return items;

  const saved = P['shield.myFilters'] || '';
  if (typing.mine === null) typing.mine = saved;
  const area = el('textarea');
  area.id = 'mine'; area.spellcheck = false; area.value = typing.mine;
  area.setAttribute('aria-label', 'My filters');
  const save = pill('Save', () => set('shield.myFilters', area.value), typing.mine === saved);
  area.oninput = () => { typing.mine = area.value; save.disabled = area.value === saved; };
  const mine = el('div');
  mine.append(area, el('div', 'detail', 'Enter one filter per line. Exceptions apply to custom filters only. Use Sites it’s off for to turn off all blocking for a site.'));
  items.push(item('My filters', null, save, { sub: true, below: mine }));

  const lists = P['shield.lists'] || [];
  items.push(item('Filter subscriptions', 'Add an HTTPS filter list URL.', null, {
    sub: true,
    below: adder('list', 'https://example.com/filters.txt', 'list', v => {
      if (!/^https:\/\/[^\s/@]+(\/\S*)?$/i.test(v)) return false;
      set('shield.lists', [...lists, v]);
      return true;
    }),
  }));
  const F = FILTERS || {};
  for (const list of lists) {
    const [date, trouble] = (F.lists && F.lists[list]) || [];
    const said = trouble ? (date ? trouble + '. Last updated ' + when(date) : trouble) : (date ? 'Last updated ' + when(date) : null);
    const b = pill('Remove', () => set('shield.lists', lists.filter(l => l !== list)));
    b.setAttribute('aria-label', 'Remove subscription ' + list);
    const row = item(list, said, b, { sub: true });
    row.querySelector('.title').classList.add('url');
    items.push(row);
  }
  const busy = F.trouble || (F.refreshing ? 'Updating subscriptions…' : (F.compiling ? 'Preparing filters…' : null));
  items.push(item((F.rules || 0) + ' rules, ' + (F.skipped || 0) + ' skipped', busy,
    pill('Update now', () => post({ t: 'filtersUpdate' }), F.refreshing), { sub: true }));
  return items;
}

function group(title, items) {
  const frag = document.createDocumentFragment();
  frag.append(el('h2', null, title));
  const g = el('div', 'group');
  g.append(...items.filter(Boolean));
  frag.append(g);
  return frag;
}

/// Profiles: separate browsers in one Lull, each with its own spaces,
/// sign-ins and history. Switched from the badge in the column once there
/// are two.
function profiles() {
  const rows = [];
  if (PROFILES.length > 1) {
    for (const p of PROFILES) {
      const box = el('div'); box.style.display = 'flex'; box.style.gap = '8px'; box.style.alignItems = 'center';
      const name = el('input'); name.type = 'text'; name.value = p.name; name.maxLength = 60;
      name.onchange = () => { const v = name.value.trim(); if (v) post({ t: 'profileRename', id: p.id, name: v }); };
      box.append(name);
      if (!p.personal) {
        const del = el('button', 'pill', 'Delete…');
        del.onclick = () => {
          if (del.dataset.sure) { post({ t: 'profileDelete', id: p.id }); return; }
          del.dataset.sure = '1'; del.textContent = 'Delete for good';
          del.classList.add('danger');
        };
        box.append(del);
      }
      rows.push(item(p.name + (p.current ? ' (showing)' : ''), p.personal ? 'Everything from before profiles' : 'Deleting erases its spaces, tabs, sign-ins and history', box, { sub: true }));
    }
  }
  const add = el('div'); add.style.display = 'flex'; add.style.gap = '8px'; add.style.alignItems = 'center';
  const name = el('input'); name.type = 'text'; name.id = 'profile-name'; name.placeholder = 'School'; name.maxLength = 60; name.value = typing.profile;
  name.oninput = () => { typing.profile = name.value; };
  const go = el('button', 'pill', 'New Profile');
  go.onclick = () => { const v = name.value.trim(); if (!v) return; typing.profile = ''; post({ t: 'profileNew', name: v }); };
  name.onkeydown = e => { if (e.key === 'Enter') go.onclick(); };
  add.append(name, go);
  rows.unshift(item('New profile', 'A separate set of spaces with its own sign-ins and history. Lull swaps between profiles in its one window', add));
  return rows;
}

/// Send links to a space: each site and its space, and a line to add one.
function routes() {
  const rules = P['spaces.links.rules'] || [];
  const rows = [item('Send links to a space', 'A link a page opens in a new tab goes to the space its site is set to, with that space\'s sign-ins', toggle('spaces.links'))];
  if (!P['spaces.links']) return rows;
  const spaceSelect = (current, pick) => {
    const s = el('select');
    for (const sp of SPACES) { const o = el('option', null, sp.name); o.value = sp.id; if (sp.id === current) o.selected = true; s.append(o); }
    s.onchange = () => pick(s.value);
    return s;
  };
  rules.forEach((r, i) => {
    const box = el('div'); box.style.display = 'flex'; box.style.gap = '8px'; box.style.alignItems = 'center';
    const gone = !SPACES.some(s => s.id === r.space);
    const sel = spaceSelect(r.space, v => set('spaces.links.rules', rules.map((x, k) => k === i ? { ...x, space: v } : x)));
    const rm = el('button', 'pill', 'Remove'); rm.onclick = () => set('spaces.links.rules', rules.filter((_, k) => k !== i));
    box.append(sel, rm);
    rows.push(item(r.site, gone ? 'Its space has gone: links open as usual' : 'And everything under it', box, { sub: true }));
  });
  const add = el('div'); add.style.display = 'flex'; add.style.gap = '8px'; add.style.alignItems = 'center';
  const site = el('input'); site.type = 'text'; site.id = 'route-site'; site.placeholder = 'notion.so'; site.value = typing.route;
  site.oninput = () => { typing.route = site.value; };
  let to = SPACES[0] && SPACES[0].id;
  const sel = spaceSelect(to, v => { to = v; });
  const go = el('button', 'pill', 'Add');
  go.onclick = () => { const v = site.value.trim(); if (!v || !to) return; typing.route = ''; set('spaces.links.rules', rules.concat([{ site: v, space: to }])); };
  site.onkeydown = e => { if (e.key === 'Enter') go.onclick(); };
  add.append(site, sel, go);
  rows.push(item('Add a site', null, add, { sub: true }));
  return rows;
}

function render() {
  const page = document.getElementById('page');
  const focused = document.activeElement && document.activeElement.id;
  const layout = P.sidebar ? P['sidebar.position'] : 'top';

  const width = el('input');
  width.type = 'range'; width.min = 120; width.max = 440; width.value = P['sidebar.width'];
  const shown = el('span', 'value', Math.round(P['sidebar.width']));
  width.oninput = () => { shown.textContent = width.value; };
  width.onchange = () => set('sidebar.width', +width.value);
  const widthBox = el('div'); widthBox.style.display = 'flex'; widthBox.style.alignItems = 'center'; widthBox.style.gap = '8px';
  widthBox.append(width, shown);

  const custom = el('input');
  custom.type = 'text'; custom.id = 'custom';
  custom.placeholder = 'https://example.com/search?q=%s';
  custom.value = P['search.custom'];
  custom.onchange = () => {
    const v = custom.value.trim().replace('{searchTerms}', '%s');
    const ok = /^https?:\/\/\S+$/.test(v) && v.includes('%s');
    custom.classList.toggle('bad', !ok && v !== '');
    if (ok) set('search.custom', v);
  };
  const usesCustom = P['search.engine'] === 'custom' || P['search.shift'] === 'custom';

  page.replaceChildren(
    group('Appearance', [
      item('Appearance', 'Light, dark, or whatever Windows is doing. Pages follow it too',
        choose('look', [['system', 'System'], ['light', 'Light'], ['dark', 'Dark']])),
      item('Tabs', 'Across the top of the window, or down a side as a column',
        seg([['top', 'Top'], ['left', 'Left'], ['right', 'Right']], layout, v => {
          if (v === 'top') set('sidebar', false);
          else { set('sidebar', true); set('sidebar.position', v); }
        })),
      P.sidebar && item('Column width', 'Drag the column’s edge too; double-click it to reset', widthBox, { sub: true }),
      P.sidebar && item('The page as a card', 'A little room around the page, with rounded corners', toggle('layout.cards'), { sub: true }),
      P.sidebar && item('Hide the column until the pointer reaches the edge', 'The page takes the whole window; Ctrl+S keeps the tabs out', toggle('sidebar.hides'), { sub: true }),
      P.sidebar && item('Roomier tabs', 'Taller rows and larger titles in the column', toggle('sidebar.roomy'), { sub: true }),
      !P.sidebar && item('Shorter tab bar', 'Only a few points above and below the tabs, for more of the page', toggle('tabs.compact'), { sub: true }),
      !P.sidebar && item('Back, forward and reload on the left', 'Before the tabs', toggle('toolbar.left'), { sub: true }),
      item('Tabs show', 'A letter or the site’s icon', choose('glyph', [['icons', 'Icons'], ['letters', 'Letters']])),
      item('Show the address on the tab you’re on', 'Its site in place of its title; the title comes back under the pointer', toggle('tabs.address')),
      item('High contrast text', 'Tab titles in black or white, instead of soft grey', toggle('tabs.highContrast')),
      item('Dim sleeping tabs', 'A resting tab’s title and icon fade until you go to it', toggle('tabs.sleep.dim')),
    ]),
    group('Buttons', [
      item('Back', null, toggle('helm.back.hidden', true)),
      item('Forward', null, toggle('helm.forward.hidden', true)),
      item('Reload', 'Untick any you reach with the keys: the tabs get the room', toggle('helm.reload.hidden', true)),
      P.sidebar && item('New tab under the tabs', null, toggle('column.newTab.hidden', true)),
    ]),
    group('Address', [
      item('Always show the address bar', 'The page’s full address, always in sight to type in', toggle('address.shown')),
      P['address.shown'] && P.sidebar && P['layout.cards'] && item('Address bar position', 'With the tabs down a side',
        choose('address.place', [['side', 'In the column'], ['page', 'Above the page']]), { sub: true }),
      P['address.shown'] && !P.sidebar && item('Address width', 'Before the tabs across the top',
        choose('address.width', [['small', 'Small'], ['medium', 'Medium']]), { sub: true }),
    ]),
    group('Search', [
      item('Search with', 'Where words that aren’t an address go', engineSelect('search.engine', false)),
      item('Shift+Enter searches with', 'Off: Shift+Enter does what Enter does', engineSelect('search.shift', true)),
      usesCustom && item('Custom search address', 'Put %s where the words go', null, { sub: true, below: custom }),
    ]),
    group('Tabs', [
      item('New tab position', 'Where a link or Ctrl+T’s new tab goes in the row',
        choose('tabs.newPlace', [['next', 'After current'], ['top', P.sidebar ? 'Top' : 'Leftmost'], ['end', P.sidebar ? 'Bottom' : 'Rightmost']])),
      P['tabs.newPlace'] === 'next' && item('Ctrl+T opens after current too', 'Ctrl+T’s new tab goes right after the tab you’re on, as a Ctrl-clicked link does', toggle('tabs.newAfterCurrent'), { sub: true }),
      item('Ctrl+T always opens another tab', 'Even with an empty new tab open', toggle('tabs.newEveryTime'), { sub: true }),
      item('Closing a tab goes back to the one before', 'Otherwise you land on the tab beside it', toggle('tabs.closeGoesBack')),
      item('Keep the window when its last tab closes', 'Ctrl+W on the last, empty tab leaves it; Ctrl+Shift+W closes the window', toggle('tabs.keepWindow')),
      item('Close the window with its last page', 'Ctrl+W on the only page closes the window instead of leaving an empty tab', toggle('tabs.closeWindowWithPage'), { sub: true }),
      item('Put tabs to sleep after', 'A tab you haven’t gone to in this long gives back its memory, and picks up where it was when you come back. Never one playing sound or holding something typed',
        numberSelect('tabs.sleep.minutes', [[5, '5 minutes'], [10, '10 minutes'], [15, '15 minutes'], [30, '30 minutes'], [60, '1 hour'], [120, '2 hours'], [240, '4 hours'], [0, 'Never']])),
      item('Open sized pop-ups in small windows', 'A sign-in or checkout box a site opens at its own size gets a small window, not a tab', toggle('tabs.popupWindows')),
      item('Ctrl+W closes the tab under the address field', 'Otherwise it puts the field away first', toggle('tabs.closeUnderField'), { sub: true }),
    ]),
    group('Blocking', blocking()),
    group('Pages', [
      item('Reading mode follows light and dark', 'Its own light and dark in the corner of an article; off, articles are always light', toggle('reader.follows')),
      item('Preview pins on hover', 'Rest on a pin for a card with a picture of its page as you last left it', toggle('pins.preview')),
      item('Preview every tab on hover', null, toggle('tabs.preview'), { sub: true }),
      item('Peek into folded folders and groups', 'Rest on a folded heading to see its pages beside the column', toggle('pins.peek')),
      item('Float a playing video when you leave its tab', 'It keeps playing in a small window above everything. Double-click it to go back', toggle('float.leave')),
      item('Move and resize with Hide Elements', 'Drag what is outlined to move it, its right or bottom edge to resize it. A click still hides', toggle('hiding.shapes')),
    ]),
    group('Profiles', profiles()),
    group('Send Links to a Space', routes()),
    group('Opening', [
      item('When Lull opens', 'Your last tabs come back as they were, or a new tab on its own',
        seg([[false, 'Last session'], [true, 'New tab']], !!P['start.fresh'], v => set('start.fresh', v))),
    ]),
  );
  if (focused) { const f = document.getElementById(focused); if (f) f.focus(); }
}

// The title band's doors: Rust minimises, maximises or closes the window.
const DOOR = { min: '', max: '', restore: '', close: '' };
for (const b of document.querySelectorAll('#band .door')) {
  b.textContent = DOOR[b.dataset.a];
  b.onclick = () => post({ t: 'win', a: b.dataset.a });
}
document.getElementById('band').addEventListener('dblclick', e => {
  if (!e.target.closest('.door')) post({ t: 'win', a: 'max' });
});

wv && wv.addEventListener('message', e => {
  const m = e.data;
  if (m.t === 'prefs') {
    if (P && P['shield.myFilters'] !== m.prefs['shield.myFilters']) typing.mine = null;
    P = m.prefs; ENGINES = m.engines; FILTERS = m.filters; SPACES = m.spaces || []; PROFILES = m.profiles || []; render();
  }
  else if (m.t === 'win') {
    const b = document.querySelector('#band .door[data-a=max]');
    b.textContent = m.max ? DOOR.restore : DOOR.max;
    b.title = m.max ? 'Restore' : 'Maximise';
  }
});
post({ t: 'ready' });
