// From Search for Mac's Float.swift by Office Commun (MIT, see LICENSE-Search).
(function () {
  if (!document.documentElement.classList.contains('office-floating')) {
    window.__officeFloatGone = null;
    return false;
  }
  var art = !!window.__officeFloatArt;
  function shows(v) {
    return v.isConnected && !v.error && (v.currentSrc || v.srcObject) && v.readyState > 0
      && (art || v.getClientRects().length > 0);
  }
  var v = document.querySelector('video[data-office-float]'), why = null;
  if (!v || !shows(v)) why = 'gone';
  else if (v.ended) why = 'ended';
  if (why) {
    var all = document.querySelectorAll('video');
    for (var i = 0; i < all.length; i++) {
      var one = all[i];
      if (one !== v && !one.paused && !one.ended && one.readyState >= 2 && shows(one)) { why = null; break; }
    }
  }
  var was = window.__officeFloatGone;
  if (!why) { window.__officeFloatGone = null; return false; }
  if (!was || was.why !== why) { window.__officeFloatGone = { why: why, since: Date.now() }; return false; }
  return Date.now() - was.since >= (why === 'ended' ? 10000 : 1000);
})();
