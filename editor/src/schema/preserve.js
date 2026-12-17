// Mecanismo genérico de CONSERVACIÓN: lo que el esquema no conoce no se pierde al cargar y volver a guardar.
//
// ProseMirror descarta sin avisar los elementos y atributos que su esquema no declara. Para que una nota
// pase por el editor sin perder nada:
//
//  1. prepareForLoad(body) recorre el HTML de la nota ANTES de dárselo a ProseMirror:
//       · en cada elemento conocido guarda en `data-surf-x` los atributos que su nodo no gestiona y el orden
//         original de todos los atributos → atributo global `xattrs` (nodos y marcas);
//       · cada elemento desconocido se sustituye por un «portador» que el esquema sí conoce:
//           surf-keep-inline     → marca  keepInline     (envuelve texto: <mark>, <span style>, <sub>…)
//           surf-keep-block      → nodo   keepBlock      (contenedor de bloques: <div>, <section>, <figure>…)
//           surf-keep-textblock  → nodo   keepTextblock  (bloque de texto: <h4>…<h6>, <div>texto</div>…)
//           surf-keep-raw[-inline] → nodo átomo keepRaw / keepRawInline (HTML opaco: <iframe>, <svg>, <video>…)
//  2. La vista pinta esos nodos de forma SEGURA (sin manejadores on*, sin javascript:, HTML opaco como ficha).
//  3. createExactSerializer() genera el HTML de guardado con la etiqueta, los atributos y el orden originales.
//
// Solo se aplica al cargar una nota (setContent). Pegar e insertar HTML se comportan como en Surf: lo
// desconocido se descarta.
import { Extension, Mark, Node } from '@tiptap/core';
import { DOMSerializer } from '@tiptap/pm/model';

export const X_ATTR = 'data-surf-x';
export const CARRIER = {
  inline: 'surf-keep-inline',
  block: 'surf-keep-block',
  textblock: 'surf-keep-textblock',
  raw: 'surf-keep-raw',
  rawInline: 'surf-keep-raw-inline',
};

const UUID = 'data-uuid';
const TASK_ITEM = 'li[data-type="taskItem"]';

/**
 * Elementos que el esquema entiende. `handled` = atributos del DOM que gestiona el propio nodo o marca (todo lo
 * demás va a `xattrs`). `inline`: sus hijos son contenido en línea. `atom`: no se entra en él.
 * `struct`: elemento sin nodo propio (sus atributos no se pueden conservar). El primero que casa gana.
 */
export const KNOWN = [
  { sel: 'p', handled: [UUID], inline: true },
  { sel: 'h1,h2,h3', handled: [UUID], inline: true },
  { sel: 'ul[data-type="taskList"]', handled: ['data-type', UUID] },
  { sel: TASK_ITEM, handled: ['data-type', 'data-checked', UUID], taskItem: true },
  { sel: 'ul', handled: [UUID] },
  { sel: 'ol', handled: ['start', 'type', UUID] },
  { sel: 'li', handled: [UUID] },
  { sel: 'blockquote', handled: [UUID] },
  { sel: 'pre', handled: [UUID], atom: true },
  { sel: 'hr', handled: [], atom: true },
  { sel: 'br', handled: [], atom: true },
  { sel: 'table', handled: [UUID, 'style'] },
  { sel: 'colgroup,col', struct: true, atom: true },
  { sel: 'tbody,thead,tfoot', struct: true },
  { sel: 'tr', handled: [] },
  { sel: 'th,td', handled: ['colspan', 'rowspan', 'colwidth'] },
  { sel: 'img[src]', handled: ['src', 'alt', 'title', UUID], atom: true },
  // strict: target/rel los añade tiptap por defecto; si el enlace original no los traía, no se inventan al guardar.
  { sel: 'a[href]', handled: ['href', 'target', 'rel', 'class', UUID], strict: ['target', 'rel'], inline: true, test: (el, ctx) => ctx.isAllowedUri(el.getAttribute('href')) },
  { sel: 'strong,b,em,i,s,del,strike,u,code', handled: [], inline: true },
  { sel: 'generation', handled: ['data-id', 'data-status'] },
  { sel: 'output', handled: [UUID, 'data-id', 'data-tooltip-target', 'data-prompt'] },
  { sel: 'prompt', handled: ['data-id'], inline: true },
  { sel: 'loading', handled: ['data-text'], atom: true },
  { sel: 'think', handled: ['expanded'] },
  { sel: 'citation', handled: ['data-id', 'data-info', 'id', 'info'], atom: true },
  { sel: 'resource', handled: ['id', 'data-type', 'data-expanded', UUID], atom: true },
  { sel: 'surflet', handled: ['data-resource-id', 'data-prompt', 'data-done', 'data-name', UUID], atom: true },
  { sel: 'websearch', handled: ['data-query', 'data-results', 'data-done', 'data-name', 'data-limit'], atom: true },
  { sel: 'button', handled: ['text', 'data-icon', 'data-action'], atom: true },
  { sel: 'span[data-type="mention"]', handled: ['data-type', 'class', 'data-id', 'data-label', 'data-mention-type', 'data-icon'], atom: true },
  { sel: 'details', handled: ['open', 'class', UUID] },
  { sel: 'summary', handled: [], inline: true },
  { sel: 'div[data-type="detailsContent"]', handled: ['data-type'] },
  { sel: 'div[data-type="default-browser-prompt"],div[data-type="open-stuff-prompt"]', handled: ['data-type'], atom: true },
];

/** HTML que nunca se pinta en vivo: se guarda tal cual y se enseña como una ficha inerte. */
export const RAW_TAGS = new Set(
  ('script style link meta base title head iframe frame frameset object embed applet video audio source track canvas ' +
    'svg math form select textarea input template noscript dialog map area picture slot portal fencedframe').split(' '),
);
/** Elementos desconocidos que son de nivel de línea aunque aparezcan entre bloques. */
const INLINE_TAGS = new Set(
  ('span mark sub sup small abbr cite q kbd samp var dfn time data font big tt ins bdi bdo label ruby rt rp wbr nobr ' +
    'acronym a b i u s em strong code del strike').split(' '),
);
const BLOCK_SELECTOR =
  'p,h1,h2,h3,h4,h5,h6,ul,ol,li,dl,dt,dd,blockquote,pre,hr,table,div,section,article,aside,header,footer,nav,main,' +
  'figure,figcaption,address,fieldset,details,center,generation,output,prompt,loading,think,resource,surflet,websearch,' +
  Object.values(CARRIER).filter((t) => !/inline/.test(t)).join(',');

const SAFE_NAME = /^[A-Za-z][\w:.-]*$/;
const isHandlerAttr = (n) => /^on/i.test(n);
const isScriptUrl = (v) => /^[\u0000- ]*(javascript|vbscript|data:text\/html)/i.test(String(v));
const URL_ATTRS = new Set(['href', 'src', 'action', 'formaction', 'xlink:href', 'srcdoc', 'data', 'poster', 'background']);

function attrPairs(el) {
  return Array.from(el.attributes, (a) => [a.name, a.value]);
}

function stash(el, known) {
  const pairs = attrPairs(el);
  if (!pairs.length) return;
  const extras = pairs.filter(([n]) => !known.handled.includes(n));
  const data = { a: extras, o: pairs.map(([n]) => n) };
  if (known.strict) {
    const missing = known.strict.filter((n) => !el.hasAttribute(n));
    if (missing.length) data.x = missing;
  }
  // El orden solo hace falta si hay extras, más de un atributo o atributos por defecto que no deben aparecer.
  if (!extras.length && pairs.length < 2 && !data.x) return;
  for (const [n] of extras) el.removeAttribute(n);
  el.setAttribute(X_ATTR, JSON.stringify(data));
}

function toCarrier(el, carrierTag) {
  const doc = el.ownerDocument;
  const c = doc.createElement(carrierTag);
  c.setAttribute('data-tag', el.localName);
  c.setAttribute('data-attrs', JSON.stringify(attrPairs(el)));
  if (carrierTag === CARRIER.raw || carrierTag === CARRIER.rawInline) {
    c.setAttribute('data-html', el.outerHTML);
  } else {
    while (el.firstChild) c.appendChild(el.firstChild);
  }
  el.replaceWith(c);
  return c;
}

/**
 * Prepara el HTML de una nota para que ProseMirror lo cargue sin perder nada. Modifica `root` in situ.
 * @param {Element} root  <body> de un documento inerte con el HTML de la nota
 * @param {{isAllowedUri:(href:string)=>boolean}} ctx
 */
export function prepareForLoad(root, ctx) {
  walk(root, false, ctx);
}

function walk(parent, inlineCtx, ctx) {
  for (const el of Array.from(parent.children)) {
    const known = KNOWN.find((k) => el.matches(k.sel) && (!k.test || k.test(el, ctx)));
    if (known) {
      if (!known.struct) stash(el, known);
      if (known.atom) continue;
      if (known.taskItem) {
        // <li data-type="taskItem"><label><input type="checkbox"><span></span></label><div>bloques</div></li>
        for (const child of Array.from(el.children)) {
          if (child.localName === 'div') walk(child, false, ctx);
          else if (child.localName !== 'label') walk(wrapSelf(child), false, ctx);
        }
        continue;
      }
      walk(el, !!known.inline, ctx);
      continue;
    }
    const tag = el.localName;
    const inlineLevel = inlineCtx || INLINE_TAGS.has(tag);
    if (RAW_TAGS.has(tag) || !el.childNodes.length) {
      toCarrier(el, inlineLevel ? CARRIER.rawInline : CARRIER.raw);
    } else if (inlineLevel) {
      walk(toCarrier(el, CARRIER.inline), true, ctx);
    } else if (el.querySelector(BLOCK_SELECTOR)) {
      walk(toCarrier(el, CARRIER.block), false, ctx);
    } else {
      walk(toCarrier(el, CARRIER.textblock), true, ctx);
    }
  }
}
// Devuelve un contenedor temporal con solo ese hijo, para reutilizar walk() sobre un elemento suelto.
function wrapSelf(el) {
  return { children: [el] };
}

// ---------- lectura de los portadores ----------
function parseJSON(raw, fallback) {
  try {
    const v = JSON.parse(raw);
    return v ?? fallback;
  } catch {
    return fallback;
  }
}
const readPairs = (el) => {
  const v = parseJSON(el.getAttribute('data-attrs') || '[]', []);
  return Array.isArray(v) ? v.filter((p) => Array.isArray(p) && typeof p[0] === 'string') : [];
};
const safeTag = (tag, fallback) => (SAFE_NAME.test(tag || '') && !RAW_TAGS.has(String(tag).toLowerCase()) ? tag : fallback);
/** Atributos que se pueden pintar en vivo: sin manejadores ni URL ejecutables. */
function safeAttrs(pairs) {
  const out = {};
  for (const [n, v] of pairs || []) {
    if (!SAFE_NAME.test(n) || isHandlerAttr(n)) continue;
    if (URL_ATTRS.has(n.toLowerCase()) && isScriptUrl(v)) continue;
    out[n] = v;
  }
  return out;
}
/** Todos los atributos, tal como estaban (solo para el HTML de guardado, que se crea en un documento inerte). */
function exactAttrs(pairs) {
  const out = {};
  for (const [n, v] of pairs || []) if (/^[^\s"'<>/=]+$/.test(n)) out[n] = v;
  return out;
}

const keepAttrs = {
  tag: { default: 'span', parseHTML: (el) => el.getAttribute('data-tag') || 'span', rendered: false },
  attrs: { default: [], parseHTML: readPairs, rendered: false },
};

export const KeepInline = Mark.create({
  name: 'keepInline',
  priority: 1100, // por fuera del resto de marcas
  excludes: '',
  inclusive: false,
  addAttributes: () => keepAttrs,
  parseHTML: () => [{ tag: CARRIER.inline }],
  renderHTML({ mark }) {
    return [safeTag(mark.attrs.tag, 'span'), safeAttrs(mark.attrs.attrs), 0];
  },
});

export const KeepBlock = Node.create({
  name: 'keepBlock',
  group: 'block',
  content: 'block*',
  defining: true,
  addAttributes: () => ({ ...keepAttrs, tag: { ...keepAttrs.tag, default: 'div', parseHTML: (el) => el.getAttribute('data-tag') || 'div' } }),
  parseHTML: () => [{ tag: CARRIER.block }],
  renderHTML({ node }) {
    return [safeTag(node.attrs.tag, 'div'), safeAttrs(node.attrs.attrs), 0];
  },
});

export const KeepTextblock = Node.create({
  name: 'keepTextblock',
  group: 'block',
  content: 'inline*',
  defining: true,
  addAttributes: () => ({ ...keepAttrs, tag: { ...keepAttrs.tag, default: 'div', parseHTML: (el) => el.getAttribute('data-tag') || 'div' } }),
  parseHTML: () => [{ tag: CARRIER.textblock }],
  renderHTML({ node }) {
    return [safeTag(node.attrs.tag, 'div'), safeAttrs(node.attrs.attrs), 0];
  },
});

const rawNode = (name, carrier, inline) =>
  Node.create({
    name,
    group: inline ? 'inline' : 'block',
    inline,
    atom: true,
    selectable: true,
    draggable: !inline,
    addAttributes: () => ({
      tag: { default: '', parseHTML: (el) => el.getAttribute('data-tag') || '', rendered: false },
      html: { default: '', parseHTML: (el) => el.getAttribute('data-html') || '', rendered: false },
    }),
    parseHTML: () => [{ tag: carrier }],
    // Vista y portapapeles: ficha inerte. El HTML original solo sale por el serializador exacto.
    renderHTML({ node }) {
      return [inline ? 'span' : 'div', { class: 'surf-keep-raw', 'data-kept-tag': String(node.attrs.tag), contenteditable: 'false' }, `‹${node.attrs.tag}›`];
    },
  });
export const KeepRaw = rawNode('keepRaw', CARRIER.raw, false);
export const KeepRawInline = rawNode('keepRawInline', CARRIER.rawInline, true);

/** Atributo global `xattrs` = { a: [[nombre, valor]…] extras, o: [nombres en el orden original] }. */
export const ExtraAttributes = Extension.create({
  name: 'extraAttributes',
  priority: 9000, // después de uniqueID (10000): data-uuid sigue saliendo el primero, como en Surf
  addGlobalAttributes() {
    const skip = new Set(['doc', 'text', 'keepInline', 'keepBlock', 'keepTextblock', 'keepRaw', 'keepRawInline']);
    const types = this.extensions.map((e) => e.name).filter((n) => !skip.has(n));
    return [
      {
        types,
        attributes: {
          xattrs: {
            default: null,
            keepOnSplit: false,
            parseHTML: (el) => {
              const raw = el.getAttribute(X_ATTR);
              if (!raw) return null;
              const v = parseJSON(raw, null);
              if (!v || !Array.isArray(v.a) || !Array.isArray(v.o)) return null;
              const out = { a: v.a.filter((p) => Array.isArray(p) && typeof p[0] === 'string'), o: v.o.filter((n) => typeof n === 'string') };
              if (Array.isArray(v.x)) out.x = v.x.filter((n) => typeof n === 'string');
              return out;
            },
            renderHTML: (attrs) => (attrs.xattrs ? safeAttrs(attrs.xattrs.a) : {}),
          },
        },
      },
    ];
  },
});

export const preserveExtensions = [ExtraAttributes, KeepInline, KeepBlock, KeepTextblock, KeepRaw, KeepRawInline];

// ---------- serializador exacto (HTML de guardado) ----------
let inert = null;
function inertDocument() {
  if (!inert) inert = document.implementation.createHTMLDocument('');
  return inert;
}
function rawToDom(html) {
  const tpl = inertDocument().createElement('template');
  tpl.innerHTML = html;
  return tpl.content.firstChild || inertDocument().createTextNode('');
}
const isAttrs = (x) => x && typeof x === 'object' && !Array.isArray(x) && x.nodeType == null;

/** Añade al resultado de toDOM los atributos guardados y restaura su orden original. */
function exactSpec(spec, x) {
  if (!x || !Array.isArray(spec)) return spec;
  const has = isAttrs(spec[1]);
  const current = has ? spec[1] : {};
  const rest = spec.slice(has ? 2 : 1);
  const all = { ...current };
  for (const n of x.x || []) delete all[n];
  for (const [n, v] of x.a) if (/^[^\s"'<>/=]+$/.test(n) && all[n] == null) all[n] = v;
  const ordered = {};
  for (const n of x.o) if (all[n] != null) ordered[n] = all[n];
  for (const n of Object.keys(all)) if (!(n in ordered)) ordered[n] = all[n];
  return [spec[0], ordered, ...rest];
}

// prosemirror-model aplica `style` con dom.style.cssText, y el navegador lo reescribe («min-width: 25px» →
// «min-width: 25px;»). Surf guardaba el valor literal, así que el estilo viaja en un atributo provisional y se
// repone tal cual al final, en su sitio.
const STYLE_TMP = 'data-surf-style';
function literalStyles(spec) {
  if (!Array.isArray(spec)) return spec;
  const out = [spec[0]];
  for (let i = 1; i < spec.length; i++) {
    const part = spec[i];
    if (i === 1 && isAttrs(part)) {
      if (part.style == null) out.push(part);
      else {
        const attrs = {};
        for (const [k, v] of Object.entries(part)) attrs[k === 'style' ? STYLE_TMP : k] = v;
        out.push(attrs);
      }
    } else out.push(Array.isArray(part) ? literalStyles(part) : part);
  }
  return out;
}
function restoreStyles(container) {
  container.querySelectorAll(`[${STYLE_TMP}]`).forEach((el) => {
    const pairs = Array.from(el.attributes, (a) => [a.name === STYLE_TMP ? 'style' : a.name, a.value]);
    for (const a of Array.from(el.attributes)) el.removeAttribute(a.name);
    for (const [n, v] of pairs) el.setAttribute(n, v);
  });
}

/**
 * Serializador para guardar: igual que el de ProseMirror (= editor.getHTML() de Surf) pero con los
 * elementos conservados en su forma original, todos los atributos extra y el orden original de atributos.
 */
export function createExactSerializer(schema) {
  const nodes = { ...DOMSerializer.nodesFromSchema(schema) };
  const marks = { ...DOMSerializer.marksFromSchema(schema) };
  const tagOr = (tag, fallback) => (SAFE_NAME.test(tag || '') ? tag : fallback);
  for (const name of Object.keys(nodes)) {
    const base = nodes[name];
    if (name === 'text') continue;
    if (name === 'keepRaw' || name === 'keepRawInline') nodes[name] = (node) => rawToDom(node.attrs.html);
    else if (name === 'keepBlock' || name === 'keepTextblock') nodes[name] = (node) => literalStyles([tagOr(node.attrs.tag, 'div'), exactAttrs(node.attrs.attrs), 0]);
    else nodes[name] = (node) => literalStyles(exactSpec(base(node), node.attrs.xattrs));
  }
  for (const name of Object.keys(marks)) {
    const base = marks[name];
    if (name === 'keepInline') marks[name] = (mark) => literalStyles([tagOr(mark.attrs.tag, 'span'), exactAttrs(mark.attrs.attrs), 0]);
    else marks[name] = (mark, inline) => literalStyles(exactSpec(base(mark, inline), mark.attrs.xattrs));
  }
  return new DOMSerializer(nodes, marks);
}

/** HTML de guardado de un documento (mismo procedimiento que editor.getHTML(): innerHTML de un <div> inerte). */
export function serializeDoc(doc, serializer) {
  const target = document.implementation.createHTMLDocument('');
  const container = target.createElement('div');
  serializer.serializeFragment(doc.content, { document: target }, container);
  restoreStyles(container);
  return container;
}

/** Quita de un HTML pegado cualquier portador o atributo interno (no deben poder inyectarse desde fuera). */
export function stripCarriers(html) {
  if (!/surf-keep-|data-surf-x/i.test(html)) return html;
  return html
    .replace(/<\/?surf-keep-[a-z-]*[^>]*>/gi, '')
    .replace(/\sdata-surf-x\s*=\s*("[^"]*"|'[^']*'|[^\s>]+)/gi, '');
}
