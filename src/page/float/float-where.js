// From Search for Mac's Float.swift by Office Commun (MIT, see LICENSE-Search).
(function () {
  var video = document.querySelector('[data-office-float]')
    || document.querySelector('video');
  if (!video || !video.duration || !isFinite(video.duration)) return [0, true];
  return [video.currentTime / video.duration, !video.paused];
})();
