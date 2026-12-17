// Puente con el anfitrión nativo (window.surfEditor + mensajes JSON) y estado de la página.
import './surf.generated.css';
import './host.css';
import { createSurfEditor } from './editor.js';
import { setLocale, getLocale, setStrings, t } from './i18n.js';
import { linkActionOf } from './plugins.js';
import { DOMParser as PMDOMParser } from '@tiptap/pm/model';

const SURF_RESOURCE = 'surf://resource/';
const CHANGE_DEBOUNCE_MS = 400;
const PRESETS = ['default', 'glass', 'glass1', 'oled', 'nothing', 'contrast'];

/** Teclas de la aplicación que el editor no consume: se avisan al anfitrión con {type:"key"}. */
const DEFAULT_FORWARD_KEYS = [
  'ctrl+e', 'ctrl+t', 'ctrl+l', 'ctrl+w', 'ctrl+o', 'ctrl+shift+b', 'ctrl+tab', 'ctrl+shift+tab',
  // aceleradores del navegador que no deben actuar dentro del panel (recargar perdería el estado)
  'ctrl+r', 'ctrl+shift+r', 'f5', 'ctrl+p', 'ctrl+s', 'ctrl+f', 'ctrl+g', 'ctrl+n', 'ctrl+h', 'ctrl+j', 'ctrl+d',
];

// ---------- envío al anfitrión ----------
// Con ?bridge=frame (página incrustada en un <iframe>, p. ej. test/harness.html) los eventos van además a la
// ventana madre por postMessage y esta puede llamar a la API con {call, args, id}. Sin ese parámetro no existe.
const FRAME_BRIDGE = window.parent !== window && new URLSearchParams(location.search).get('bridge') === 'frame';
function post(message) {
  const json = JSON.stringify(message);
  if (FRAME_BRIDGE) return window.parent.postMessage(json, '*');
  try {
    if (window.ipc && typeof window.ipc.postMessage === 'function') return window.ipc.postMessage(json);
    if (window.chrome?.webview && typeof window.chrome.webview.postMessage === 'function') return window.chrome.webview.postMessage(json);
  } catch (err) {
    console.error('surfEditor: no se pudo enviar', err);
  }
  return console.log(json);
}

// ---------- estado ----------
const state = {
  noteId: null,
  lastHtml: null, // último HTML conocido por el anfitrión (cargado o avisado)
  changeTimer: null,
  dirty: false,
  resourceBase: '',
  writeMode: false, // «o[14]» de Surf: Esc pasa de «pregunta a Surf» a «escribe una nota»
  firstLine: true,
  lastLineVisible: true,
  ai: false,
  forwardKeys: new Set(DEFAULT_FORWARD_KEYS),
  lastHeight: -1,
  lastAnchor: '',
  theme: 'default-light',
};

const $ = (sel) => document.querySelector(sel);
const editorEl = $('.editor');
const wrapperEl = $('.editor-wrapper');
const mountEl = $('#surf-editor-mount');
const markerEl = $('.note-chat-input');

const cssString = (s) => `'${String(s).replace(/\\/g, '\\\\').replace(/'/g, "\\'")}'`;
function applyPlaceholders() {
  // Surf las pasa como variables CSS en .editor (content: var(--data-placeholder)).
  editorEl.style.setProperty('--data-placeholder', cssString(host.placeholder()));
  editorEl.style.setProperty('--data-placeholder-new-line', cssString(t('Write or type / for commands…')));
  document.documentElement.setAttribute('data-locale', getLocale());
  document.documentElement.lang = getLocale();
}

const host = {
  placeholder: () => t(state.writeMode ? 'Start writing a note…' : 'Ask Surf or start writing a note (esc) …'),
  resourceBase: () => state.resourceBase,
  resolveSrc: (src) => (state.resourceBase && src.startsWith(SURF_RESOURCE) ? state.resourceBase + src.slice(SURF_RESOURCE.length) : src),
  aiEnabled: () => state.ai,
  // = prop «autocomplete» de Surf: desactivada en la primera línea cuando ya se pulsó Esc.
  askEnabled: () => state.ai && !(state.firstLine && state.writeMode),
  isFirstLine: () => state.firstLine,
  onFirstLine: (v) => {
    state.firstLine = v;
    scheduleAnchor();
  },
  onLastLineVisible: (v) => {
    state.lastLineVisible = v;
    scheduleAnchor();
  },
  onOpenLink: (data) => post({ type: 'open-link', ...data }),
  onNodeClick: (node, data) => post({ type: 'node-click', node, data }),
  onSlashCommand: (id) => {
    if (id === 'autocomplete') host.onAsk();
    else if (id === 'suggestions') host.onSuggestions();
    else post({ type: 'slash-command', id });
  },
  onAsk: () => {
    const { state: s } = api.editor;
    const { from, to, $from } = s.selection;
    const query = from === to ? $from.parent.textContent : s.doc.textBetween(from, to, '\n');
    if (!query.trim()) return;
    post({ type: 'ask', noteId: state.noteId, query, selection: from !== to, firstLine: state.firstLine });
  },
  onSuggestions: () => post({ type: 'suggestions', noteId: state.noteId }),
};

const api = createSurfEditor({ element: mountEl, host });
const { editor } = api;

// ---------- cambios ----------
function emitChange() {
  clearTimeout(state.changeTimer);
  state.changeTimer = null;
  if (!state.dirty) return;
  state.dirty = false;
  const html = api.toHTML();
  if (html === state.lastHtml) return;
  state.lastHtml = html;
  post({ type: 'change', noteId: state.noteId, html });
}
function scheduleChange() {
  state.dirty = true;
  clearTimeout(state.changeTimer);
  state.changeTimer = setTimeout(emitChange, CHANGE_DEBOUNCE_MS);
}

editor.on('update', scheduleChange);
editor.on('focus', () => post({ type: 'focus' }));
editor.on('blur', ({ event }) => {
  // El foco puede haber pasado a un menú propio (campo de enlace): no es un «blur» para el anfitrión.
  if (event?.relatedTarget && document.body.contains(event.relatedTarget)) return;
  emitChange();
  post({ type: 'blur' });
});
editor.on('selectionUpdate', scheduleAnchor);
editor.on('transaction', scheduleAnchor);
window.addEventListener('pagehide', emitChange);
window.addEventListener('beforeunload', emitChange);
document.addEventListener('visibilitychange', () => document.visibilityState === 'hidden' && emitChange());

// ---------- altura y ancla del campo de chat ----------
function reportHeight() {
  const px = Math.ceil(editor.view.dom.scrollHeight);
  if (px === state.lastHeight) return;
  state.lastHeight = px;
  post({ type: 'height', px });
}
let anchorFrame = 0;
function scheduleAnchor() {
  if (anchorFrame) return;
  const raf = window.requestAnimationFrame || ((fn) => setTimeout(fn, 16));
  anchorFrame = raf(() => {
    anchorFrame = 0;
    reportAnchor();
    reportHeight();
  });
}
/**
 * Dónde pondría Surf el campo de chat de la nota (CSS anchor positioning del original):
 *  · floaty + firstLine → bajo la línea activa (la propia línea hace de campo de pregunta, con su recuadro)
 *  · floaty             → en el hueco de 200 px tras la última línea
 *  · bottom             → pegado al borde inferior (el final de la nota no se ve entero)
 */
function reportAnchor() {
  const mode = state.lastLineVisible ? 'floaty' : 'bottom';
  const firstLine = state.firstLine;
  markerEl.className = `note-chat-input ${mode}${mode === 'floaty' && firstLine ? ' firstLine' : ''}`;
  const anchor = firstLine ? editor.view.dom.querySelector('.active-line') : editor.view.dom.querySelector('.editor-spacer');
  let rect = null;
  if (anchor && anchor.getBoundingClientRect) {
    const r = anchor.getBoundingClientRect();
    const rem = 14;
    rect = {
      top: Math.round(((firstLine ? r.bottom : r.top) + rem) * 10) / 10,
      left: Math.round((r.left - 0.6 * rem) * 10) / 10,
      width: Math.round((r.width + 1.2 * rem) * 10) / 10,
      lineTop: Math.round(r.top * 10) / 10,
      lineHeight: Math.round(r.height * 10) / 10,
    };
  }
  const msg = { type: 'chat-anchor', mode, firstLine, writeMode: state.writeMode, empty: editor.isEmpty, rect };
  const key = JSON.stringify(msg);
  if (key === state.lastAnchor) return;
  state.lastAnchor = key;
  post(msg);
}
if (typeof ResizeObserver !== 'undefined') {
  const ro = new ResizeObserver(scheduleAnchor);
  ro.observe(editor.view.dom);
  ro.observe(wrapperEl);
}
wrapperEl.addEventListener('scroll', scheduleAnchor, { passive: true });

// ---------- teclado ----------
function comboOf(e) {
  const key = e.key.length === 1 ? e.key.toLowerCase() : e.key.toLowerCase();
  const parts = [];
  if (e.ctrlKey || e.metaKey) parts.push('ctrl');
  if (e.altKey) parts.push('alt');
  if (e.shiftKey) parts.push('shift');
  parts.push(key === ' ' ? 'space' : key);
  return parts.join('+');
}
const menuOpen = () => editor.storage.slash?.open || (editor.storage.bubbleMenu?.view?.mode === 'link' && editor.storage.bubbleMenu?.open);

window.addEventListener(
  'keydown',
  (e) => {
    if (e.isComposing) return;
    if (['Control', 'Shift', 'Alt', 'Meta'].includes(e.key)) return;
    const combo = comboOf(e);
    if (state.forwardKeys.has(combo)) {
      e.preventDefault();
      e.stopPropagation();
      post({ type: 'key', key: combo });
      return;
    }
    if (e.key === 'Escape' && !e.ctrlKey && !e.altKey && !e.metaKey) {
      if (menuOpen()) return; // lo cierra el propio menú
      // Como Surf: Esc en la nota pasa a «modo escritura» (la primera línea deja de preguntar a la IA).
      if (!state.writeMode) {
        state.writeMode = true;
        refreshPlaceholder();
      }
      post({ type: 'key', key: 'escape' });
    }
  },
  true,
);
// Resto de la lógica de Surf sobre ese modo: Retroceso con la nota vacía vuelve a «pregunta», Intro lo quita.
window.addEventListener('keydown', (e) => {
  if (!editor.isEmpty) return;
  if (e.key === 'Backspace' && state.writeMode) {
    state.writeMode = false;
    refreshPlaceholder();
  } else if (e.key === 'Enter' && !state.writeMode) {
    state.writeMode = true;
    refreshPlaceholder();
  }
});
function refreshPlaceholder() {
  applyPlaceholders();
  // El marcador de posición es una decoración: se recalcula con una transacción vacía.
  editor.view.dispatch(editor.state.tr.setMeta('addToHistory', false).setMeta('surfLoad', true));
  scheduleAnchor();
}

// El webview no debe navegar ni abrir nada por su cuenta.
document.addEventListener('click', (e) => {
  const a = e.target?.closest?.('a[href]');
  if (!a || e.defaultPrevented) return;
  e.preventDefault();
  const url = a.getAttribute('href');
  if (/^[\u0000- ]*(javascript|vbscript|data):/i.test(url)) return;
  const action = linkActionOf(e);
  post({ type: 'open-link', url, newTab: true, background: action === 'new-tab', action, resourceId: null });
});
document.addEventListener('auxclick', (e) => e.target?.closest?.('a[href]') && e.preventDefault());
window.addEventListener('dragover', (e) => e.preventDefault());
window.addEventListener('drop', (e) => !editor.view.dom.contains(e.target) && e.preventDefault());
// Clic en la zona vacía del panel: el cursor va al final, como en Surf (.editor-wrapper.cursor-text).
wrapperEl.addEventListener('mousedown', (e) => {
  if (e.target !== wrapperEl && e.target !== mountEl) return;
  e.preventDefault();
  editor.commands.focus('end');
});

// ---------- temas ----------
/**
 * setTheme('default-light' | 'default-dark' | 'glass' | 'glass-dark' | 'glass1' | 'glass1-dark' | 'oled' | …)
 * Segundo argumento opcional: { dark?: boolean, vars?: { '--contrast-color': 'hsl(…)', '--base-color-hue': '222.6', … } }
 */
function setTheme(name, opts = {}) {
  const m = /^([a-z0-9]+?)(?:-(light|dark))?$/i.exec(String(name || 'default-light'));
  let preset = (m?.[1] || 'default').toLowerCase();
  if (!PRESETS.includes(preset)) preset = 'default';
  // oled y nothing son temas oscuros; el resto es claro salvo que se pida «-dark».
  let dark = m?.[2] ? m[2] === 'dark' : preset === 'oled' || preset === 'nothing';
  if (typeof opts.dark === 'boolean') dark = opts.dark;
  const root = document.documentElement;
  root.setAttribute('data-preset', preset);
  root.setAttribute('data-theme', `${preset}-${dark ? 'dark' : 'light'}`);
  for (const el of [root, document.body, $('#app-contents')]) el.classList.toggle('dark', dark);
  state.theme = `${preset}-${dark ? 'dark' : 'light'}`;
  if (opts.vars) setCssVars(opts.vars);
  return state.theme;
}
/** Variables que Surf calcula del fondo de escritorio (ColorService): --contrast-color, --base-color-hue… */
function setCssVars(vars) {
  for (const [k, v] of Object.entries(vars || {})) {
    const name = k.startsWith('--') ? k : `--${k}`;
    // En :root, como hace Surf: --mixed-bg y compañía se calculan allí a partir de --base-color.
    if (v == null || v === '') document.documentElement.style.removeProperty(name);
    else document.documentElement.style.setProperty(name, String(v));
  }
}

// ---------- API pública ----------
function setContent(html, opts = {}) {
  emitChange(); // lo pendiente de la nota anterior sale antes, con su noteId
  state.noteId = opts.noteId ?? null;
  state.writeMode = false;
  applyPlaceholders();
  api.load(html ?? '');
  state.lastHtml = api.toHTML();
  state.dirty = false;
  state.lastAnchor = '';
  if (!opts.keepScroll) wrapperEl.scrollTop = 0;
  scheduleAnchor();
  return true;
}

// ---------- respuestas de la IA dentro de la nota (como EditorAIGeneration de Surf, clase Hj) ----------
// <generation data-id data-status> con <prompt>? <output> <loading>?. El anfitrión crea el bloque, lo va
// actualizando con el HTML de la respuesta y lo cierra (completed) o lo deja como Surf tras un error (failed: sin
// output ni loading). Todas devuelven true si encontraron el bloque.
function findNode(type, id) {
  let found = null;
  editor.state.doc.descendants((node, pos) => {
    if (found) return false;
    if (node.type.name === type && node.attrs.id === id) {
      found = { node, pos };
      return false;
    }
    return true;
  });
  return found;
}
function findChild(id, type) {
  const gen = findNode('generation', id);
  if (!gen) return null;
  let found = null;
  gen.node.forEach((child, offset) => {
    if (!found && child.type.name === type) found = { node: child, pos: gen.pos + 1 + offset };
  });
  return found;
}
function scrollToGeneration(id) {
  const gen = findNode('generation', id);
  const el = gen && editor.view.nodeDOM(gen.pos);
  if (!el || !el.getBoundingClientRect) return;
  const top = el.getBoundingClientRect().top - wrapperEl.getBoundingClientRect().top;
  wrapperEl.scrollTo({ top: wrapperEl.scrollTop + top - 30, behavior: 'smooth' });
}
const generations = new Map(); // id → { autoScroll }

/** { id, prompt?, showPrompt?, loadingText?, autoScroll? } → inserta el bloque al final de la nota (Surf: focusEnd). */
function generationStart(opts = {}) {
  const id = String(opts.id || '');
  if (!id || findNode('generation', id)) return false;
  const { schema } = editor.state;
  const children = [];
  const prompt = String(opts.prompt ?? '');
  if (opts.showPrompt && prompt) children.push(schema.nodes.prompt.create({ id }, schema.text(prompt)));
  children.push(schema.nodes.output.create({ id }));
  children.push(schema.nodes.loading.create({ id, text: String(opts.loadingText ?? '') }));
  const gen = schema.nodes.generation.create({ id, status: 'initializing' }, children);
  // Al final, delante del párrafo vacío de cola (si lo hay): así queda «…</generation><p></p>», como en Surf.
  const doc = editor.state.doc;
  const last = doc.lastChild;
  const pos = last && last.type.name === 'paragraph' && last.content.size === 0 ? doc.content.size - last.nodeSize : doc.content.size;
  editor.view.dispatch(editor.state.tr.insert(pos, gen));
  generations.set(id, { autoScroll: !!opts.autoScroll });
  if (opts.autoScroll) setTimeout(() => scrollToGeneration(id), 200);
  return true;
}
/** (id, { status?, loadingText?, html? }): estado del bloque, texto del indicador y contenido de la respuesta. */
function generationUpdate(id, opts = {}) {
  id = String(id || '');
  const gen = findNode('generation', id);
  if (!gen) return false;
  let tr = editor.state.tr.setMeta('addToHistory', false);
  if (opts.status) tr.setNodeMarkup(gen.pos, undefined, { ...gen.node.attrs, status: String(opts.status) });
  if (opts.loadingText != null) {
    const l = findChild(id, 'loading');
    if (l) tr.setNodeMarkup(l.pos, undefined, { ...l.node.attrs, text: String(opts.loadingText) });
  }
  editor.view.dispatch(tr);
  if (opts.html != null) {
    const out = findChild(id, 'output');
    if (!out) return false;
    const { schema } = editor.state;
    // Documento inerte (DOMParser): nada de lo que traiga la respuesta se carga ni se ejecuta.
    const dom = new window.DOMParser().parseFromString(`<body>${String(opts.html)}</body>`, 'text/html').body;
    const node = PMDOMParser.fromSchema(schema).parse(dom, { topNode: schema.nodes.output.create({ ...out.node.attrs }) });
    tr = editor.state.tr.setMeta('addToHistory', false).replaceWith(out.pos, out.pos + out.node.nodeSize, node);
    editor.view.dispatch(tr);
    if (generations.get(id)?.autoScroll) scrollToGeneration(id);
  }
  return true;
}
/** (id, 'completed' | 'failed'): quita el indicador; si falló, también la respuesta a medias (Surf: D0). */
function generationEnd(id, status = 'completed') {
  id = String(id || '');
  const gen = findNode('generation', id);
  if (!gen) return false;
  const tr = editor.state.tr;
  tr.setNodeMarkup(gen.pos, undefined, { ...gen.node.attrs, status: String(status) });
  const doomed = ['loading'].concat(status === 'failed' ? ['output'] : []);
  const ranges = [];
  for (const type of doomed) {
    const c = findChild(id, type);
    if (c) ranges.push([c.pos, c.pos + c.node.nodeSize]);
  }
  ranges.sort((a, b) => b[0] - a[0]).forEach(([a, b]) => tr.delete(a, b));
  editor.view.dispatch(tr);
  generations.delete(id);
  return true;
}
/** Quita el bloque entero (respuesta fallida o parada sin nada que enseñar y sin pregunta a la vista). */
function generationRemove(id) {
  const gen = findNode('generation', String(id || ''));
  if (!gen) return false;
  editor.view.dispatch(editor.state.tr.delete(gen.pos, gen.pos + gen.node.nodeSize));
  generations.delete(String(id));
  return true;
}
/** HTML guardable del bloque (o null). */
function generationHTML(id) {
  const gen = findNode('generation', String(id || ''));
  if (!gen) return null;
  const doc = editor.state.schema.topNodeType.create(null, gen.node);
  return api.toHTML(doc);
}

window.surfEditor = {
  version: '1.0.0',
  /** Carga una nota (HTML tal cual se guardó). No emite «change». */
  setContent,
  /** HTML actual de la nota, listo para guardar. */
  getContent: () => api.toHTML(),
  setTheme,
  setCssVars,
  setEditable: (editable) => {
    editor.setEditable(!!editable, false);
    document.documentElement.classList.toggle('read-only', !editable);
  },
  focus: (position) => {
    editor.commands.focus(position ?? null);
    // tiptap enfoca en el siguiente fotograma; el anfitrión puede mandar teclas justo después.
    editor.view.focus();
  },
  blur: () => editor.commands.blur(),
  /** Inserta texto plano en el cursor (los saltos de línea crean párrafos). */
  insertText: (text) => {
    const lines = String(text ?? '').split(/\r?\n/);
    if (lines.length === 1) return editor.chain().insertContent({ type: 'text', text: lines[0] }).run();
    return editor.chain().insertContent(lines.map((line) => ({ type: 'paragraph', content: line ? [{ type: 'text', text: line }] : [] }))).run();
  },
  /** Inserta HTML en el cursor (o en {at:'end'} / {at: posición}). Lo desconocido se descarta, como en Surf. */
  insertHTML: (html, opts = {}) => {
    const at = opts.at === 'end' ? editor.state.doc.content.size : opts.at;
    return at == null ? editor.chain().insertContent(String(html ?? '')).run() : editor.chain().insertContentAt(at, String(html ?? '')).run();
  },
  /** Prefijo servido por el anfitrión para surf://resource/<id> (p. ej. "https://surf.resource/"). */
  setResourceBase: (prefix) => {
    state.resourceBase = String(prefix || '');
    editor.view.dom.querySelectorAll('img[data-surf-src]').forEach((img) => img.setAttribute('src', host.resolveSrc(img.dataset.surfSrc)));
  },
  scrollToTop: () => {
    wrapperEl.scrollTop = 0;
  },
  /** Envía ya el «change» pendiente (si lo hay). */
  flush: emitChange,
  isEmpty: () => editor.isEmpty,
  getText: () => editor.getText(),
  /** Propuesta de título: primer encabezado o primera línea con texto (Surf NO titula las notas solo). */
  getTitleSuggestion: () => {
    let title = '';
    editor.state.doc.descendants((node) => {
      if (title) return false;
      if (node.isTextblock && node.textContent.trim()) title = node.textContent.trim().slice(0, 120);
      return !title;
    });
    return title;
  },
  setLocale: (lang) => {
    setLocale(lang);
    refreshPlaceholder();
  },
  setStrings: (map) => {
    setStrings(map);
    refreshPlaceholder();
  },
  /** { ai: bool, forwardKeys: string[] } — ai activa «pregunta a Surf» (Intro en la primera línea, Ctrl+Intro, espacio). */
  setOptions: (opts = {}) => {
    if ('ai' in opts) state.ai = !!opts.ai;
    if (Array.isArray(opts.forwardKeys)) state.forwardKeys = new Set(opts.forwardKeys.map((k) => String(k).toLowerCase()));
  },
  generationStart,
  generationUpdate,
  generationEnd,
  generationRemove,
  generationHTML,
  /** Para pruebas y depuración. */
  _editor: editor,
  _api: api,
};

if (FRAME_BRIDGE) {
  window.addEventListener('message', (e) => {
    if (e.source !== window.parent) return;
    let msg;
    try {
      msg = typeof e.data === 'string' ? JSON.parse(e.data) : e.data;
    } catch {
      return;
    }
    const fn = msg && typeof msg.call === 'string' && !msg.call.startsWith('_') && window.surfEditor[msg.call];
    if (typeof fn !== 'function') return;
    let value, error;
    try {
      value = fn(...(Array.isArray(msg.args) ? msg.args : []));
    } catch (err) {
      error = String(err);
    }
    if (msg.id != null) window.parent.postMessage(JSON.stringify({ type: 'result', id: msg.id, value: value === undefined ? null : value, error }), '*');
  });
}

// ---------- arranque ----------
const params = new URLSearchParams(location.search);
if (params.get('lang')) setLocale(params.get('lang'));
setTheme(params.get('theme') || 'default-light');
applyPlaceholders();
api.load('');
state.lastHtml = api.toHTML();
scheduleAnchor();
post({ type: 'ready', version: window.surfEditor.version });
