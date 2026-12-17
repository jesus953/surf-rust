// Surf · Chrome Web Store: en la ficha de una extensión ofrece añadirla a Surf (la instalación la confirma el usuario en Surf).
(() => {
  if (window.top !== window || window.__surfStore) return;
  if (!/^(chromewebstore\.google\.com|chrome\.google\.com)$/.test(location.hostname)) return;
  window.__surfStore = 1;
  const idOf = () => { const m = /\/detail\/(?:[^/]+\/)?([a-p]{32})(?:[/?#]|$)/.exec(location.pathname + '/'); return m ? m[1] : null; };
  let btn = null;
  const sync = () => {
    const id = idOf();
    if (!id) { if (btn) { btn.remove(); btn = null; } return; }
    if (!btn) {
      btn = document.createElement('button');
      btn.type = 'button';
      btn.textContent = 'Añadir a Surf';
      btn.style.cssText = 'position:fixed;right:24px;bottom:24px;z-index:2147483647;padding:10px 18px;border-radius:999px;border:0;background:#0b57d0;color:#fff;font:500 14px "Segoe UI",system-ui,sans-serif;box-shadow:0 2px 8px rgba(0,0,0,.3);cursor:pointer';
      btn.addEventListener('click', () => { const i = idOf(); if (i) { try { window.ipc.postMessage('surf-ext-add:' + i); } catch (_) {} } });
    }
    if (!btn.isConnected && document.body) document.body.appendChild(btn);
  };
  setInterval(sync, 800);
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', sync, { once: true }); else sync();
})();
