// Compara la geometría y los estilos calculados del editor con el volcado del Surf real
// (reference/dumps/06c-note-typography.json: nota de prueba con todos los estilos, panel de 577 px).
// uso: node test/geometry.mjs [--shot archivo.png] [--verbose]
import fs from 'node:fs';
import path from 'node:path';
import { launch } from './lib/browser.mjs';

const here = import.meta.dirname;
const dumpFile = path.resolve(here, '../../reference/dumps/06c-note-typography.json');
const dist = path.resolve(here, '../../app/assets/editor/index.html');
const verbose = process.argv.includes('--verbose');
const shotIdx = process.argv.indexOf('--shot');

export async function runGeometry({ log = console.log } = {}) {
  if (!fs.existsSync(dumpFile)) {
    log('  (sin reference/dumps: comparación de geometría omitida)');
    return { skipped: true, failures: 0 };
  }
  const dump = JSON.parse(fs.readFileSync(dumpFile, 'utf8'));
  const find = (n) => {
    if ((n.c || '').includes('tiptap') && (n.c || '').includes('ProseMirror') && n.r[2] > 500) return n;
    for (const k of n.k || []) if (typeof k === 'object') { const f = find(k); if (f) return f; }
    return null;
  };
  const root = find(dump.tree);
  const wrapper = (function findWrap(n) { if ((n.c || '').includes('editor-wrapper') && n.r[2] > 500) return n; for (const k of n.k || []) if (typeof k === 'object') { const f = findWrap(k); if (f) return f; } return null; })(dump.tree);
  const [ox, oy] = [wrapper.r[0], wrapper.r[1]];
  const flat = [];
  const walk = (n, p) => {
    let i = 0;
    for (const k of n.k || []) {
      if (typeof k !== 'object' || !k.t) continue;
      const here = `${p}/${i++}`;
      flat.push({ path: here, tag: k.t, cls: k.c || '', rect: [k.r[0] - ox, k.r[1] - oy, k.r[2], k.r[3]], s: k.s || {} });
      walk(k, here);
    }
  };
  flat.push({ path: '', tag: root.t, cls: root.c, rect: [root.r[0] - ox, root.r[1] - oy, root.r[2], root.r[3]], s: root.s || {} });
  walk(root, '');

  const browser = await launch({ width: 577, height: 1346 });
  let failures = 0;
  try {
    const page = await browser.open(dist + '');
    await page.waitFor('!!window.surfEditor');
    const html = fs.readFileSync(path.join(here, 'fixtures/surf-typography.html'), 'utf8');
    await page.ev(`(async () => { surfEditor.setLocale('en'); surfEditor.setCssVars({'--contrast-color':'hsl(222.6, 92%, 15.173530550265209%)','--base-color-hue':'222.6','--base-color-saturation':'54.4'}); surfEditor.setContent(${JSON.stringify(html)}); await document.fonts.ready; surfEditor.focus('end'); await new Promise(r => setTimeout(r, 300)); })()`);
    const props = ['color', 'backgroundColor', 'fontSize', 'fontWeight', 'lineHeight', 'fontFamily', 'paddingTop', 'paddingLeft', 'marginTop', 'marginBottom', 'borderLeftWidth', 'borderRadius', 'fontStyle', 'textDecorationLine', 'display'];
    const mine = await page.ev(`(() => {
      const root = document.querySelector('.tiptap');
      const out = [];
      const rec = (el, p) => {
        const r = el.getBoundingClientRect(); const cs = getComputedStyle(el); const s = {};
        for (const k of ${JSON.stringify(props)}) s[k] = cs[k];
        out.push({ path: p, tag: el.localName, cls: el.className, rect: [r.x, r.y, r.width, r.height], s });
        let i = 0;
        for (const c of el.children) rec(c, p + '/' + (i++));
      };
      rec(root, '');
      return out;
    })()`);
    const byPath = new Map(mine.map((m) => [m.path, m]));
    let compared = 0, maxDelta = 0;
    const camel = (k) => k;
    for (const ref of flat) {
      const m = byPath.get(ref.path);
      if (!m) { failures++; log(`  FALTA ${ref.path} <${ref.tag}>`); continue; }
      if (m.tag !== ref.tag) { failures++; log(`  ETIQUETA ${ref.path}: ${m.tag} ≠ ${ref.tag}`); continue; }
      compared++;
      const d = ref.rect.map((v, i) => Math.abs(v - m.rect[i]));
      const worst = Math.max(...d);
      maxDelta = Math.max(maxDelta, worst);
      // tolerancia: 1 px (los volcados redondean a décimas y el texto mide según la fuente del sistema)
      const inlineText = ['strong', 'em', 'code', 'a', 'span', 'input', 'label'].includes(ref.tag);
      const tol = inlineText ? 2.5 : 1;
      if (worst > tol) { failures++; log(`  RECT ${ref.path} <${ref.tag}${ref.cls ? '.' + ref.cls.split(' ')[0] : ''}>: Surf [${ref.rect.map((x) => +x.toFixed(1))}] · editor [${m.rect.map((x) => +x.toFixed(1))}]`); }
      else if (verbose) log(`  ok ${ref.path} <${ref.tag}> Δ${worst.toFixed(2)}`);
      for (const [k, v] of Object.entries(ref.s)) {
        const key = camel(k);
        if (!(key in m.s)) continue;
        const norm = (x) => String(x).replace(/\s+/g, ' ').replace(/"/g, '').toLowerCase();
        let a = norm(v), b = norm(m.s[key]);
        if (key === 'fontFamily') { a = a.split(',')[0]; b = b.split(',')[0]; }
        if (/px$/.test(a) && /px$/.test(b) && Math.abs(parseFloat(a) - parseFloat(b)) < 0.06) continue;
        if (a !== b) { failures++; log(`  ESTILO ${ref.path} <${ref.tag}> ${key}: Surf «${v}» · editor «${m.s[key]}»`); }
      }
    }
    log(`  geometría: ${compared}/${flat.length} elementos comparados con el volcado de Surf · desviación máxima ${maxDelta.toFixed(2)} px · ${failures} diferencias`);
    if (shotIdx > 0) await page.screenshot(process.argv[shotIdx + 1]);
    const errs = page.logs.filter((l) => l.type === 'exception' || l.type === 'error');
    if (errs.length) { failures += errs.length; log('  errores de página:', errs.map((e) => e.text.slice(0, 200))); }
  } finally {
    await browser.close();
  }
  return { failures };
}

if (process.argv[1] && path.resolve(process.argv[1]) === path.resolve(here, 'geometry.mjs')) {
  const r = await runGeometry();
  process.exit(r.failures ? 1 : 0);
}
