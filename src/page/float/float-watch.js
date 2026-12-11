// From Search for Mac's Float.swift by Office Commun (MIT, see LICENSE-Search).
(function () {
  if (window.__officeFloatUnseen) return;
  var stopped = new WeakSet();
  document.addEventListener('pause', function (e) {
    if (e.isTrusted && document.visibilityState === 'hidden') stopped.add(e.target);
  }, true);
  // Seen again: WebKit has played its own again by now, and one still
  // paused was paused by hand while out of sight, with the media keys.
  document.addEventListener('visibilitychange', function () {
    if (document.visibilityState === 'visible') stopped = new WeakSet();
  }, true);
  window.__officeFloatUnseen = function (v) { return v.paused && stopped.has(v); };
  // The videos heard playing, for `real`: one muted since still counts.
  var heard = new WeakSet();
  function listen(e) {
    var v = e.target;
    if (v && v.tagName === 'VIDEO' && !v.paused && !v.muted && v.volume > 0) heard.add(v);
  }
  ['play', 'playing', 'volumechange'].forEach(function (name) {
    document.addEventListener(name, listen, true);
  });
  window.__officeFloatHeard = function (v) { return heard.has(v) || (!v.muted && v.volume > 0); };
})();
