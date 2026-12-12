// An "Add to Lull" button on an extension's page in the Chrome Web Store,
// Edge Add-ons or Firefox Add-ons: Lull downloads the extension from the
// store itself (a Firefox add-on is converted).
(() => {
  if (window.top !== window) return;
  const host = location.hostname;
  const firefox = host === 'addons.mozilla.org';
  if (host !== 'chromewebstore.google.com' && host !== 'microsoftedge.microsoft.com' && !firefox) return;
  const post = m => window.chrome && chrome.webview && chrome.webview.postMessage(m);
  const idOf = () => {
    const m = firefox
      ? location.pathname.match(/\/firefox\/addon\/([^/]+)\/?$/)
      : location.pathname.match(/\/detail\/(?:[^/]+\/)?([a-p]{32})(?:[/?#]|$)/);
    return m ? decodeURIComponent(m[1]) : null;
  };
  const linkOf = id => firefox ? `https://addons.mozilla.org/firefox/addon/${id}/` : id;
  let button = null;
  let have = new Set();
  let busy = null;

  const draw = () => {
    const id = idOf();
    if (!id) { if (button) button.hidden = true; return; }
    if (!button) {
      button = document.createElement('button');
      button.setAttribute('style', [
        'position:fixed', 'z-index:2147483647', 'top:14px', 'right:18px',
        'font:600 14px "Segoe UI",system-ui,sans-serif', 'padding:10px 18px',
        'border-radius:999px', 'border:0', 'background:#3a46a8', 'color:#fff',
        'box-shadow:0 6px 18px rgba(0,0,0,.18)', 'cursor:pointer',
      ].join(';'));
      button.addEventListener('click', () => {
        const id = idOf();
        if (!id || have.has(id)) return;
        busy = id;
        draw();
        post({ t: 'extAdd', link: linkOf(id) });
      });
      (document.body || document.documentElement).appendChild(button);
    }
    button.hidden = false;
    const added = have.has(id);
    button.textContent = added ? 'Added to Lull' : busy === id ? 'Adding to Lull…' : 'Add to Lull';
    button.disabled = added || busy === id;
    button.style.opacity = added ? '.7' : '1';
  };

  if (window.chrome && chrome.webview) chrome.webview.addEventListener('message', e => {
    const m = typeof e.data === 'string' ? JSON.parse(e.data) : e.data;
    if (m.t !== 'extHave') return;
    have = new Set((firefox ? m.firefox : m.chrome) || []);
    if (busy && (have.has(busy) || m.failed)) busy = null;
    draw();
  });

  // The store moves between pages without loading: watch the address.
  let last = '';
  const watch = () => {
    if (location.href !== last) {
      last = location.href;
      if (idOf()) post({ t: 'extHave' });
      draw();
    }
  };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', watch); else watch();
  setInterval(watch, 700);
})();
