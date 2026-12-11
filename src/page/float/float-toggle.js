// From Search for Mac's Float.swift by Office Commun (MIT, see LICENSE-Search).
(function () {
  var video = document.querySelector('[data-office-float]')
    || document.querySelector('video');
  if (!video) return true;
  if (video.paused) { video.play(); } else { video.pause(); }
  return !video.paused;
})();
