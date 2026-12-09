// The band over a pop-up window's page. Rust sends what to show and does
// what the doors ask.
'use strict';

const wv = window.chrome && window.chrome.webview;
const post = m => wv && wv.postMessage(m);
const $ = s => document.querySelector(s);
const DOOR = { min: '', max: '', restore: '', close: '' };

for (const b of document.querySelectorAll('.door')) {
  b.textContent = DOOR[b.dataset.a];
  b.onclick = () => post({ t: 'win', a: b.dataset.a });
}

wv && wv.addEventListener('message', e => {
  const m = e.data;
  if (m.t !== 'page') return;
  // A padlock for https, a warning sign for a page sent in the clear.
  const lock = $('#lock');
  lock.textContent = m.secure == null ? '' : m.secure ? '' : '';
  lock.className = m.secure === false ? 'warn' : '';
  lock.title = m.secure == null ? '' : m.secure ? 'Secure connection' : 'Not secure';
  $('#host').textContent = m.host;
  $('#title').textContent = m.title && m.title !== m.host ? m.title : '';
  const max = $('.door[data-a=max]');
  max.textContent = m.max ? DOOR.restore : DOOR.max;
  max.title = m.max ? 'Restore' : 'Maximise';
});
post({ t: 'ready' });
