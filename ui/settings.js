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

const PW = { list: [], never: [], shown: {}, timers: {}, filter: '', adding: null };
let SYNC = {};
let UPD = {};

/// Settings › About Lull: the version, updates, and the default browser.
function aboutGroup() {
  const st = UPD.status || {};
  const line = { checking: 'Looking for an update…', current: st.detail, ready: st.detail, failed: st.detail, off: st.detail }[st.state] || '';
  return [
    item(`Lull ${UPD.version || ''}`, line || 'Updates download quietly and start the next time Lull opens', pill(st.state === 'checking' ? 'Checking…' : 'Check for Update', () => post({ t: 'updateCheck' }), st.state === 'checking' || st.state === 'off')),
    item('Update automatically', 'Looks once an hour; nothing restarts by itself', toggle('updates.auto')),
    item('Default browser', 'Windows asks you to choose it yourself: this opens its Default apps page on Lull', pill('Make Lull the Default…', () => post({ t: 'defaultBrowser' }))),
  ];
}
const EX = { list: [], busy: false, note: '', link: '', open: null };

/// Settings › Extensions: add from a store link, a package or a folder,
/// each with its report of what works in Lull.
function extensionsGroup() {
  const rows = [];
  const add = el('div'); add.style.display = 'flex'; add.style.gap = '8px'; add.style.alignItems = 'center';
  const link = el('input'); link.type = 'text'; link.id = 'ext-link'; link.placeholder = 'Chrome Web Store or Firefox Add-ons link'; link.value = EX.link;
  link.oninput = () => { EX.link = link.value; };
  const go = pill(EX.busy ? 'Adding…' : 'Add', () => { const v = link.value.trim(); if (!v) return; EX.link = ''; post({ t: 'extInstall', how: 'link', text: v }); }, EX.busy);
  link.onkeydown = e => { if (e.key === 'Enter') go.onclick(); };
  add.append(link, go);
  rows.push(item('Add an extension', 'Paste its page’s address from the Chrome Web Store, Edge Add-ons or Firefox Add-ons. Firefox add-ons are converted to run here', add));
  const more = el('div'); more.style.display = 'flex'; more.style.gap = '8px';
  more.append(pill('Find Extensions…', () => post({ t: 'extFind' })), pill('From a File…', () => post({ t: 'extInstall', how: 'file' })), pill('Unpacked Folder…', () => post({ t: 'extInstall', how: 'folder' })));
  rows.push(item('Or from your PC', 'A .crx, .zip or .xpi package, or a folder with a manifest.json (for developers: reload it with Update)', more, { sub: true }));
  if (EX.note) rows.push(item(EX.note, null, null, { sub: true }));
  rows.push(item('Extensions in every space', 'Also in spaces with their own sign-ins and in other profiles. Each of those runs its own copy, which uses more memory', toggle('extensions.everywhere')));
  for (const x of EX.list) {
    const box = el('div'); box.style.display = 'flex'; box.style.gap = '6px'; box.style.alignItems = 'center'; box.style.flexWrap = 'wrap';
    const sw = el('input'); sw.type = 'checkbox'; sw.checked = x.enabled; sw.title = x.enabled ? 'On' : 'Off';
    sw.onchange = () => post({ t: 'extEnable', key: x.key, on: sw.checked });
    box.append(sw,
      pill(x.pinned ? 'Unpin' : 'Pin', () => post({ t: 'extPin', key: x.key, on: !x.pinned })),
      pill('Options', () => post({ t: 'extOptions', key: x.key })),
      pill(x.source === 'folder' ? 'Reload' : 'Update', () => post({ t: 'extUpdate', key: x.key })),
      pill(EX.open === x.key ? 'Hide Report' : 'Report', () => { EX.open = EX.open === x.key ? null : x.key; render(); }));
    const del = pill('Remove', () => {
      if (del.dataset.sure) { post({ t: 'extRemove', key: x.key }); return; }
      del.dataset.sure = '1'; del.textContent = 'Remove for good'; del.classList.add('danger');
    });
    box.append(del);
    const from = { chrome: 'Chrome Web Store', firefox: 'Firefox Add-ons, converted', file: 'a file', folder: 'a folder' }[x.source] || '';
    const r = x.report || {};
    const sum = [r.wont && r.wont.length ? `${r.wont.length} won’t work` : null, r.limited && r.limited.length ? `${r.limited.length} with limits` : null].filter(Boolean).join(', ');
    let below = null;
    if (EX.open === x.key) {
      below = el('div'); below.className = 'report';
      for (const [title, items, cls] of [['Works', r.works, 'ok'], ['Works with limits', r.limited, 'meh'], ['Won’t work', r.wont, 'no']]) {
        if (!items || !items.length) continue;
        below.append(el('div', 'rh ' + cls, title));
        const ul = el('ul'); for (const i of items) ul.append(el('li', null, i)); below.append(ul);
      }
    }
    rows.push(item(x.name + (x.version ? ` ${x.version}` : ''), `From ${from}${sum ? ' · ' + sum : ''}`, box, { sub: true, below }));
  }
  return rows;
}

/// Settings › Sync: a folder your computers share (OneDrive, Dropbox, a
/// network drive), in the Mac version's own format, so Macs can join too.
function syncing() {
  const on = !!P['sync.folder'];
  const rows = [item('Sync through a folder', on ? P['sync.folder'] : 'Spaces, pins, bookmarks and a few settings, through a folder your computers share, such as one in OneDrive or Dropbox. Never history, passwords or sign-ins',
    on ? pill('Turn Off', () => post({ t: 'syncOff' })) : pill('Choose Folder…', () => post({ t: 'syncOn' })))];
  if (on) {
    const box = el('div'); box.style.display = 'flex'; box.style.gap = '8px';
    box.append(pill('Sync Now', () => post({ t: 'syncNow' })), pill('Another Folder…', () => post({ t: 'syncOn' })));
    let detail = SYNC.problem || (SYNC.last ? `Last synced ${new Date(SYNC.last * 1000).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })}` : 'Not synced yet');
    if (!SYNC.problem && SYNC.others && SYNC.others.length) detail += ` · with ${SYNC.others.join(', ')}`;
    rows.push(item(detail, 'Turn it on with the same folder in Lull on each computer', box, { sub: true }));
  }
  return rows;
}
const IM = { sources: [], pick: null, profile: null, what: { bookmarks: true, history: true, passwords: true }, busy: false, note: '' };

/// Settings › Import: another browser on this PC, or a file it exported.
function importing() {
  const rows = [];
  if (!IM.sources.length) {
    rows.push(item('From another browser', 'No other browser found on this PC. You can still bring in files below', null));
  } else {
    const src = IM.sources.find(s => s.name === IM.pick) || IM.sources[0];
    const box = el('div'); box.style.display = 'flex'; box.style.gap = '8px'; box.style.alignItems = 'center'; box.style.flexWrap = 'wrap';
    const which = el('select');
    for (const s of IM.sources) { const o = el('option', null, s.name); o.value = s.name; if (s === src) o.selected = true; which.append(o); }
    which.onchange = () => { IM.pick = which.value; IM.profile = null; render(); };
    box.append(which);
    if (src.profiles.length > 1) {
      const prof = el('select');
      for (const [dir, name] of src.profiles) { const o = el('option', null, name); o.value = dir; if (dir === (IM.profile || src.profiles[0][0])) o.selected = true; prof.append(o); }
      prof.onchange = () => { IM.profile = prof.value; };
      box.append(prof);
    }
    rows.push(item('From another browser', 'Its bookmarks, history and saved passwords, read from its own files. Nothing is changed there', box));
    const what = el('div'); what.style.display = 'flex'; what.style.gap = '14px'; what.style.alignItems = 'center'; what.style.flexWrap = 'wrap';
    for (const [k, label] of [['bookmarks', 'Bookmarks'], ['history', 'History'], ['passwords', 'Passwords']]) {
      const l = el('label'); l.style.display = 'flex'; l.style.gap = '5px'; l.style.alignItems = 'center';
      const c = el('input'); c.type = 'checkbox'; c.checked = IM.what[k]; c.onchange = () => { IM.what[k] = c.checked; };
      l.append(c, document.createTextNode(label));
      what.append(l);
    }
    const go = pill(IM.busy ? 'Bringing in…' : 'Import', () => {
      if (IM.busy) return;
      IM.busy = true; IM.note = '';
      post({ t: 'import', source: src.name, profile: IM.profile || src.profiles[0][0], ...IM.what });
      render();
    }, IM.busy);
    what.append(go);
    rows.push(item('Bring in', null, what, { sub: true }));
  }
  if (IM.note) rows.push(item(IM.note, null, null, { sub: true }));
  const files = el('div'); files.style.display = 'flex'; files.style.gap = '8px';
  files.append(pill('Bookmarks file…', () => post({ t: 'importFile', kind: 'bookmarks' })), pill('Passwords file…', () => post({ t: 'importFile', kind: 'passwords' })));
  rows.push(item('From a file', 'A bookmarks .html any browser exports, or a passwords .csv from Chrome, Edge, Firefox or a password manager', files));
  return rows;
}

/// Settings › Passwords: every site and account kept, a password shown
/// or copied only after Windows Hello.
function passwords() {
  const rows = [item('Offer to save passwords', 'When you sign in, Lull offers to keep the password, and fills it in next time. They are kept in Windows Credential Manager, under your Windows account', toggle('passwords.offer'))];
  const search = el('input'); search.type = 'text'; search.id = 'pw-filter'; search.placeholder = 'Search passwords'; search.value = PW.filter;
  search.oninput = () => { PW.filter = search.value; render(); };
  const add = pill('Add…', () => { PW.adding = PW.adding ? null : { site: '', account: '', password: '' }; render(); });
  const head = el('div'); head.style.display = 'flex'; head.style.gap = '8px'; head.style.alignItems = 'center';
  head.append(search, add);
  rows.push(item(PW.list.length ? `${PW.list.length} saved` : 'None saved yet', null, head));
  if (PW.adding) {
    const a = PW.adding;
    const box = el('div'); box.style.display = 'flex'; box.style.gap = '6px'; box.style.flexWrap = 'wrap'; box.style.alignItems = 'center';
    const field = (id, ph, key, type) => { const i = el('input'); i.id = id; i.type = type || 'text'; i.placeholder = ph; i.value = a[key]; i.oninput = () => { a[key] = i.value; }; i.autocomplete = 'off'; i.spellcheck = false; return i; };
    const pwBox = field('pw-add-pass', 'Password', 'password', 'password');
    const eye = pill('Show', () => { pwBox.type = pwBox.type === 'password' ? 'text' : 'password'; eye.textContent = pwBox.type === 'password' ? 'Show' : 'Hide'; });
    const save = pill('Save', () => { if (!a.site.trim() || !a.password) return; post({ t: 'passwordAdd', site: a.site, account: a.account, password: a.password }); PW.adding = null; render(); });
    box.append(field('pw-add-site', 'example.com', 'site'), field('pw-add-user', 'Account', 'account'), pwBox, eye, save);
    rows.push(item('Add a password', null, null, { sub: true, below: box }));
  }
  const q = PW.filter.trim().toLowerCase();
  for (const e of PW.list.filter(e => !q || e.site.toLowerCase().includes(q) || e.account.toLowerCase().includes(q))) {
    const k = e.site + '\n' + e.account;
    const box = el('div'); box.style.display = 'flex'; box.style.gap = '6px'; box.style.alignItems = 'center';
    const shown = PW.shown[k];
    if (shown && shown.password != null) { const code = el('code', null, shown.password); code.style.userSelect = 'all'; box.append(code); }
    else if (shown && shown.note) box.append(el('span', 'value', shown.note));
    box.append(
      pill('Show', () => post({ t: 'passwordShow', site: e.site, account: e.account })),
      pill('Copy', () => post({ t: 'passwordCopy', site: e.site, account: e.account })),
    );
    const del = pill('Delete', () => {
      if (del.dataset.sure) { post({ t: 'passwordDelete', site: e.site, account: e.account }); return; }
      del.dataset.sure = '1'; del.textContent = 'Delete for good'; del.classList.add('danger');
    });
    box.append(del);
    rows.push(item(e.site.replace(/^https:\/\//, ''), e.account || '(no account name)', box, { sub: true }));
  }
  if (PW.never.length) {
    for (const site of PW.never) {
      rows.push(item(site.replace(/^https:\/\//, ''), 'Never offered here', pill('Offer again', () => post({ t: 'neverRemove', site })), { sub: true }));
    }
  }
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
    group('Passwords', passwords()),
    group('Import', importing()),
    group('Sync', syncing()),
    group('Extensions', extensionsGroup()),
    group('About Lull', aboutGroup()),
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
    UPD = m.update || {}; SYNC = m.sync || {}; P = m.prefs; ENGINES = m.engines; FILTERS = m.filters; SPACES = m.spaces || []; PROFILES = m.profiles || []; render();
  }
  else if (m.t === 'passwords') { PW.list = m.list || []; PW.never = m.never || []; render(); }
  else if (m.t === 'passwordShown') {
    const k = m.site + '\n' + m.account;
    PW.shown[k] = m.refused ? { note: 'Not shown: Windows Hello did not confirm it was you' } : m.copied ? { note: 'Copied' } : { password: m.password };
    render();
    // Never for longer than it takes to read it.
    clearTimeout(PW.timers[k]);
    PW.timers[k] = setTimeout(() => { delete PW.shown[k]; render(); }, m.password != null ? 20000 : 3000);
  }
  else if (m.t === 'extensions') { EX.list = m.list || []; EX.busy = !!m.busy; EX.note = m.note || ''; render(); }
  else if (m.t === 'importSources') { IM.sources = m.sources || []; if (IM.sources.length && !IM.pick) IM.pick = IM.sources[0].name; render(); }
  else if (m.t === 'imported') {
    IM.busy = false;
    const parts = [];
    if (m.bookmarks) parts.push(`${m.bookmarks} bookmark${m.bookmarks === 1 ? '' : 's'}`);
    if (m.history) parts.push(`${m.history} page${m.history === 1 ? '' : 's'} of history`);
    if (m.passwords) parts.push(`${m.passwords} password${m.passwords === 1 ? '' : 's'}`);
    let note = parts.length ? `Brought in ${parts.join(', ')}.` : 'Nothing new to bring in.';
    if (m.sealed) note += ` ${m.sealed} password${m.sealed === 1 ? ' is' : 's are'} locked to ${m.name}: export them from ${m.name} as a .csv file (in its password settings) and choose that file below.`;
    IM.note = note;
    render();
  }
  else if (m.t === 'win') {
    const b = document.querySelector('#band .door[data-a=max]');
    b.textContent = m.max ? DOOR.restore : DOOR.max;
    b.title = m.max ? 'Restore' : 'Maximise';
  }
});
post({ t: 'ready' });
post({ t: 'passwords' });
post({ t: 'importSources' });
post({ t: 'extensions' });
