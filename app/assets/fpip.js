// Reproductor flotante de Surf Rust (por ahora solo YouTube). Sustituye la «imagen dentro de imagen» de Chromium, cuyos
// controles no se pueden pintar: cuando se pide PiP (botón de la web o «Imagen en imagen automática» al cambiar de
// pestaña), avisa a la app, que saca la pestaña a una ventanita propia; la página deja a la vista solo el vídeo y pone
// encima una barra tipo nube (translúcida, con desenfoque) con los controles de Surf y el progreso en #ffc700.
(() => {
  if (window.top !== window || window.__surfFpip) return;
  if (!/(^|\.)youtube\.com$/.test(location.hostname)) return;
  window.__surfFpip = 1;
  const send = (m) => { try { window.ipc.postMessage('surf-fpip:' + m); } catch (_) {} };
  let cur = null;      // vídeo en la ventana flotante
  let on = false;      // la app ya ha sacado la pestaña
  const pipDesc = Object.getOwnPropertyDescriptor(Document.prototype, 'pictureInPictureElement');
  Object.defineProperty(Document.prototype, 'pictureInPictureElement', {
    configurable: true,
    get() { return cur || (pipDesc && pipDesc.get ? pipDesc.get.call(this) : null); },
  });
  const fakeWin = () => ({ get width() { return innerWidth; }, get height() { return innerHeight; }, onresize: null, addEventListener() {}, removeEventListener() {} });
  HTMLVideoElement.prototype.requestPictureInPicture = function () {
    cur = this;
    send('open');
    this.dispatchEvent(new Event('enterpictureinpicture'));
    return Promise.resolve(fakeWin());
  };
  Document.prototype.exitPictureInPicture = function () {
    if (cur) send('close');
    return Promise.resolve();
  };

  // ── Estilo: solo el reproductor, a pantalla completa de la ventanita ──
  const css = `
html.surf-fpip, html.surf-fpip body { overflow: hidden !important; background: #000 !important; }
html.surf-fpip #movie_player { position: fixed !important; inset: 0 !important; width: 100vw !important; height: 100vh !important; z-index: 2147483600 !important; background: #000 !important; }
html.surf-fpip #movie_player .html5-video-container, html.surf-fpip #movie_player video { position: absolute !important; left: 0 !important; top: 0 !important; right: auto !important; bottom: auto !important;
  width: 100vw !important; height: 100vh !important; margin: 0 !important; transform: none !important; object-fit: contain !important; }
html.surf-fpip #cinematics, html.surf-fpip #cinematics-container, html.surf-fpip .ytp-storyboard-framepreview, html.surf-fpip .ytp-videowall-still,
html.surf-fpip .ytp-endscreen-content, html.surf-fpip .ytp-suggested-action, html.surf-fpip .ytp-overlay-bottom-right { display: none !important; }
html.surf-fpip .ytp-chrome-bottom, html.surf-fpip .ytp-chrome-top, html.surf-fpip .ytp-gradient-bottom, html.surf-fpip .ytp-gradient-top,
html.surf-fpip .ytp-ce-element, html.surf-fpip .ytp-pause-overlay, html.surf-fpip .ytp-paid-content-overlay, html.surf-fpip .ytp-iv-video-content,
html.surf-fpip .ytp-cards-teaser, html.surf-fpip .ytp-tooltip, html.surf-fpip .ytp-spinner, html.surf-fpip .ytp-bezel-text-wrapper, html.surf-fpip .ytp-bezel,
html.surf-fpip #masthead-container, html.surf-fpip ytd-miniplayer { display: none !important; }`;
  // Iconos como nodos (YouTube exige Trusted Types: nada de HTML en texto).
  const P = (d, fill) => ['path', fill ? { d, fill: 'currentColor', stroke: 'none' } : { d }];
  const T = ['text', { x: 12, y: 15.2, 'text-anchor': 'middle', 'font-size': 7, 'font-weight': 700, stroke: 'none', fill: 'currentColor' }, '10'];
  const ICON = {
    back10: [P('M8 7H4.5V3.5'), P('M4.7 6.8A8 8 0 1 1 4 12'), T],
    fwd10: [P('M16 7h3.5V3.5'), P('M19.3 6.8A8 8 0 1 0 20 12'), T],
    play: [P('M8 5.5v13a1 1 0 0 0 1.5.86l10.5-6.5a1 1 0 0 0 0-1.72L9.5 4.64A1 1 0 0 0 8 5.5z', true)],
    pause: [['rect', { x: 6.5, y: 5, width: 3.6, height: 14, rx: 1.4, fill: 'currentColor', stroke: 'none' }], ['rect', { x: 13.9, y: 5, width: 3.6, height: 14, rx: 1.4, fill: 'currentColor', stroke: 'none' }]],
    vol: [P('M4 9.5v5h3.5L12 18.5v-13L7.5 9.5z', true), P('M15.5 9a4 4 0 0 1 0 6'), P('M18 6.5a7.5 7.5 0 0 1 0 11')],
    mute: [P('M4 9.5v5h3.5L12 18.5v-13L7.5 9.5z', true), P('M16 9.5l5 5M21 9.5l-5 5')],
    tab: [['rect', { x: 3.5, y: 5, width: 17, height: 14, rx: 3 }], P('M10 15l5-5M11 10h4v4')],
    close: [P('M7 7l10 10M17 7L7 17')],
  };
  const NS = 'http://www.w3.org/2000/svg';
  const svg = (k) => {
    const s = document.createElementNS(NS, 'svg');
    for (const [a, v] of Object.entries({ viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor', 'stroke-width': 1.8, 'stroke-linecap': 'round', 'stroke-linejoin': 'round' })) s.setAttribute(a, v);
    for (const [tag, attrs, text] of ICON[k]) {
      const n = document.createElementNS(NS, tag);
      for (const [a, v] of Object.entries(attrs)) n.setAttribute(a, v);
      if (text) n.textContent = text;
      s.append(n);
    }
    return s;
  };
  const el = (tag, cls, kids = [], title) => {
    const n = document.createElement(tag);
    if (cls) n.className = cls;
    if (title) n.title = title;
    for (const k of kids) n.append(k);
    return n;
  };
  const btn = (cls, icon, title) => el('button', cls, [svg(icon)], title);
  const setIcon = (b, icon) => { if (b.dataset.icon !== icon) { b.dataset.icon = icon; b.replaceChildren(svg(icon)); } };
  let host = null, root = null, hideT = 0, raf = 0, seeking = false;
  // Mandos por el reproductor de YouTube: si se toca el <video> por debajo, su estado sigue en «pausa» y lo vuelve a
  // parar al instante (pasaba: «va medio segundo y se para»).
  const yp = () => { const p = document.getElementById('movie_player'); return p && typeof p.playVideo === 'function' ? p : null; };
  // Mejor aún, sus propios botones (ocultos): así la página entera (no solo el reproductor) sabe que se ha pulsado
  // y no lo vuelve a pausar al poco (pasaba tras pausar y reanudar a mano).
  const ytBtn = (sel) => { const b = document.querySelector('#movie_player ' + sel); if (b) { b.click(); return true; } return false; };
  const play = () => { if (cur && cur.paused && ytBtn('.ytp-play-button')) return; const p = yp(); p ? p.playVideo() : cur && cur.play(); };
  const pause = () => { if (cur && !cur.paused && ytBtn('.ytp-play-button')) return; const p = yp(); p ? p.pauseVideo() : cur && cur.pause(); };
  const toggle = () => { if (cur && cur.paused) play(); else pause(); };
  const seek = (t) => { const p = yp(); if (p && typeof p.seekTo === 'function') p.seekTo(Math.max(0, t), true); else if (cur) cur.currentTime = Math.max(0, t); };
  const toggleMute = () => { if (ytBtn('.ytp-mute-button')) return; const p = yp(); if (p && typeof p.isMuted === 'function') { p.isMuted() ? p.unMute() : p.mute(); } else if (cur) cur.muted = !cur.muted; };
  const fmt = (s) => { if (!isFinite(s)) return '0:00'; s = Math.floor(s); const h = Math.floor(s / 3600), m = Math.floor(s / 60) % 60, x = String(s % 60).padStart(2, '0'); return h ? `${h}:${String(m).padStart(2, '0')}:${x}` : `${m}:${x}`; };

  function build() {
    if (!document.getElementById('surf-fpip-style')) {
      const st = document.createElement('style'); st.id = 'surf-fpip-style'; st.textContent = css; document.documentElement.append(st);
    }
    host = document.createElement('div');
    host.style.cssText = 'position:fixed;inset:0;z-index:2147483647;pointer-events:none;';
    root = host.attachShadow({ mode: 'closed' });
    const style = document.createElement('style');
    style.textContent = `
:host { all: initial; }
.drag { position: absolute; inset: 0; pointer-events: auto; cursor: default; }
.edge { position: absolute; width: 16px; height: 16px; pointer-events: auto; z-index: 3; }
.nw { left: 0; top: 0; cursor: nwse-resize; } .ne { right: 0; top: 0; cursor: nesw-resize; }
.sw { left: 0; bottom: 0; cursor: nesw-resize; } .se { right: 0; bottom: 0; cursor: nwse-resize; }
.bar { position: absolute; left: 10px; right: 10px; bottom: 10px; height: 46px; box-sizing: border-box; padding: 0 8px;
  display: flex; align-items: center; gap: 4px; pointer-events: auto; z-index: 2;
  font: 500 12px/1 "Inter", "Segoe UI", system-ui, sans-serif; color: #1c2333;
  background: linear-gradient(180deg, rgba(255,255,255,.62), rgba(236,243,255,.48));
  -webkit-backdrop-filter: blur(18px) saturate(1.5); backdrop-filter: blur(18px) saturate(1.5);
  border: 1px solid rgba(255,255,255,.7); border-radius: 18px;
  box-shadow: 0 6px 24px rgba(10,20,50,.22), inset 0 1px 0 rgba(255,255,255,.6);
  opacity: 0; transform: translateY(6px); transition: opacity .18s ease, transform .18s ease; }
.bar.on { opacity: 1; transform: none; }
.top { position: absolute; top: 10px; right: 10px; display: flex; gap: 6px; pointer-events: auto; z-index: 2; opacity: 0; transition: opacity .18s ease; }
.top.on { opacity: 1; }
button { all: unset; width: 30px; height: 30px; display: grid; place-items: center; border-radius: 10px; cursor: pointer; color: inherit; flex: none; }
button:hover { background: rgba(28,35,51,.09); }
button svg { width: 20px; height: 20px; }
.top button { width: 30px; height: 30px; color: #1c2333; background: rgba(255,255,255,.6);
  -webkit-backdrop-filter: blur(14px); backdrop-filter: blur(14px); border: 1px solid rgba(255,255,255,.7); box-shadow: 0 3px 12px rgba(10,20,50,.18); }
.top button:hover { background: rgba(255,255,255,.85); }
.top button svg { width: 17px; height: 17px; }
.pp svg { width: 22px; height: 22px; }
.track { position: relative; flex: 1; height: 22px; cursor: pointer; margin: 0 6px; }
.rail { position: absolute; left: 0; right: 0; top: 9px; height: 4px; border-radius: 3px; background: rgba(28,35,51,.16); overflow: hidden; }
.buf { position: absolute; left: 0; top: 0; bottom: 0; background: rgba(28,35,51,.14); }
.fill { position: absolute; left: 0; top: 0; bottom: 0; background: #ffc700; border-radius: 3px; }
.knob { position: absolute; top: 5px; width: 12px; height: 12px; margin-left: -6px; border-radius: 50%; background: #ffc700;
  box-shadow: 0 0 0 2px rgba(255,255,255,.9), 0 2px 6px rgba(0,0,0,.25); transform: scale(0); transition: transform .12s ease; }
.track:hover .knob, .track.drag .knob { transform: scale(1); }
.time { flex: none; font-variant-numeric: tabular-nums; opacity: .8; margin-right: 2px; white-space: nowrap; }
.narrow .time { display: none; }
.note { position: absolute; left: 50%; top: 50%; transform: translate(-50%, -50%); display: none; flex-direction: column; align-items: center; gap: 10px;
  pointer-events: auto; z-index: 4; padding: 14px 16px; max-width: 80%; text-align: center; color: #1c2333;
  font: 500 13px/1.35 "Inter", "Segoe UI", system-ui, sans-serif;
  background: linear-gradient(180deg, rgba(255,255,255,.78), rgba(236,243,255,.66));
  -webkit-backdrop-filter: blur(18px) saturate(1.5); backdrop-filter: blur(18px) saturate(1.5);
  border: 1px solid rgba(255,255,255,.75); border-radius: 16px; box-shadow: 0 6px 24px rgba(10,20,50,.25); }
.note.on { display: flex; }
.note button { width: auto; height: auto; padding: 7px 14px; border-radius: 10px; background: #ffc700; color: #1c2333; font-weight: 600; }
.note button:hover { background: #ffd633; }
`;
    const edges = ['nw', 'ne', 'sw', 'se'].map((d) => { const e = el('div', 'edge ' + d); e.dataset.d = d; return e; });
    const top = el('div', 'top', [btn('b-tab', 'tab', 'Volver a la pestaña'), btn('b-close', 'close', 'Cerrar')]);
    const track = el('div', 'track', [el('div', 'rail', [el('div', 'buf'), el('div', 'fill')]), el('div', 'knob')]);
    const time = el('span', 'time'); time.textContent = '0:00 / 0:00';
    const bar = el('div', 'bar', [btn('b-back', 'back10', '−10 s'), btn('pp b-pp', 'pause', 'Reproducir / pausa'), btn('b-fwd', 'fwd10', '+10 s'), track, time, btn('b-vol', 'vol', 'Silenciar')]);
    // Aviso de YouTube abierto (cookies, «¿sigues ahí?», bloqueador…): con él abierto pausa el vídeo y aquí no se ve.
    const noteText = el('span'); noteText.textContent = 'YouTube te pide algo en la página';
    const noteBtn = el('button'); noteBtn.textContent = 'Volver a la pestaña';
    noteBtn.onclick = () => send('back');
    const note = el('div', 'note', [noteText, noteBtn]);
    root.append(style, el('div', 'drag'), ...edges, top, bar, note);
    document.documentElement.append(host);
    const $ = (s) => root.querySelector(s);
    const show = () => { bar.classList.add('on'); top.classList.add('on'); clearTimeout(hideT); hideT = setTimeout(() => { if (!seeking) { bar.classList.remove('on'); top.classList.remove('on'); } }, 2200); };
    root.addEventListener('mousemove', show, true);
    host.addEventListener('mouseleave', () => { if (!seeking) { bar.classList.remove('on'); top.classList.remove('on'); } });
    // Arrastrar el vídeo mueve la ventana; un clic suelto, pausa.
    const drag = $('.drag');
    let down = null;
    drag.addEventListener('mousedown', (e) => { if (e.button === 0) down = [e.screenX, e.screenY]; });
    drag.addEventListener('mousemove', (e) => { if (down && Math.hypot(e.screenX - down[0], e.screenY - down[1]) > 4) { down = null; send('drag'); } });
    drag.addEventListener('mouseup', () => { if (down && cur) toggle(); down = null; });
    drag.addEventListener('dblclick', () => send('back'));
    for (const el of root.querySelectorAll('.edge')) el.addEventListener('mousedown', (e) => { if (e.button === 0) { e.preventDefault(); send('size:' + el.dataset.d); } });
    $('.b-pp').onclick = toggle;
    $('.b-back').onclick = () => cur && seek(cur.currentTime - 10);
    $('.b-fwd').onclick = () => cur && seek(Math.min(cur.duration || 0, cur.currentTime + 10));
    $('.b-vol').onclick = toggleMute;
    $('.b-tab').onclick = () => send('back');
    $('.b-close').onclick = () => { pause(); send('close'); };
    const seekTo = (e) => { const r = track.getBoundingClientRect(); const f = Math.min(1, Math.max(0, (e.clientX - r.left) / r.width)); if (cur && isFinite(cur.duration)) seek(f * cur.duration); };
    track.addEventListener('mousedown', (e) => { seeking = true; track.classList.add('drag'); seekTo(e); });
    root.addEventListener('mousemove', (e) => { if (seeking) seekTo(e); });
    addEventListener('mouseup', () => { if (seeking) { seeking = false; track.classList.remove('drag'); show(); } }, true);
    const tick = () => {
      if (!root) return;
      const v = cur;
      if (v) {
        const d = v.duration, t = v.currentTime, f = isFinite(d) && d > 0 ? t / d : 0;
        $('.fill').style.width = (f * 100) + '%';
        $('.knob').style.left = (f * 100) + '%';
        try { const b = v.buffered; $('.buf').style.width = (b.length && isFinite(d) ? (b.end(b.length - 1) / d) * 100 : 0) + '%'; } catch (_) {}
        $('.time').textContent = fmt(t) + ' / ' + fmt(d);
        setIcon($('.b-pp'), v.paused ? 'play' : 'pause');
        setIcon($('.b-vol'), v.muted || v.volume === 0 ? 'mute' : 'vol');
      }
      bar.classList.toggle('narrow', innerWidth < 380);
      const blocked = [...document.querySelectorAll('tp-yt-paper-dialog, ytd-enforcement-message-view-model')].some((e) => e.getClientRects().length && getComputedStyle(e).display !== 'none' && getComputedStyle(e).visibility !== 'hidden');
      root.querySelector('.note').classList.toggle('on', blocked);
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    show();
  }

  // La app llama a esto al sacar la pestaña a la ventana flotante (true) y al devolverla (false).
  window.__surfFpipOn = (v) => {
    on = !!v;
    document.documentElement.classList.toggle('surf-fpip', on);
    if (on) {
      if (!cur) cur = document.querySelector('#movie_player video') || document.querySelector('video');
      if (!host) build();
    } else {
      cancelAnimationFrame(raf);
      if (host) host.remove();
      host = root = null;
      const v = cur; cur = null;
      if (v) v.dispatchEvent(new Event('leavepictureinpicture'));
    }
    dispatchEvent(new Event('resize'));
    return on;
  };
})();
