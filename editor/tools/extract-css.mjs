// Extrae del CSS ORIGINAL de Surf 0.5.18 (reference/app/out/renderer/assets) las reglas que afectan al
// editor de notas y las escribe, sin tocar las declaraciones, en src/surf.generated.css.
//
// Método (tipo PurgeCSS, con vocabulario explícito): la página del editor reproduce la cadena de ancestros
// de Surf con las mismas clases (body.custom > #app-contents > .sidebar-right > #sidebar-right >
// .text-resource-wrapper > .content > .notes-editor-wrapper > .editor-container > .editor >
// .editor-wrapper.prose… > div > .tiptap.ProseMirror). Se conserva cada selector cuyas clases, ids y
// etiquetas existen TODAS en ese DOM; así la cascada resultante es la misma que en Surf.
// También copia los presets de tema (spec/css/12-theme-presets.css) acotados a html[data-preset="…"].
//
// uso: node tools/extract-css.mjs      (solo hace falta si cambia reference/ o el vocabulario)
import fs from 'node:fs';
import path from 'node:path';
import postcss from 'postcss';

const HERE = import.meta.dirname;
const ASSETS = path.resolve(HERE, '../../reference/app/out/renderer/assets');
const PRESETS = path.resolve(HERE, '../../spec/css/12-theme-presets.css');
const OUT = path.resolve(HERE, '../src/surf.generated.css');

// Orden de carga de index.html de Surf (= orden de cascada).
const ORDER = [
  'index-4a017691.css', 'env-c2d90e2c.css', 'output-dfd9631e.css', 'index-47129009.css',
  'ImportStepDescription-891dd969.css', 'output-e1b2e7f2.css', 'MarkdownRenderer-bd923f35.css', 'index-6fc7535d.css',
];

// ---------- vocabulario del DOM del editor ----------
const CLASSES = new Set(`
custom dark app-contents antialiased sidebar-right
bg-white dark:bg-gray-900 text-gray-900 dark:text-gray-100 h-full w-full flex flex-col relative no-drag
text-resource-wrapper content notes-editor-wrapper editor-container editor editor-wrapper
select-text prose prose-lg prose-neutral dark:prose-invert prose-inline-code:bg-sky-200/80 prose-ul:list-disc
prose-ol:list-decimal cursor-text not-prose
svelte-uvrqaf svelte-1b2mnud
tiptap ProseMirror ProseMirror-focused ProseMirror-selectednode ProseMirror-trailingBreak ProseMirror-widget
ProseMirror-gapcursor ProseMirror-hideselection ProseMirror-separator
prosemirror-dropcursor-block prosemirror-dropcursor-inline
is-empty is-editor-empty active-line editor-spacer suggestion mention hashtag details is-open
tableWrapper selectedCell column-resize-handle resize-cursor
table-add-row-column-container table-add-button row column svelte-ogxpxt
drag-handle hide
bubble-menu-wrapper bubble-menu menu-section active divider link-menu input-wrapper loading svelte-aff0u2
slash-container slash-list slash-section slash-item slash-item-selected slash-item-content slash-item-icon
slash-item-title slash-item-tagline svelte-1jix2oh
note-chat-input floaty firstLine bottom
tiptap-thinking
`.split(/\s+/).filter(Boolean));
const CLASS_PREFIXES = ['hljs', 'language-', 'language_', 'function_', 'class_'];
const IDS = new Set(['app-contents', 'sidebar-right']);
const TAGS = new Set(`
html body div span p h1 h2 h3 h4 h5 h6 ul ol li a strong b em i u s strike del ins mark sub sup small kbd samp
code pre blockquote hr br img picture figure figcaption video audio table thead tbody tfoot tr td th col colgroup caption
input label button textarea select optgroup svg path details summary menu dl dt dd abbr
generation output prompt loading think citation resource surflet websearch
`.split(/\s+/).filter(Boolean));

// Selectores que NO se quieren aunque casen con el vocabulario (son de otras pantallas o los pinta la parte nativa).
const DROP_SELECTOR = [
  /^html$/,                       // html{height:100vh;width:100vw;overflow:hidden} y color-scheme: los fija host.css
];
// Declaraciones que se quitan de selectores concretos.
const DROP_DECL = [
  { sel: /^body$/, prop: /^background(-color)?$/ },   // el fondo de la página lo decide el tema (transparente en cristal)
];

const unescape = (s) => s.replace(/\\(.)/g, '$1');

/** Quita el contenido de :not(...) (una clase ausente dentro de :not no impide que el selector case). */
function stripNot(sel) {
  let out = '', i = 0;
  while (i < sel.length) {
    if (sel.startsWith(':not(', i)) {
      let d = 0, j = i + 4;
      for (; j < sel.length; j++) { if (sel[j] === '(') d++; else if (sel[j] === ')') { d--; if (d === 0) break; } }
      i = j + 1; continue;
    }
    out += sel[i++];
  }
  return out;
}

function selectorKnown(selRaw) {
  let sel = stripNot(selRaw);
  // fuera cadenas de atributos y pseudo-elementos
  sel = sel.replace(/\[[^\]]*\]/g, '[]');
  const classes = [...sel.matchAll(/\.((?:\\.|[\w-])+)/g)].map((m) => unescape(m[1]));
  for (const c of classes) {
    if (CLASSES.has(c)) continue;
    if (CLASS_PREFIXES.some((p) => c.startsWith(p))) continue;
    return false;
  }
  const ids = [...sel.matchAll(/#((?:\\.|[\w-])+)/g)].map((m) => unescape(m[1]));
  for (const id of ids) if (!IDS.has(id)) return false;
  // etiquetas: identificadores al principio o tras combinador / paréntesis / coma
  const noCls = sel.replace(/[.#](?:\\.|[\w-])+/g, '').replace(/::?[\w-]+/g, (m) => (/^:(where|is|has|not|matches)$/.test(m) ? m : ''));
  const tags = [...noCls.matchAll(/(?:^|[\s>+~(,])([a-zA-Z][\w-]*)/g)].map((m) => m[1].toLowerCase());
  for (const t of tags) {
    if (/^(where|is|has|not|matches|n|odd|even|of)$/.test(t)) continue;
    if (!TAGS.has(t)) return false;
  }
  return true;
}

function splitSelectors(selector) {
  const parts = []; let d = 0, cur = '';
  for (const ch of selector) {
    if (ch === '(' || ch === '[') d++; else if (ch === ')' || ch === ']') d--;
    if (ch === ',' && d === 0) { parts.push(cur.trim()); cur = ''; } else cur += ch;
  }
  if (cur.trim()) parts.push(cur.trim());
  return parts;
}

const stats = {};
const out = postcss.root();
const usedKeyframes = new Set();
const keyframes = new Map();
const fontFaces = [];

function processContainer(src, dst, file) {
  src.each((node) => {
    if (node.type === 'rule') {
      const kept = splitSelectors(node.selector).filter((s) => selectorKnown(s) && !DROP_SELECTOR.some((re) => re.test(s)));
      if (!kept.length) return;
      const clone = node.clone({ selector: kept.join(',') });
      clone.walkDecls((d) => {
        if (DROP_DECL.some((x) => kept.every((s) => x.sel.test(s)) && x.prop.test(d.prop))) d.remove();
        const m = /(?:^|[\s,])animation(?:-name)?$/.test(d.prop) || d.prop === 'animation' || d.prop === 'animation-name';
        if (m) for (const w of d.value.split(/[\s,]+/)) usedKeyframes.add(w);
      });
      if (!clone.nodes.length) return;
      dst.append(clone);
      stats[file] = (stats[file] || 0) + 1;
    } else if (node.type === 'atrule') {
      if (node.name === 'font-face') {
        const fam = node.nodes.find((d) => d.prop === 'font-family')?.value.replace(/["']/g, '');
        if (fam === 'Inter') fontFaces.push(node.clone());
        return;
      }
      if (/keyframes$/.test(node.name)) { keyframes.set(node.params, node.clone()); return; }
      // Las consultas por ancho de ventana hablan de la ventana ENTERA de Surf (nunca < 600 px); aquí el «viewport»
      // es solo el panel (577 px), así que «max-width» no debe aplicarse (p. ej. ocultaría el tirador de arrastre).
      if (node.name === 'media' && /\(\s*max-width\s*:/.test(node.params)) return;
      if (['media', 'supports', 'layer', 'container'].includes(node.name) && node.nodes) {
        const clone = node.clone({ nodes: [] });
        processContainer(node, clone, file);
        if (clone.nodes.length) dst.append(clone);
        return;
      }
      // @charset, @import, @property… : @property se conserva (Tailwind/Houdini no lo usan aquí)
    }
  });
}

for (const f of ORDER) {
  const root = postcss.parse(fs.readFileSync(path.join(ASSETS, f), 'utf8'), { from: f });
  out.append(postcss.comment({ text: ` ===== ${f} ===== ` }));
  processContainer(root, out, f);
}

// keyframes usados
for (const [name, node] of keyframes) if (usedKeyframes.has(name)) out.append(node);

// @font-face de Inter → fonts/ junto al CSS
const seenFF = new Set();
const ffRoot = postcss.root();
for (const ff of fontFaces) {
  const key = ff.toString();
  if (seenFF.has(key)) continue; seenFF.add(key);
  ff.walkDecls('src', (d) => {
    d.value = d.value.replace(/url\(\.\/Inter-VariableFont_opsz_wght-[0-9a-f]+\.ttf\)/, 'url(./fonts/Inter-Variable.ttf)')
      .replace(/url\(\.\/InterVariable-Italic-[0-9a-f]+\.ttf\)/, 'url(./fonts/Inter-Variable-Italic.ttf)');
  });
  ffRoot.append(ff);
}

// ---------- presets de tema ----------
const presetSrc = fs.readFileSync(PRESETS, 'utf8');
const presetOut = postcss.root();
const blocks = presetSrc.split(/\/\* =+ preset: (\w+) =+ \*\//);
// blocks = [cabecera, nombre1, css1, nombre2, css2, …]
const PRESET_VOCAB_EXTRA = /\.note-chat-input|\.chat-title|left-sidebar|window-bar|browser-window|\.context-controls/;
for (let i = 1; i < blocks.length; i += 2) {
  const name = blocks[i];
  const root = postcss.parse(blocks[i + 1], { from: 'preset-' + name });
  presetOut.append(postcss.comment({ text: ` ===== preset ${name} (spec/css/12-theme-presets.css) ===== ` }));
  root.walkRules((rule) => {
    const kept = splitSelectors(rule.selector).filter((s) => !PRESET_VOCAB_EXTRA.test(s) && selectorKnown(s));
    if (!kept.length) return;
    const clone = rule.clone({
      selector: kept.map((s) => {
        if (/^html\b/.test(s)) return s.replace(/^html/, `html[data-preset="${name}"]`);
        return `html[data-preset="${name}"] ${s}`;
      }).join(','),
    });
    clone.walkDecls((d) => {
      // El velo, el desenfoque y el fondo de escritorio los pinta la parte nativa detrás del webview.
      const isPanel = kept.every((s) => /^(#app-contents|\.sidebar-right|html, body|html|body)$/.test(s));
      if (isPanel && /^(background|background-color|backdrop-filter|-webkit-backdrop-filter|box-shadow)$/.test(d.prop)) d.remove();
    });
    if (clone.nodes.length) { presetOut.append(clone); stats['preset-' + name] = (stats['preset-' + name] || 0) + 1; }
  });
}

const banner = `/* GENERADO por tools/extract-css.mjs — NO EDITAR A MANO.
 * Reglas copiadas tal cual del CSS original de Surf 0.5.18 (solo se filtran selectores; las declaraciones no se tocan)
 * + presets de tema de spec/css/12-theme-presets.css acotados a html[data-preset]. */\n`;
const css = banner + ffRoot.toString() + '\n' + out.toString() + '\n' + presetOut.toString() + '\n';
fs.writeFileSync(OUT, css);
console.log('reglas conservadas por archivo:', stats);
console.log('keyframes:', [...keyframes.keys()].filter((k) => usedKeyframes.has(k)).join(', ') || '—');
console.log('→', OUT, (css.length / 1024).toFixed(1) + ' KB');
