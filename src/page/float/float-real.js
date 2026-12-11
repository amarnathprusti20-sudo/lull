// From Search for Mac's Float.swift by Office Commun (MIT, see LICENSE-Search).
window.__officeFloatOnly = function (v) {
  var heard = window.__officeFloatHeard ? window.__officeFloatHeard(v) : (!v.muted && v.volume > 0);
  if (!heard) return false;
  if (isFinite(v.duration) && v.duration > 0 && v.duration < 10) return false;
  var b = v.getBoundingClientRect();
  if (v.videoWidth > 0 && b.width > 0 && b.height > 0 && b.width * b.height < 320 * 180) return false;
  for (var up = v; up && up !== document.body && up !== document.documentElement; up = up.parentElement) {
    if (up !== v && up.tagName === 'A' && up.hasAttribute('href')) return false;
    var name = up.tagName + ' ' + (up.id || '') + ' ' + (typeof up.className === 'string' ? up.className : '');
    if (/(^|[\s_-])(preview|thumbnail)(?=$|[\s_-])/i.test(name) || /(^|[\s_-])(preview|thumbnail)[A-Z]/.test(name)) return false;
  }
  return true;
};
