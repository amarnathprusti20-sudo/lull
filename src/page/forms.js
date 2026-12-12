// After Search for Mac's Forms.swift by Office Commun (MIT, see LICENSE-Search):
// whether there is a sign-in on the page, and when one has just been sent,
// so its password can be offered a place in Lull's vault. Filling goes
// through the field's own setter and fires the events a keystroke would.
(function () {
  if (window !== window.top || window.__lullForms) return;
  var send = window.chrome && window.chrome.webview && window.chrome.webview.postMessage.bind(window.chrome.webview);
  if (!send) return;
  var forms = {};
  Object.defineProperty(window, '__lullForms', { value: forms });
  function passwordBox(el) {
    if (!el || el.tagName !== 'INPUT') return false;
    var kind = (el.type || '').toLowerCase();
    return kind === 'password' || (kind === 'text' && /(^|\s)current-password(\s|$)/i.test(el.getAttribute('autocomplete') || ''));
  }
  function textBox(el) {
    if (!el || el.tagName !== 'INPUT') return false;
    var kind = (el.type || 'text').toLowerCase();
    return kind === 'text' || kind === 'email' || kind === 'tel' || kind === '';
  }
  function shown(el) {
    var r = el.getBoundingClientRect();
    if (r.width < 4 || r.height < 4) return false;
    var s = getComputedStyle(el);
    return s.visibility === 'visible' && parseFloat(s.opacity) > 0;
  }
  function boxOf(e) {
    var t = e.target;
    if (t && t.shadowRoot && e.composedPath) return e.composedPath()[0] || t;
    return t;
  }
  function inputs(root) { return Array.prototype.slice.call((root || document).querySelectorAll('input')); }
  // The account box that goes with a password box: the last shown text box
  // before it, in its form or else the page.
  function accountFor(pw) {
    var all = inputs(pw && pw.form ? pw.form : document);
    var at = pw ? all.indexOf(pw) : all.length;
    for (var i = at - 1; i >= 0; i--) {
      var b = all[i];
      if (textBox(b) && shown(b) && b.value !== undefined) return b;
    }
    // One said to be the account, anywhere.
    return document.querySelector('input[autocomplete~="username" i], input[autocomplete~="email" i], input[type="email"]');
  }
  // Asked once for each box: a sign-in in two steps shows its password
  // box after the account step without loading a new page, and is asked
  // for again there.
  var touched = new WeakSet(), lastPw = null, lastUser = '', asked = new WeakSet();
  function ask(box) {
    if (!box || asked.has(box)) return;
    asked.add(box);
    send({ t: 'pwFocus', pw: passwordBox(box) });
  }
  document.addEventListener('focusin', function (e) {
    var b = boxOf(e);
    if (passwordBox(b)) ask(b);
    else if (textBox(b) && /user|email|login|account/i.test((b.name || '') + ' ' + (b.id || '') + ' ' + (b.getAttribute('autocomplete') || '') + ' ' + (b.type || ''))) {
      if (document.querySelector('input[type="password"]') || /username|email/i.test(b.getAttribute('autocomplete') || '')) ask(b);
    }
  }, true);
  ['input', 'change'].forEach(function (kind) {
    document.addEventListener(kind, function (e) {
      var b = boxOf(e);
      if (passwordBox(b)) { touched.add(b); lastPw = b; var u = accountFor(b); if (u && u.value) lastUser = u.value; }
      else if (textBox(b) && b.value && /user|email|login|account|identifier/i.test((b.name || '') + ' ' + (b.id || '') + ' ' + (b.getAttribute('autocomplete') || '') + ' ' + (b.type || ''))) lastUser = b.value;
    }, true);
  });
  var sent = '';
  function offer() {
    var pw = lastPw;
    if (!pw || !touched.has(pw) || !pw.value || pw.value.length > 2000) return;
    // A new-password box beside it (a sign-up or a change): the newest one.
    var boxes = inputs(pw.form || document).filter(function (b) { return passwordBox(b) && b.value; });
    var newer = boxes.filter(function (b) { return /new-password/i.test(b.getAttribute('autocomplete') || ''); });
    var value = (newer.length ? newer[newer.length - 1] : pw).value;
    var u = accountFor(pw);
    var user = (u && u.value) || lastUser || '';
    var key = user + '\n' + value;
    if (key === sent) return;
    sent = key;
    send({ t: 'pwSubmit', user: user.slice(0, 300), pass: value });
  }
  document.addEventListener('submit', function () { offer(); }, true);
  document.addEventListener('keydown', function (e) {
    if (e.key === 'Enter' && passwordBox(boxOf(e))) setTimeout(offer, 0);
  }, true);
  document.addEventListener('click', function (e) {
    var t = e.target && e.target.closest && e.target.closest('button, input[type="submit"], input[type="button"], [role="button"]');
    if (t && lastPw && touched.has(lastPw)) setTimeout(offer, 0);
  }, true);
  window.addEventListener('pagehide', offer, true);

  function put(box, value) {
    var proto = Object.getPrototypeOf(box);
    var setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
    var own = Object.getOwnPropertyDescriptor(proto, 'value');
    try { box.focus(); } catch (e) {}
    (own && own.set && own.set !== setter ? own.set : setter).call(box, value);
    box.dispatchEvent(new Event('input', { bubbles: true }));
    box.dispatchEvent(new Event('change', { bubbles: true }));
  }
  // Lull's fill, from the sign-in card: the account and, where there is a
  // password box shown, the password.
  forms.fill = function (user, pass) {
    var pws = inputs().filter(function (b) { return passwordBox(b) && shown(b); });
    var pw = pws[0] || null;
    var u = accountFor(pw);
    if (!pw) {
      var a = document.activeElement;
      if (textBox(a)) u = a;
    }
    if (u && user && shown(u)) put(u, user);
    if (pw) { put(pw, pass); touched.add(pw); lastPw = pw; sent = (user || '') + '\n' + pass; }
    return !!(pw || u);
  };
})();
