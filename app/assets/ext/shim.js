// Surf · emergente de extensión en WebView2. Cada webview de WebView2 es para las extensiones una «ventana» con una
// sola pestaña; el emergente es otro webview más. Dentro del emergente, «la pestaña activa de la ventana actual»
// sería el propio emergente. Este script (lo inyecta Surf solo en el webview del emergente, con CFG = {url, nth})
// hace que las consultas de pestañas del emergente apunten a la pestaña que mira el usuario, como en Chrome.
// No concede nada: el motor sigue aplicando los permisos de la extensión a esa pestaña.
(() => {
  'use strict';
  if (window.top !== window || window.__surfShim) return;
  if (location.protocol !== 'chrome-extension:' || typeof chrome === 'undefined' || !chrome.runtime || !chrome.runtime.id || !chrome.tabs) return;
  window.__surfShim = 1;
  const CFG = /*SURF_CFG*/null || {};
  const T = chrome.tabs, W = chrome.windows;
  const o = {};
  for (const k of ['query', 'get', 'getCurrent']) if (typeof T[k] === 'function') o[k] = T[k].bind(T);
  const ow = {};
  if (W) for (const k of ['get', 'getAll', 'getCurrent', 'getLastFocused']) if (typeof W[k] === 'function') ow[k] = W[k].bind(W);

  // Admite también la forma con callback de las API de Chrome.
  const wrap = (fn) => function (...args) {
    const cb = typeof args[args.length - 1] === 'function' ? args.pop() : null;
    const p = fn(...args);
    if (!cb) return p;
    p.then((v) => cb(v), (e) => { console.warn('[surf]', e); cb(undefined); });
  };
  const set = (obj, name, fn) => { try { obj[name] = fn; } catch (_) {} if (obj[name] !== fn) { try { Object.defineProperty(obj, name, { value: fn, configurable: true, writable: true }); } catch (_) {} } };
  const bare = (u) => (u || '').split('#')[0];

  // En Chrome el emergente ya mide lo que su contenido cuando la extensión pregunta por las pestañas (el tamaño se
  // calcula en el propio proceso de la página). Aquí nace de 1×1 y Surf lo ajusta después de medirlo: hasta entonces
  // (600 ms como mucho) las consultas de pestañas esperan. Algunas extensiones leen el tamaño de la ventana justo
  // después y lo adoptan (Proton Pass: si no, se queda de 1 px de ancho).
  const sized = new Promise((resolve) => {
    const ok = () => innerWidth >= 20 && innerHeight >= 20;
    if (ok()) { resolve(); return; }
    let timer = 0;
    const done = () => { clearTimeout(timer); removeEventListener('resize', check); resolve(); };
    const check = () => { if (ok()) done(); };
    timer = setTimeout(done, 600);
    addEventListener('resize', check);
  });

  // Quién es el emergente y cuál es la pestaña del usuario (misma URL; con varias iguales, la n-ésima por antigüedad).
  const ready = (async () => {
    let me = null, target = null;
    try { me = (await o.getCurrent()) || null; } catch (_) {}
    if (CFG.url) {
      try {
        const same = (await o.query({})).filter((t) => (!me || t.id !== me.id) && bare(t.url || t.pendingUrl) === bare(CFG.url)).sort((a, b) => a.id - b.id);
        target = same[Math.min(CFG.nth | 0, same.length - 1)] || null;
      } catch (e) { console.warn('[surf]', e); }
    }
    return { me, target };
  })();

  set(T, 'query', wrap(async (q) => {
    await sized;
    q = Object.assign({}, q || {});
    const wt = q.windowType;
    delete q.windowType;
    if (wt && wt !== 'normal') return [];
    const { active, highlighted, currentWindow, lastFocusedWindow } = q;
    delete q.active; delete q.highlighted; delete q.currentWindow; delete q.lastFocusedWindow;
    if (q.windowId === -2) delete q.windowId;
    if (currentWindow === false || lastFocusedWindow === false) return [];
    const r = await ready;
    let tabs = await o.query(q);
    if (r.me) tabs = tabs.filter((t) => t.id !== r.me.id);
    const act = r.target ? r.target.id : null;
    for (const t of tabs) { t.active = t.id === act; t.highlighted = t.active; }
    if (currentWindow || lastFocusedWindow) tabs = tabs.filter((t) => !r.target || t.windowId === r.target.windowId);
    if (active !== undefined) tabs = tabs.filter((t) => t.active === active);
    if (highlighted !== undefined) tabs = tabs.filter((t) => t.highlighted === highlighted);
    return tabs;
  }));
  // En Chrome el emergente no es una pestaña (`getCurrent` → undefined); si lo fuera, algunas (Proton Pass) se
  // maquetan como página completa.
  set(T, 'getCurrent', wrap(async () => { await sized; return undefined; }));
  // Funciones cuyo primer argumento (opcional) es la pestaña: sin él, Chrome usa la activa.
  for (const name of ['reload', 'update', 'getZoom', 'getZoomSettings', 'setZoom', 'setZoomSettings', 'goBack', 'goForward', 'detectLanguage', 'discard']) {
    if (typeof T[name] !== 'function') continue;
    const orig = T[name].bind(T);
    set(T, name, wrap(async (...args) => {
      const missing = name === 'setZoom' ? args.length < 2 : typeof args[0] !== 'number';
      if (missing) { const r = await ready; if (r.target) args.unshift(r.target.id); }
      return orig(...args);
    }));
  }
  if (typeof T.captureVisibleTab === 'function') {
    const orig = T.captureVisibleTab.bind(T);
    set(T, 'captureVisibleTab', wrap(async (...args) => {
      if (typeof args[0] !== 'number') {
        if (args[0] == null) args.shift();
        const r = await ready;
        if (r.target) args.unshift(r.target.windowId);
      }
      return orig(...args);
    }));
  }
  if (W && ow.get) {
    const norm = (w) => { if (w && w.type === 'popup') w.type = 'normal'; return w; };
    const opts = (i) => (i && typeof i === 'object' ? Object.fromEntries(Object.entries(i).filter(([k]) => k !== 'windowTypes')) : {});
    const current = (native) => async (i) => {
      const r = await ready;
      if (r.target) { const w = norm(await ow.get(r.target.windowId, opts(i))); if (w) w.focused = true; return w; }
      return norm(await native(opts(i)));
    };
    if (ow.getCurrent) set(W, 'getCurrent', wrap(current(ow.getCurrent)));
    if (ow.getLastFocused) set(W, 'getLastFocused', wrap(current(ow.getLastFocused)));
    if (ow.getAll) set(W, 'getAll', wrap(async (i) => {
      if (i && i.windowTypes && !i.windowTypes.includes('normal')) return [];
      const r = await ready;
      let ws = await ow.getAll(opts(i));
      if (r.me) ws = ws.filter((w) => w.id !== r.me.windowId);
      return ws.map(norm);
    }));
  }
})();
