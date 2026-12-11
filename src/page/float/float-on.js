// From Search for Mac's Float.swift by Office Commun (MIT, see LICENSE-Search).
(function () {
  var videos = document.querySelectorAll('video');
  var unseen = window.__officeFloatUnseen || function () { return false; };
  // Floating out on its own, only a video somebody watches (see real).
  var only = window.__officeFloatOnly;
  window.__officeFloatOnly = null;
  // A video with a picture to show, before one without: YouTube Music
  // plays a song through a video that is hidden, or has no picture at
  // all, and shows the album's cover beside it. Floated as a video, the
  // window showed whatever of the player was left, its buttons and tabs.
  function pictured(v) {
    var b = v.getBoundingClientRect();
    return v.videoWidth > 0 && v.videoHeight > 0 && b.width > 0 && b.height > 0;
  }
  var best = null, area = 0, blind = null, most = 0;
  for (var i = 0; i < videos.length; i++) {
    var v = videos[i];
    if ((v.paused && !unseen(v)) || v.ended || v.readyState < 2) continue;
    if (only && !only(v)) continue;
    var box = v.getBoundingClientRect();
    if (!pictured(v)) {
      if (box.width * box.height >= most) { most = box.width * box.height; blind = v; }
    } else if (box.width * box.height >= area) { area = box.width * box.height; best = v; }
  }
  // Such a song floats as its cover: the one the page gives the system
  // for Now Playing, or else the largest picture in its player. With
  // neither there is nothing to show, and nothing floats.
  var art = document.getElementById('office-float-art');
  if (art) art.remove();
  window.__officeFloatArt = null;
  if (!best && blind) {
    var cover = coverOf(blind);
    if (!cover) return 'none';
    best = blind;
    art = document.createElement('img');
    art.id = 'office-float-art';
    art.alt = '';
    art.src = cover;
    document.body.appendChild(art);
    window.__officeFloatArt = function () {
      var now = coverOf(best);
      if (now && art.getAttribute('src') !== now) art.src = now;
    };
  }
  function coverOf(v) {
    try {
      var meta = navigator.mediaSession && navigator.mediaSession.metadata;
      var list = meta && meta.artwork ? Array.prototype.slice.call(meta.artwork) : [];
      var pick = null, side = -1;
      for (var a = 0; a < list.length; a++) {
        var n = parseInt(String(list[a].sizes || '0').split('x')[0], 10) || 0;
        if (list[a].src && n > side) { side = n; pick = list[a].src; }
      }
      if (pick) return pick;
    } catch (e) {}
    for (var up = v.parentElement; up && up !== document.body && up !== document.documentElement; up = up.parentElement) {
      var found = null, big = 64 * 64, imgs = up.querySelectorAll('img');
      for (var k = 0; k < imgs.length; k++) {
        var r = imgs[k].getBoundingClientRect(), s = getComputedStyle(imgs[k]);
        if (!imgs[k].currentSrc || s.visibility !== 'visible' || s.opacity === '0') continue;
        if (r.width * r.height >= big) { big = r.width * r.height; found = imgs[k].currentSrc; }
      }
      if (found) return found;
    }
    return null;
  }
  if (!best) return 'none';

  var r = best.getBoundingClientRect(), vw = best.videoWidth, vh = best.videoHeight;
  // Where the video was in the page, at what size of page, for the
  // landing to wait for (see off). Not while the last float is still
  // landing: the page isn't as it was yet, and the place it is going
  // back to is the one kept from before. And whether Twitch's chat was
  // open, for opening it again (see off).
  var wait = window.__officeFloatWait;
  if (!window.__officeFloatHome || !(window.__officeFloatLanding || (wait && wait.landing && !wait.settled))) {
    window.__officeFloatHome = {
      box: [r.left + scrollX, r.top + scrollY, r.width, r.height],
      size: [best.offsetWidth, best.offsetHeight],
      wide: innerWidth, high: innerHeight,
      chat: !!document.querySelector('.right-column:not(.right-column--collapsed) [data-a-target="right-column__toggle-collapse-btn"]')
    };
  }
  var size = window.__officeFloatHome.size;
  // And the picture in it, as `contain` fits it. Twitch's player, in its
  // Studio mode, gives the video the page's whole height and draws the
  // picture in the middle of it, between black bars: scaled whole, the
  // bars took up the little window, and the picture a part of it.
  var shown = size;
  if (vw && vh && size[0] && size[1]) {
    var within = Math.min(size[0] / vw, size[1] / vh);
    shown = [vw * within, vh * within];
  }

  // A landing still waiting for its tab is called off: the page is out
  // again.
  window.__officeFloatLanding = null;
  window.__officeFloatWait = null;
  best.setAttribute('data-office-float', '');
  var sheet = document.getElementById('office-float');
  if (!sheet) {
    sheet = document.createElement('style');
    sheet.id = 'office-float';
    (document.head || document.documentElement).appendChild(sheet);
  }
  // The sheet, for the video laid out at `size` with its picture at
  // `shown` in it: again each time the little window has been resized
  // (see refit).
  function dress(size, shown) { return [
    'html.office-floating, html.office-floating body {',
    'background:#000 !important; overflow:hidden !important; margin:0 !important}',
    'html.office-floating body > * { visibility:hidden !important }',
    // And everything else, ancestors of the video aside: a part that
    // makes itself visible again comes back whatever its ancestors say.
    // YouTube Music's do — its top bar, side drawer, the page's content
    // and the player bar at the foot, fixed and above the player — and
    // floating a music video from a playlist, the little window showed
    // them over the video, the player bar's buttons stacked (idea 933).
    'html.office-floating body *:not([data-office-float]):not(:has([data-office-float])):not(#office-float-art)',
    ':not(.player-timedtext):not(.player-timedtext *) { visibility:hidden !important }',
    'html.office-floating [data-office-float] {',
    'visibility:visible !important; position:fixed !important;',
    'left:0 !important; top:0 !important; right:0 !important; bottom:0 !important;',
    'width:100vw !important; height:100vh !important;',
    'max-width:none !important; max-height:none !important;',
    // The player's own box and clipping must not cut off the floating picture.
    'min-width:0 !important; min-height:0 !important; margin:0 !important; padding:0 !important; border:0 !important;',
    'clip-path:none !important; mask:none !important; -webkit-mask:none !important;',
    // Players such as Netflix center the element with a translation.
    // With our top/left at zero, that moves it out of the floating window.
    'transform:none !important; translate:none !important; rotate:none !important; scale:none !important;',
    'opacity:1 !important; object-fit:contain !important; z-index:2147483647 !important}',
    // Better, where WebKit can divide one length by another: the video
    // keeps the size it had in its tab, and is only scaled to the
    // window, its picture as large as it goes whole and in the middle,
    // and whatever is around the picture off the window's edges. Made the
    // window's size, its picture is redrawn at that size by another of
    // WebKit's processes a third of a second after everything else, and
    // until then it showed at its old size shrunk with the page, in a
    // part of the window, before growing to fill it.
    size[0] && size[1] ? [
      '@supports (scale: calc(100vw / 1px)) {',
      'html.office-floating [data-office-float] {',
      '--office-float-by: min(calc(100vw / ' + shown[0] + 'px), calc(100vh / ' + shown[1] + 'px));',
      'right:auto !important; bottom:auto !important; margin:0 !important; box-sizing:border-box !important;',
      'width:' + size[0] + 'px !important; height:' + size[1] + 'px !important;',
      'min-width:0 !important; min-height:0 !important; transform-origin:0 0 !important;',
      'transform:translate(calc((100vw - ' + size[0] + 'px * var(--office-float-by)) / 2),',
      ' calc((100vh - ' + size[1] + 'px * var(--office-float-by)) / 2)) scale(var(--office-float-by)) !important}}'
    ].join('') : '',
    // Netflix renders timed text after the video, in a layer of its own
    // beside it or one level up. Keep it above the video without
    // exposing the rest of the player.
    'html.office-floating [data-office-float] ~ .player-timedtext,',
    'html.office-floating :has(> [data-office-float]) > .player-timedtext,',
    'html.office-floating :has([data-office-float]) > .player-timedtext {',
    'visibility:visible !important; z-index:2147483647 !important}',
    // Fixed or not, the video is still cut to the box of any ancestor
    // that clips — YouTube's player does — and in a window this small
    // that box sits partly or wholly off screen, more so on a page that
    // was scrolled. That was the black window.
    'html.office-floating body :has([data-office-float]) {',
    'overflow:visible !important;',
    // And fixed is only fixed to the window while no ancestor makes a
    // box of its own for it: a transform, a filter, containment, a
    // perspective, a backdrop, a container query — Twitch's player has
    // some — and the video was placed and sized inside that box instead,
    // part of it or none of it in the window. An ancestor drawn only
    // when on screen (content-visibility) wasn't drawn at all once the
    // rest of the page was hidden, and one faded out hid the video too.
    'transform:none !important; translate:none !important; rotate:none !important; scale:none !important;',
    'filter:none !important; backdrop-filter:none !important; -webkit-backdrop-filter:none !important;',
    'perspective:none !important; contain:none !important; container-type:normal !important;',
    'will-change:auto !important; content-visibility:visible !important;',
    // A transform on its way somewhere wins over all of this until it
    // gets there: YouTube Music's player slides up over the page, and
    // left before it had, or out of sight, where it never moves, the
    // video was a window's height below the little window.
    'transition:none !important; animation:none !important;',
    'clip-path:none !important; mask:none !important; -webkit-mask:none !important;',
    'opacity:1 !important}',
    // The player's own controls would sit under ours, and two sets of
    // buttons on one small window is one set too many.
    'html.office-floating [data-office-float]::-webkit-media-controls {',
    'display:none !important}',
    // A song's cover, over the whole window and whatever is under it.
    'html.office-floating #office-float-art {',
    'visibility:visible !important; display:block !important; position:fixed !important;',
    'left:0 !important; top:0 !important; width:100vw !important; height:100vh !important;',
    'margin:0 !important; padding:0 !important; border:0 !important; background:#000 !important;',
    'object-fit:contain !important; opacity:1 !important; transform:none !important;',
    'z-index:2147483647 !important; pointer-events:none !important}',
    'html:not(.office-floating) #office-float-art { display:none !important}'
  ].join(''); }
  sheet.textContent = dress(size, shown);
  document.documentElement.classList.add('office-floating');

  // The mark has to be defended.
  //
  // Everything but the marked element is hidden, so the moment a player
  // rebuilds its DOM — and they all do, on a quality change, an ad break,
  // a React re-render — the mark goes with the old element and the window
  // turns pure black while still holding a perfectly live page. That is the
  // black rectangle, and it is not an orphaned window at all.
  //
  // So the mark is put back on whatever is playing now, for as long as
  // the page is out: when a video starts to play, within a quarter of a
  // second of the page's elements changing or the mark being taken off
  // (a player rebuilding itself does both), and every two seconds for a
  // page that does neither. It was every quarter of a second whether
  // anything had changed or not.
  if (window.__officeFloatUnwatch) window.__officeFloatUnwatch();
  clearInterval(window.__officeFloatWatch);
  var remark = function () {
    // The next song's cover, once the page has it.
    if (window.__officeFloatArt) window.__officeFloatArt();
    if (document.querySelector('[data-office-float]')) return;
    var again = null, most = 0;
    var all = document.querySelectorAll('video');
    for (var j = 0; j < all.length; j++) {
      var one = all[j];
      if (one.paused || one.ended || one.readyState < 2) continue;
      var shape = one.getBoundingClientRect();
      if (shape.width * shape.height >= most) {
        most = shape.width * shape.height;
        again = one;
      }
    }
    if (again) again.setAttribute('data-office-float', '');
  };
  var queued = null;
  var changes = new MutationObserver(function () {
    if (!queued) queued = setTimeout(function () { queued = null; remark(); }, 250);
  });
  changes.observe(document.documentElement, {
    childList: true, subtree: true, attributes: true, attributeFilter: ['data-office-float']
  });
  // Media events don't bubble: caught on the way down.
  document.addEventListener('playing', remark, true);
  window.__officeFloatWatch = setInterval(remark, 2000);

  // Scaled, the video kept the size it had in its tab, and that is the
  // size a player sees: hls.js, dash.js, Shaka and Bitmovin choose a
  // stream's quality from the video's own size (clientWidth × the
  // screen's scale) and measure it again on a resize or as a
  // ResizeObserver says. F1 TV's dropped in a small window and stayed
  // low with the window made nearly the screen's size (idea 1413). So
  // once the window has kept still for a moment, the video is laid out
  // at the size it is seen at, the scale back to 1, and the page told.
  // Not on each step of a resize: every one would be a relayout, and
  // the picture redrawn at the new size a moment after the rest.
  var fitting = null;
  var refit = function () {
    clearTimeout(fitting);
    fitting = setTimeout(function () {
      fitting = null;
      if (!document.documentElement.classList.contains('office-floating')) return;
      if (!size[0] || !size[1] || !shown[0] || !shown[1] || !innerWidth || !innerHeight) return;
      var by = Math.min(innerWidth / shown[0], innerHeight / shown[1]);
      if (!(by > 0) || Math.abs(by - 1) * Math.max(size[0], size[1]) < 2) return;
      size = [size[0] * by, size[1] * by];
      shown = [shown[0] * by, shown[1] * by];
      var now = document.getElementById('office-float');
      if (now) now.textContent = dress(size, shown);
      // Players that measure on the window's resize, measured before
      // this: once more, at the new size.
      dispatchEvent(new Event('resize'));
    }, 400);
  };
  if (size[0] && size[1]) {
    addEventListener('resize', refit);
    refit();
  }
  window.__officeFloatUnwatch = function () {
    changes.disconnect();
    clearTimeout(queued);
    clearTimeout(fitting);
    removeEventListener('resize', refit);
    document.removeEventListener('playing', remark, true);
    window.__officeFloatUnwatch = null;
  };

  // Where the picture is once the rest of the page is out of the way,
  // as large as it goes whole and in the middle, for cutting it out of a
  // picture of the page taken then (Float.still, Browser.lift).
  // A cover has no frame to cut out yet: the window's black until it is in.
  if (window.__officeFloatArt) return { floating: true, page: [innerWidth, innerHeight] };
  var whole = shown[0] && shown[1] ? shown : [vw, vh];
  var by = Math.min(innerWidth / whole[0], innerHeight / whole[1]) || 0;
  var alone = [(innerWidth - whole[0] * by) / 2, (innerHeight - whole[1] * by) / 2, whole[0] * by, whole[1] * by];
  return { floating: true, alone: alone, page: [innerWidth, innerHeight] };
})();
