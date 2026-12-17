// Pruebas automáticas del editor de notas, en el mismo motor que WebView2 (Edge/Chromium sin ventana).
//   npm test                     → todo
//   npm test -- --only puente    → solo los grupos cuyo nombre contenga «puente»
// Comprueba: ida y vuelta de los fixtures, edición sin pérdidas, puente window.surfEditor y sus eventos,
// temas, seguridad del mecanismo «preserve», reglas de escritura, menús, pegado y geometría contra el volcado de Surf.
import fs from 'node:fs';
import path from 'node:path';
import { launch, findBrowser } from './lib/browser.mjs';
import { runGeometry } from './geometry.mjs';

const here = import.meta.dirname;
const dist = path.resolve(here, '../../app/assets/editor/index.html');
const inpage = fs.readFileSync(path.join(here, 'lib/inpage.js'), 'utf8');
const fixtures = fs.readdirSync(path.join(here, 'fixtures')).filter((f) => f.endsWith('.html')).sort();
const onlyIdx = process.argv.indexOf('--only');
const only = onlyIdx > 0 ? process.argv[onlyIdx + 1] : null;

if (!fs.existsSync(dist)) {
  console.error('Falta la compilación: ejecuta antes `npm run build`.');
  process.exit(2);
}
if (!findBrowser()) {
  console.log('OMITIDO: no hay Edge/Chrome para las pruebas (define SURF_TEST_BROWSER con la ruta).');
  process.exit(0);
}

let passed = 0;
let failed = 0;
const failures = [];
const ok = (cond, name, detail = '') => {
  if (cond) {
    passed++;
    console.log(`  ok  ${name}`);
  } else {
    failed++;
    failures.push(name);
    console.log(`  FALLO  ${name}${detail ? ' → ' + detail : ''}`);
  }
};
const J = JSON.stringify;
const eq = (a, b, name) => ok(J(a) === J(b), name, `esperado ${J(b)}, obtenido ${J(a)}`.slice(0, 500));
const noIds = (html) => html.replace(/ data-uuid="[^"]*"/g, '');

const browser = await launch({ width: 577, height: 900 });

async function newPage(query = '') {
  const page = await browser.open(dist + query);
  await page.waitFor('!!window.surfEditor');
  await page.ev(inpage);
  let mark = 0;
  /** Mensajes enviados al anfitrión (sin puente nativo salen por console.log como JSON). */
  page.messages = (type, sinceMark = true) =>
    page.logs
      .slice(sinceMark ? mark : 0)
      .filter((l) => l.type === 'log' && l.text.startsWith('{'))
      .map((l) => {
        try {
          return JSON.parse(l.text);
        } catch {
          return null;
        }
      })
      .filter((m) => m && (!type || m.type === type));
  page.mark = () => {
    mark = page.logs.length;
  };
  page.errors = () => page.logs.filter((l) => l.type === 'exception' || l.type === 'error');
  page.load = (html, opts = {}) => page.ev(`surfEditor.setContent(${J(html)}, ${J(opts)})`);
  page.html = () => page.ev('surfEditor.getContent()');
  page.focusEnd = async () => {
    await page.ev(`surfEditor.focus('end')`);
    await page.waitFor('surfEditor._editor.view.hasFocus()');
  };
  page.noErrors = () => eq(page.errors().map((e) => e.text.slice(0, 200)), [], 'sin errores de página');
  return page;
}
async function group(name, fn) {
  if (only && !name.toLowerCase().includes(only.toLowerCase())) return;
  console.log(`\n${name}`);
  try {
    await fn();
  } catch (err) {
    failed++;
    failures.push(`${name}: excepción`);
    console.log(`  FALLO  excepción: ${String(err.stack || err).slice(0, 700)}`);
  }
}
const P = (id, text) => `<p data-uuid="${id}">${text}</p>`;
const LINK = 'target="_blank" rel="noopener noreferrer nofollow"';

try {
  // ------------------------------------------------------------------ ida y vuelta
  await group('Ida y vuelta de los fixtures (cargar → guardar)', async () => {
    const page = await newPage();
    for (const f of fixtures) {
      const html = fs.readFileSync(path.join(here, 'fixtures', f), 'utf8');
      const r = await page.ev(`surfTest.roundTrip(${J(html)})`);
      ok(
        r.identical,
        `${f}: idéntico byte a byte (${r.bytesIn} bytes, ${r.elementsIn} elementos, ${r.attributesIn} atributos)`,
        J({ lostTags: r.lostTags, lostAttrs: r.lostAttrs, addedTags: r.addedTags, addedAttrs: r.addedAttrs, changed: r.changedValueNames, firstDiff: r.firstDiff }),
      );
    }
    page.noErrors();
  });

  await group('Editar no pierde nada (teclear al final de cada fixture)', async () => {
    const page = await newPage();
    for (const f of fixtures) {
      const html = fs.readFileSync(path.join(here, 'fixtures', f), 'utf8');
      await page.load(html, { noteId: f });
      await page.focusEnd();
      await page.type('xyz');
      const r = await page.ev(`surfTest.lost(${J(html)}, surfEditor.getContent())`);
      ok(r.count === 0 && r.textDelta === 3, `${f}: ninguna etiqueta ni atributo perdido tras editar; el texto solo crece en lo tecleado`, J(r));
      await page.key('z', { ctrl: true });
      const r2 = await page.ev(`surfTest.lost(${J(html)}, surfEditor.getContent())`);
      ok(r2.count === 0 && r2.textDelta === 0, `${f}: tras deshacer tampoco`, J(r2));
    }
    page.noErrors();
  });

  // ------------------------------------------------------------------ puente
  await group('Puente: carga, cambios y foco', async () => {
    const page = await newPage();
    eq(page.messages('ready', false).length, 1, 'evento {type:"ready"} al arrancar');
    const missing = await page.ev(
      `['setContent','getContent','setTheme','setEditable','focus','insertText','insertHTML','setResourceBase','scrollToTop'].filter((k) => typeof surfEditor[k] !== 'function')`,
    );
    eq(missing, [], 'window.surfEditor expone toda la API pedida');

    const A = P('a1', 'Nota A') + P('a2', '');
    page.mark();
    await page.load(A, { noteId: 'nota-a' });
    await page.sleep(650);
    eq(page.messages('change').length, 0, 'setContent no emite «change»');
    eq(await page.html(), A, 'getContent devuelve lo cargado sin tocar');

    await page.focusEnd();
    await page.sleep(60);
    ok(page.messages('focus').length >= 1, 'evento «focus»');
    page.mark();
    await page.type('ho');
    await page.sleep(150);
    await page.type('la');
    await page.sleep(200);
    eq(page.messages('change').length, 0, 'el «change» espera 400 ms desde la última tecla');
    await page.sleep(450);
    const ch = page.messages('change');
    eq(ch.length, 1, 'un solo «change» tras la pausa');
    eq(ch[0]?.noteId, 'nota-a', '«change» lleva el noteId');
    eq(ch[0]?.html, await page.html(), '«change».html es igual que getContent()');
    ok(ch[0]?.html.includes('>hola</p>'), 'el texto tecleado está en el HTML');
    ok(ch[0]?.html.startsWith(P('a1', 'Nota A')), 'el resto de la nota sigue intacto');

    page.mark();
    await page.type('!');
    await page.ev(`surfEditor.blur()`);
    await page.sleep(80);
    eq(page.messages('change').length, 1, 'al perder el foco el «change» pendiente sale ya');
    eq(page.messages('blur').length, 1, 'evento «blur»');
    const order = page.messages().filter((m) => m.type === 'change' || m.type === 'blur').map((m) => m.type);
    eq(order, ['change', 'blur'], '«change» antes que «blur»');

    // cambio pendiente de la nota A cuando llega la nota B
    await page.focusEnd();
    page.mark();
    await page.type('?');
    await page.load(P('b1', 'Nota B'), { noteId: 'nota-b' });
    const pend = page.messages('change');
    eq(pend.map((m) => m.noteId), ['nota-a'], 'lo pendiente de la nota anterior se envía con SU noteId al cambiar de nota');
    ok(pend[0] && !pend[0].html.includes('Nota B') && pend[0].html.includes('Nota A'), 'ese «change» lleva el contenido de la nota anterior, no el de la nueva');
    eq(await page.html(), P('b1', 'Nota B'), 'la nota nueva queda cargada tal cual');

    // deshacer no resucita la nota anterior
    await page.focusEnd();
    await page.key('z', { ctrl: true });
    await page.key('z', { ctrl: true });
    eq(await page.html(), P('b1', 'Nota B'), 'Ctrl+Z tras cargar no trae la nota anterior');
    page.mark();
    await page.sleep(600);
    eq(page.messages('change').length, 0, 'ni emite cambios');

    await page.type('.');
    page.mark();
    await page.ev('surfEditor.flush()');
    eq(page.messages('change').length, 1, 'flush() envía el cambio pendiente');
    ok(page.messages('height', false).some((m) => m.px > 0), 'evento «height» con px > 0');
    eq(page.messages('title', false).length, 0, 'sin evento «title» (Surf no titula las notas por su contenido)');
    page.noErrors();
  });

  await group('Puente: inserción, solo lectura, recursos, desplazamiento', async () => {
    const page = await newPage();
    await page.load(P('p1', 'uno') + P('p2', ''), { noteId: 'n' });
    await page.focusEnd();
    await page.ev(`surfEditor.insertText('dos')`);
    ok((await page.html()).includes('>dos</p>'), 'insertText en el cursor');
    await page.ev(`surfEditor.insertText('a\\nb')`);
    ok(/>a<\/p>.*>b<\/p>/.test(await page.html()), 'insertText con saltos de línea crea párrafos');
    await page.ev(`surfEditor.insertHTML('<h2>Sección</h2><ul><li><p>punto</p></li></ul>', { at: 'end' })`);
    const h3 = await page.html();
    ok(/<h2[^>]*>Sección<\/h2><ul[^>]*><li[^>]*><p[^>]*>punto<\/p><\/li><\/ul>/.test(h3), 'insertHTML al final', noIds(h3).slice(0, 300));
    ok(h3.startsWith(P('p1', 'uno')), 'lo anterior sigue igual');
    ok(/<h2 data-uuid="[0-9a-f-]{36}"/.test(h3), 'los bloques nuevos reciben data-uuid (como UniqueID de Surf)');
    const ids = [...h3.matchAll(/data-uuid="([^"]+)"/g)].map((m) => m[1]);
    eq(new Set(ids).size, ids.length, 'sin data-uuid repetidos');

    await page.ev('surfEditor.setEditable(false)');
    const before = await page.html();
    await page.ev(`surfEditor.focus('end')`);
    await page.type('zzz');
    eq(await page.html(), before, 'setEditable(false): teclear no cambia nada');
    eq(await page.ev(`document.querySelector('.tiptap').getAttribute('contenteditable')`), 'false', 'contenteditable="false"');
    await page.ev('surfEditor.setEditable(true)');
    await page.focusEnd();
    await page.type('q');
    ok((await page.html()) !== before, 'setEditable(true) vuelve a permitir escribir');

    const img = '<p data-uuid="i0">foto</p><img src="surf://resource/abc123" alt="x" data-uuid="i1"><p data-uuid="i2"></p>';
    await page.load(img, { noteId: 'img' });
    await page.ev(`surfEditor.setResourceBase('https://surf.resource/')`);
    eq(await page.ev(`document.querySelector('.tiptap img').getAttribute('src')`), 'https://surf.resource/abc123', 'setResourceBase: surf://resource/<id> se pide al prefijo del anfitrión');
    eq(await page.html(), img, '…y al guardar sigue siendo surf://resource/<id>');
    await page.ev(`surfEditor.setResourceBase('surf-res://x/')`);
    eq(await page.ev(`document.querySelector('.tiptap img').getAttribute('src')`), 'surf-res://x/abc123', 'cambiar el prefijo actualiza las imágenes ya pintadas');
    eq(await page.html(), img, '…sin tocar el HTML guardado');
    await page.load(img, { noteId: 'img2' });
    eq(await page.ev(`document.querySelector('.tiptap img').getAttribute('src')`), 'surf-res://x/abc123', 'el prefijo vale también para las notas que se cargan después');

    await page.load(Array.from({ length: 80 }, (_, i) => P('l' + i, 'línea ' + i)).join(''), { noteId: 'largo' });
    await page.ev(`document.querySelector('.editor-wrapper').scrollTop = 900`);
    ok((await page.ev(`document.querySelector('.editor-wrapper').scrollTop`)) > 0, 'la nota larga se desplaza dentro del panel');
    await page.ev('surfEditor.scrollToTop()');
    eq(await page.ev(`document.querySelector('.editor-wrapper').scrollTop`), 0, 'scrollToTop()');
    eq(await page.ev(`[document.documentElement.scrollTop, document.body.scrollTop, document.documentElement.scrollHeight <= innerHeight]`), [0, 0, true], 'la página en sí nunca se desplaza');
    eq(await page.ev(`document.querySelector('.editor-wrapper').offsetWidth - document.querySelector('.editor-wrapper').clientWidth`), 6, 'barra de desplazamiento de 6 px como la de Surf');
    page.noErrors();
  });

  await group('Puente: teclas de la aplicación y enlaces', async () => {
    const page = await newPage();
    const note = `<p data-uuid="k1">texto <a ${LINK} href="https://example.com/pagina">enlace</a> y <a ${LINK} href="surf://resource/res42">recurso</a></p>`;
    await page.load(note, { noteId: 'k' });
    await page.focusEnd();
    const combos = [
      ['e', { ctrl: true }, 'ctrl+e'],
      ['t', { ctrl: true }, 'ctrl+t'],
      ['l', { ctrl: true }, 'ctrl+l'],
      ['w', { ctrl: true }, 'ctrl+w'],
      ['o', { ctrl: true }, 'ctrl+o'],
      ['b', { ctrl: true, shift: true }, 'ctrl+shift+b'],
      ['Tab', { ctrl: true }, 'ctrl+tab'],
      ['Escape', {}, 'escape'],
    ];
    // Ctrl+T, Ctrl+W y Ctrl+Tab son atajos reservados del navegador de pruebas (no llegan a la página por CDP);
    // en WebView2 sí llegan. Aquí se comprueban con un keydown sintético, el resto con teclas reales.
    const reserved = new Set(['ctrl+t', 'ctrl+w', 'ctrl+tab']);
    for (const [k, mods, name] of combos) {
      page.mark();
      if (reserved.has(name)) {
        const prevented = await page.ev(`(() => { const e = new KeyboardEvent('keydown', { key: ${J(k)}, ctrlKey: true, bubbles: true, cancelable: true }); document.querySelector('.tiptap').dispatchEvent(e); return e.defaultPrevented; })()`);
        ok(prevented, `${name}: el editor anula la acción por defecto del navegador`);
      } else await page.key(k, mods);
      await page.sleep(30);
      eq(page.messages('key').map((m) => m.key), [name], `{type:"key", key:"${name}"}`);
    }
    eq(await page.html(), note, 'esas teclas no alteran la nota');
    page.mark();
    await page.ev(`surfEditor._editor.commands.setTextSelection({ from: 1, to: 6 })`);
    await page.key('b', { ctrl: true });
    eq(page.messages('key').length, 0, 'Ctrl+B no se reenvía…');
    ok((await page.html()).includes('<strong>texto</strong>'), '…y pone negrita');
    await page.key('z', { ctrl: true });
    await page.ev(`surfEditor._editor.commands.setTextSelection(3)`);

    const href = await page.ev('location.href');
    const pos = (sel) => page.ev(`(() => { const r = document.querySelector(${J(sel)}).getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
    let [x, y] = await pos('.tiptap a[href^="https"]');
    page.mark();
    await page.click(x, y);
    await page.sleep(120);
    let m = page.messages('open-link');
    eq(m.length, 1, 'clic en un enlace → un «open-link»');
    eq([m[0]?.url, m[0]?.newTab, m[0]?.background], ['https://example.com/pagina', true, false], 'con la URL, pestaña nueva en primer plano');
    page.mark();
    await page.click(x, y, { modifiers: 2 });
    await page.sleep(120);
    m = page.messages('open-link');
    eq([m.length, m[0]?.background, m[0]?.action], [1, true, 'new-tab'], 'Ctrl+clic → pestaña en segundo plano');
    [x, y] = await pos('.tiptap a[href^="surf:"]');
    page.mark();
    await page.click(x, y);
    await page.sleep(120);
    m = page.messages('open-link');
    eq([m.length, m[0]?.url, m[0]?.resourceId], [1, 'surf://resource/res42', 'res42'], 'enlace surf://resource/<id> → open-link con resourceId');
    eq(await page.ev('location.href'), href, 'la página del editor nunca navega');
    page.noErrors();
  });

  // ------------------------------------------------------------------ temas
  await group('Temas sin recargar', async () => {
    const page = await newPage();
    await page.load('<h1 data-uuid="t1">Tema</h1>' + P('t2', `texto con <a ${LINK} href="https://example.com">enlace</a>`), { noteId: 't' });
    const probe = (name) =>
      page.ev(`(() => {
      const r = surfEditor.setTheme(${J(name)});
      const alpha = (c) => { const m = /rgba?\\(([^)]+)\\)/.exec(c); if (!m) return c === 'transparent' ? 0 : 1; const p = m[1].split(/[ ,/]+/).filter(Boolean); return p.length > 3 ? parseFloat(p[3]) : 1; };
      const chain = []; let el = document.querySelector('.tiptap');
      while (el) { const cs = getComputedStyle(el); chain.push({ n: el.id || el.className.split(' ')[0] || el.localName, bg: cs.backgroundColor, a: alpha(cs.backgroundColor), img: cs.backgroundImage, bf: cs.backdropFilter }); el = el.parentElement; }
      const opaque = chain.filter((c) => c.a > 0 || c.img !== 'none').map((c) => c.n + ' ' + c.bg + (c.img !== 'none' ? ' +imagen' : ''));
      const filters = chain.filter((c) => c.bf && c.bf !== 'none').map((c) => c.n);
      return { r, preset: document.documentElement.dataset.preset, theme: document.documentElement.dataset.theme, dark: [document.documentElement, document.body, document.getElementById('app-contents')].map((e) => e.classList.contains('dark')), opaque, filters,
        panel: getComputedStyle(document.getElementById('sidebar-right')).backgroundColor, text: getComputedStyle(document.querySelector('.tiptap p')).color, h1: getComputedStyle(document.querySelector('.tiptap h1')).color };
    })()`);
    const href = await page.ev('location.href');
    const light = await probe('default-light');
    eq([light.preset, light.theme, light.dark], ['default', 'default-light', [false, false, false]], 'default-light: data-preset/data-theme y sin .dark');
    eq(light.panel, 'rgb(255, 255, 255)', 'default-light: fondo del panel de Surf (blanco)');
    ok(light.opaque.length >= 1 && light.opaque.every((o) => o.endsWith('rgb(255, 255, 255)')), 'default-light: lo único pintado es el blanco del panel', J(light.opaque));
    const dark = await probe('default-dark');
    eq([dark.preset, dark.theme, dark.dark], ['default', 'default-dark', [true, true, true]], 'default-dark: .dark en html, body y #app-contents');
    eq(dark.panel, 'rgb(17, 24, 39)', 'default-dark: fondo del panel de Surf (gray-900)');
    ok(dark.text !== light.text && dark.h1 !== light.h1, 'default-dark: cambia el color del texto', J([light.text, dark.text]));
    ok(dark.opaque.some((o) => o.endsWith('rgb(24, 24, 24)')), 'default-dark: la zona de la nota usa el #181818 de Surf', J(dark.opaque));
    for (const name of ['glass', 'glass-dark', 'glass1', 'glass1-dark']) {
      const g = await probe(name);
      const [preset, mode] = name.split('-');
      eq([g.preset, g.dark[0]], [preset, mode === 'dark'], `${name}: preset «${preset}» ${mode === 'dark' ? 'oscuro' : 'claro'}`);
      eq(g.opaque, [], `${name}: fondo TRANSPARENTE en toda la cadena html → editor (el cristal lo pinta la parte nativa)`);
      eq(g.filters, [], `${name}: sin backdrop-filter propio`);
    }
    const back = await probe('default-light');
    eq([back.panel, back.text, back.h1], [light.panel, light.text, light.h1], 'volver a default-light deja todo como al principio');
    eq((await probe('no-existe')).preset, 'default', 'un nombre desconocido cae en «default»');
    await page.ev(`surfEditor.setTheme('glass-dark', { vars: { '--contrast-color': 'rgb(1, 2, 3)' } })`);
    eq(await page.ev(`getComputedStyle(document.body).getPropertyValue('--contrast-color').trim()`), 'rgb(1, 2, 3)', 'setTheme(nombre, {vars}) pasa las variables de color del fondo de escritorio');
    eq(await page.ev('location.href'), href, 'sin recargar la página');
    ok((await page.html()).startsWith('<h1 data-uuid="t1">Tema</h1>'), 'la nota sigue cargada e intacta');
    page.noErrors();
  });

  // ------------------------------------------------------------------ preserve
  await group('Mecanismo «preserve»: seguridad y fidelidad', async () => {
    const page = await newPage();
    const evil =
      '<p onclick="window.__pwn = 1" data-x="1" data-uuid="e1">a</p><p data-uuid="e2"><a href="javascript:window.__pwn=2" target="_blank">x</a> <span onmouseover="window.__pwn=3" class="raro">y</span></p><script>window.__pwn = 4</script><iframe src="javascript:window.__pwn=5"></iframe><img src="x" onerror="window.__pwn=6" data-uuid="e3">';
    await page.load(evil, { noteId: 'evil' });
    await page.sleep(300);
    eq(await page.ev('window.__pwn ?? null'), null, 'nada del HTML de la nota se ejecuta al cargar');
    eq(await page.ev(`[...document.querySelectorAll('.tiptap *')].filter((el) => [...el.attributes].some((a) => /^on/i.test(a.name))).length`), 0, 'ningún atributo on* llega al DOM vivo');
    eq(await page.ev(`document.querySelectorAll('.tiptap script, .tiptap iframe').length`), 0, 'ni <script> ni <iframe> vivos');
    const [x, y] = await page.ev(`(() => { const r = document.querySelector('.tiptap p').getBoundingClientRect(); return [r.x + 5, r.y + 8]; })()`);
    await page.click(x, y);
    const [lx, ly] = await page.ev(`(() => { const r = document.querySelector('.tiptap a').getBoundingClientRect(); return [r.x + 2, r.y + 8]; })()`);
    page.mark();
    await page.click(lx, ly);
    await page.sleep(100);
    eq(await page.ev('window.__pwn ?? null'), null, 'ni al hacer clic encima (párrafo con onclick, enlace javascript:)');
    eq(page.messages('open-link').length, 0, 'un enlace javascript: no se manda abrir');
    const saved = await page.html();
    const lost = await page.ev(`surfTest.lost(${J(evil)}, surfEditor.getContent())`);
    eq(lost.count, 0, 'pero al guardar no se pierde ninguna etiqueta ni atributo (onclick, script e iframe incluidos)');
    ok(saved.includes('onclick="window.__pwn = 1"') && saved.includes('<script>window.__pwn = 4</script>'), 'se guardan literalmente');

    const bare = '<p>sin id</p><h4 class="x">raro</h4>';
    await page.load(bare, { noteId: 'ids' });
    eq(await page.html(), bare, 'cargar no inventa data-uuid (cargar → guardar es identidad)');
    await page.focusEnd();
    await page.type('!');
    const after = await page.html();
    ok(/^<p data-uuid="[0-9a-f-]{36}">sin id<\/p>/.test(after), 'la primera edición real los rellena, como hace UniqueID en Surf', after.slice(0, 200));
    ok(/<h4 class="x"[^>]*>raro!<\/h4>/.test(after), 'el elemento desconocido (h4.x) sigue siendo h4.x y se puede editar', after.slice(0, 200));

    const link = `<p data-uuid="q1"><a ${LINK} href="https://example.com" title="t">enlace</a> fin</p>`;
    await page.load(link, { noteId: 'l' });
    eq(await page.html(), link, 'enlace con atributo extra (title): ida y vuelta idéntica');
    await page.ev(`surfEditor._editor.chain().selectAll().unsetLink().run()`);
    ok((await page.html()).startsWith('<p data-uuid="q1">enlace fin</p>'), 'quitar el enlace lo quita de verdad (sus atributos extra no reaparecen)', (await page.html()).slice(0, 200));
    page.noErrors();
  });

  // ------------------------------------------------------------------ escritura
  await group('Nota vacía, reglas de Markdown y atajos', async () => {
    const page = await newPage();
    const ph = () =>
      page.ev(`(() => { for (const p of document.querySelectorAll('.tiptap p')) for (const pseudo of ['::before', '::after']) { const c = getComputedStyle(p, pseudo).content; if (c && c !== 'none' && c !== 'normal' && c.length > 4) return c; } return null; })()`);
    ok(/Pregunta a Surf o empieza a escribir una nota/.test((await ph()) || ''), 'marcador de la nota vacía en español', String(await ph()));
    await page.ev(`surfEditor.setLocale('en')`);
    ok(/Ask Surf or start writing a note \(esc\)/.test((await ph()) || ''), 'setLocale("en") da el texto original de Surf', String(await ph()));
    await page.ev(`surfEditor.setLocale('es')`);
    eq(await page.html(), '<p></p>', 'nota vacía = <p></p>');
    eq(await page.ev('surfEditor.isEmpty()'), true, 'isEmpty()');

    const typed = async (keys, re, name) => {
      await page.load('', { noteId: 'md' });
      await page.focusEnd();
      await page.type(keys);
      const h = await page.html();
      ok(re.test(noIds(h)), name, noIds(h).slice(0, 200));
    };
    await typed('# Hola', /^<h1>Hola<\/h1>/, '«# » → título 1');
    await typed('## Hola', /^<h2>Hola<\/h2>/, '«## » → título 2');
    await typed('### Hola', /^<h3>Hola<\/h3>/, '«### » → título 3');
    await typed('- uno', /^<ul><li><p>uno<\/p><\/li><\/ul>/, '«- » → lista');
    await typed('1. uno', /^<ol><li><p>uno<\/p><\/li><\/ol>/, '«1. » → lista numerada');
    await typed('[ ] tarea', /^<ul data-type="taskList"><li data-checked="false" data-type="taskItem">/, '«[ ] » → lista de tareas');
    await typed('| cita', /^<blockquote><p>cita<\/p><\/blockquote>/, '«| » → cita (regla propia de Surf)');
    await typed('> plegable', /^<details/, '«> » → lista desplegable (regla propia de Surf)');
    await typed('```js x', /^<pre><code class="language-js">x<\/code><\/pre>/, '«```js » → bloque de código');
    await typed('**negrita** y *cursiva* y `código` ', /<strong>negrita<\/strong> y <em>cursiva<\/em> y <code>código<\/code>/, 'marcas en línea: ** * `');
    await typed('--- ', /<hr>/, '«---» → separador');

    await page.load('', { noteId: 'keys' });
    await page.focusEnd();
    await page.type('uno');
    await page.key('Enter');
    await page.type('dos');
    await page.key('Enter', { shift: true });
    await page.type('tres');
    eq(noIds(await page.html()), '<p>uno</p><p>dos</p><p>tres</p><p></p>', 'Intro y Mayús+Intro crean párrafo (como Surf) y queda el párrafo vacío final');
    await page.key('z', { ctrl: true });
    await page.key('z', { ctrl: true });
    ok(!(await page.html()).includes('tres'), 'Ctrl+Z deshace');
    page.noErrors();
  });

  await group('Menús: «/», burbuja de formato, tirador y tablas', async () => {
    const page = await newPage();
    await page.load('', { noteId: 'menu' });
    await page.focusEnd();
    await page.type('/');
    await page.sleep(250);
    const slash = () =>
      page.ev(`(() => { const m = document.querySelector('.surf-slash-popup'); if (!m || m.hidden) return null; const cs = getComputedStyle(m); const r = m.getBoundingClientRect(); if (cs.display === 'none' || cs.visibility === 'hidden' || r.width === 0) return null; return { items: m.querySelectorAll('.slash-item').length, inside: r.left >= 0 && r.right <= innerWidth + 0.5 && r.top >= 0 && r.bottom <= innerHeight + 0.5, rect: [r.x, r.y, r.width, r.height].map(Math.round) }; })()`);
    const s = await slash();
    ok(s && s.items >= 10, 'teclear «/» abre el menú de comandos', J(s));
    ok(s?.inside, 'el menú cabe dentro del panel de 577 px', J(s));
    page.mark();
    await page.key('Escape');
    await page.sleep(100);
    eq(await slash(), null, 'Esc lo cierra…');
    eq(page.messages('key').length, 0, '…sin avisar de «escape» al anfitrión');
    await page.load('', { noteId: 'menu2' });
    await page.focusEnd();
    await page.type('/tabl');
    await page.sleep(250);
    await page.key('Enter');
    await page.sleep(150);
    const t = noIds(await page.html());
    ok(/<table/.test(t) && !(await page.ev('surfEditor.getText()')).includes('/tabl'), '«/tabl» + Intro inserta una tabla y borra lo tecleado', t.slice(0, 200));
    await page.load('', { noteId: 'menu3' });
    await page.focusEnd();
    await page.type('/');
    await page.sleep(250);
    await page.key('ArrowDown');
    await page.key('Enter');
    await page.sleep(150);
    ok(!(await page.ev('surfEditor.getText()')).includes('/') && (await slash()) === null, 'flechas + Intro eligen un elemento del menú y lo cierran', noIds(await page.html()).slice(0, 120));

    // burbuja
    await page.load(P('b0', 'primera línea') + P('b00', 'segunda línea') + P('b1', 'texto para dar formato') + P('b2', ''), { noteId: 'burbuja' });
    const B = await page.ev(`(() => { let pos = 0; surfEditor._editor.state.doc.forEach((n, off, i) => { if (i === 2) pos = off + 1; }); return pos; })()`);
    await page.ev(`surfEditor.focus(); surfEditor._editor.commands.setTextSelection({ from: ${B}, to: ${B} + 5 })`);
    await page.sleep(500);
    const bubble = () =>
      page.ev(`(() => { const m = document.querySelector('.surf-bubble-popup'); if (!m || m.hidden) return null; const cs = getComputedStyle(m); const r = m.getBoundingClientRect(); if (cs.display === 'none' || cs.visibility === 'hidden' || r.width === 0) return null; const sel = getSelection().getRangeAt(0).getBoundingClientRect(); return { buttons: m.querySelectorAll('button').length, above: r.bottom <= sel.top + 1, inside: r.left >= 0 && r.right <= innerWidth, rect: [r.x, r.y, r.width, r.height].map(Math.round) }; })()`);
    const b = await bubble();
    ok(b && b.buttons >= 6, 'seleccionar texto muestra la burbuja de formato', J(b));
    ok(b?.above && b?.inside, 'encima de la selección y dentro del panel', J(b));
    if (b) {
      const [bx, by] = await page.ev(`(() => { const r = document.querySelector('.surf-bubble-popup button').getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
      await page.click(bx, by);
      await page.sleep(100);
      ok((await page.html()).includes('<strong>texto</strong>'), 'su primer botón pone negrita', noIds(await page.html()).slice(0, 120));
    }
    await page.ev(`surfEditor._editor.commands.setTextSelection(${B} + 2)`);
    await page.sleep(400);
    eq(await bubble(), null, 'sin selección, la burbuja se oculta');
    // enlace con Ctrl+K
    await page.ev(`surfEditor._editor.commands.setTextSelection({ from: ${B} + 6, to: ${B} + 10 })`);
    await page.sleep(400);
    await page.key('k', { ctrl: true });
    await page.sleep(150);
    const hasInput = await page.ev(`!!document.querySelector('.surf-bubble-popup input') && document.activeElement === document.querySelector('.surf-bubble-popup input')`);
    ok(hasInput, 'Ctrl+K abre el campo de enlace con el foco dentro');
    if (hasInput) {
      page.mark();
      await page.type('example.com/x');
      await page.key('Enter');
      await page.sleep(150);
      ok(/<a [^>]*href="https?:\/\/example\.com\/x"[^>]*>para<\/a>/.test(await page.html()), 'escribir la URL + Intro crea el enlace', noIds(await page.html()).slice(0, 200));
      eq(page.messages('blur').length, 0, 'pasar el foco al campo de enlace no cuenta como «blur» para el anfitrión');
    }

    // tirador de arrastre
    await page.ev(`surfEditor._editor.commands.setTextSelection(${B} + 2)`);
    const [px, py] = await page.ev(`(() => { const r = document.querySelector('.tiptap p').getBoundingClientRect(); return [r.x + 40, r.y + r.height / 2]; })()`);
    await page.mouse('mouseMoved', px + 5, py);
    await page.mouse('mouseMoved', px, py);
    await page.sleep(200);
    const handle = await page.ev(`(() => { const h = document.querySelector('.drag-handle'); if (!h) return null; const r = h.getBoundingClientRect(); const cs = getComputedStyle(h); const p = document.querySelector('.tiptap p').getBoundingClientRect(); return { visible: cs.display !== 'none' && cs.visibility !== 'hidden' && +cs.opacity > 0 && r.width > 0, x: Math.round(r.x), w: Math.round(r.width), alignedY: Math.abs((r.y + r.height / 2) - (p.y + p.height / 2)) < 12, draggable: h.draggable }; })()`);
    ok(handle?.visible && handle.x < 32 && handle.draggable, 'el tirador de arrastre aparece en el margen izquierdo del bloque', J(handle));
    ok(handle?.alignedY, '…a la altura de la línea', J(handle));

    // tabla
    const tableNote =
      '<table data-uuid="tb" style="min-width: 50px"><colgroup><col style="min-width: 25px"><col style="min-width: 25px"></colgroup><tbody><tr><th colspan="1" rowspan="1"><p data-uuid="c1">A</p></th><th colspan="1" rowspan="1"><p data-uuid="c2">B</p></th></tr><tr><td colspan="1" rowspan="1"><p data-uuid="c3">1</p></td><td colspan="1" rowspan="1"><p data-uuid="c4">2</p></td></tr></tbody></table><p data-uuid="c5"></p>';
    await page.load(tableNote, { noteId: 'tabla' });
    eq(await page.html(), tableNote, 'tabla en el formato de Surf: ida y vuelta idéntica');
    const [tx, ty] = await page.ev(`(() => { const c = document.querySelectorAll('.tiptap td')[1].getBoundingClientRect(); return [c.x + 20, c.y + c.height / 2]; })()`);
    await page.click(tx, ty);
    await page.mouse('mouseMoved', tx + 3, ty);
    await page.sleep(250);
    const addBtns = await page.ev(`[...document.querySelectorAll('.table-add-button')].filter((b) => getComputedStyle(b).display !== 'none' && b.getBoundingClientRect().width > 0).length`);
    ok(addBtns >= 1, 'botones de añadir fila/columna de la tabla', String(addBtns));
    await page.key('Tab');
    eq(await page.ev(`document.querySelectorAll('.tiptap tr').length`), 3, 'Tab en la última celda añade una fila');
    page.noErrors();
  });

  await group('Puente: respuestas de la IA (generation/output)', async () => {
    const page = await newPage();
    await page.load('<p data-uuid="a">¿Qué es Surf?</p><p data-uuid="b"></p>', { noteId: 'ia' });
    page.mark();
    ok(await page.ev(`surfEditor.generationStart({ id: 'g1', prompt: 'hola', showPrompt: false, loadingText: 'Analysing your context…' })`), 'crea el bloque');
    let h = noIds(await page.html());
    eq(h, '<p>¿Qué es Surf?</p><generation data-id="g1" data-status="initializing"><output data-id="g1"></output><loading data-text="Analysing your context…"></loading></generation><p></p>', 'bloque al final, delante del párrafo vacío, sin prompt');
    ok(!(await page.ev(`surfEditor.generationStart({ id: 'g1' })`)), 'no se crea dos veces');
    ok(await page.ev(`surfEditor.generationUpdate('g1', { status: 'generating', loadingText: 'Writing…' })`), 'estado y texto del indicador');
    ok(await page.ev(`surfEditor.generationUpdate('g1', { html: '<h1>Título</h1><p>Uno <strong>dos</strong> <citation data-id="1" data-info="${encodeURIComponent(JSON.stringify({ id: '1', renderID: '1', source: { id: '1', resource_id: 'r1' } }))}">1</citation></p><script>window.__pwn=1</script>' })`), 'contenido de la respuesta');
    h = noIds(await page.html());
    ok(/<generation data-id="g1" data-status="generating"><output data-id="g1"><h1>Título<\/h1><p>Uno <strong>dos<\/strong> <citation data-id="1" data-info="[^"]+" id="1" info="\[object Object\]">1<\/citation><\/p><\/output><loading data-text="Writing…"><\/loading><\/generation>/.test(h), 'la respuesta queda dentro de <output> con su cita', h);
    ok(!/script/.test(h) && (await page.ev('window.__pwn ?? null')) === null, 'sin scripts');
    ok(await page.ev(`surfEditor.generationEnd('g1', 'completed')`), 'cerrar');
    h = noIds(await page.html());
    ok(/<generation data-id="g1" data-status="completed"><output data-id="g1"><h1>Título<\/h1>.*<\/output><\/generation><p><\/p>$/.test(h), 'completado: sin indicador', h);
    const changes = await page.waitFor(`true`).then(() => new Promise((r) => setTimeout(r, 600))).then(() => page.messages('change'));
    ok(changes.length >= 1 && changes.at(-1).noteId === 'ia' && changes.at(-1).html.includes('data-status="completed"'), 'avisa «change» con la respuesta (el anfitrión la guarda)');
    // Con la pregunta a la vista (campo de chat) y error.
    ok(await page.ev(`surfEditor.generationStart({ id: 'g2', prompt: 'segunda', showPrompt: true, loadingText: 'x' })`), 'bloque con pregunta');
    await page.ev(`surfEditor.generationUpdate('g2', { html: '<p>a medias</p>' })`);
    ok(await page.ev(`surfEditor.generationEnd('g2', 'failed')`), 'fallo');
    h = noIds(await page.html());
    ok(h.includes('<generation data-id="g2" data-status="failed"><prompt data-id="g2">segunda</prompt></generation>'), 'fallo: queda la pregunta, sin respuesta ni indicador (Surf: D0)', h);
    ok(!(await page.ev(`surfEditor.generationUpdate('nada', { html: '<p>x</p>' })`)), 'id desconocido: no toca nada');
    ok((await page.ev(`surfEditor.generationHTML('g1')`)).startsWith('<generation data-id="g1"'), 'HTML del bloque');
    const before = await page.html();
    await page.ev(`surfEditor.generationStart({ id: 'g3', loadingText: 'x' })`);
    ok(await page.ev(`surfEditor.generationRemove('g3')`), 'quitar un bloque');
    eq(await page.html(), before, 'quitarlo deja la nota como estaba');
    // Ida y vuelta: lo guardado se vuelve a cargar idéntico.
    const saved = await page.html();
    await page.load(saved, { noteId: 'ia' });
    eq(await page.html(), saved, 'lo guardado se carga y guarda igual');
    page.noErrors();
  });

  await group('Pegar', async () => {
    const page = await newPage();
    const paste = (data) =>
      page.ev(`(() => { const dt = new DataTransfer(); for (const [k, v] of Object.entries(${J(data)})) dt.setData(k, v); document.querySelector('.tiptap').dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true })); return true; })()`);
    await page.load('', { noteId: 'pegar' });
    await page.focusEnd();
    await paste({ 'text/plain': 'línea uno\nlínea dos' });
    let h = noIds(await page.html());
    ok(/línea uno/.test(h) && /línea dos/.test(h), 'pegar texto plano', h.slice(0, 200));
    await page.load('', { noteId: 'pegar2' });
    await page.focusEnd();
    await paste({ 'text/html': '<h2 onclick="x()">Titular</h2><p>con <b>negrita</b> y <a href="https://example.com/a">enlace</a></p><script>window.__pwn=9</script><ul><li>punto</li></ul>', 'text/plain': 'x' });
    h = noIds(await page.html());
    ok(/<h2>Titular<\/h2><p>con <strong>negrita<\/strong> y <a [^>]*href="https:\/\/example.com\/a"[^>]*>enlace<\/a><\/p><ul><li><p>punto<\/p><\/li><\/ul>/.test(h), 'pegar HTML conserva la estructura y limpia lo ajeno (como Surf)', h.slice(0, 300));
    ok(!/onclick|script/.test(h) && (await page.ev('window.__pwn ?? null')) === null, 'lo pegado no trae scripts ni on*');
    await page.load('', { noteId: 'pegar3' });
    await page.focusEnd();
    await page.ev(`(async () => { const png = Uint8Array.from(atob('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=='), (c) => c.charCodeAt(0)); const dt = new DataTransfer(); dt.items.add(new File([png], 'p.png', { type: 'image/png' })); document.querySelector('.tiptap').dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true })); await new Promise((r) => setTimeout(r, 400)); })()`);
    h = await page.html();
    ok(/<img [^>]*src="data:image\/png;base64,iVBOR/.test(h), 'pegar una imagen la incrusta como data: URL', h.slice(0, 120));
    page.noErrors();
  });

  await group('Geometría y estilos frente al Surf real (volcado 06c, panel de 577 px)', async () => {
    const r = await runGeometry({ log: (...a) => console.log(...a) });
    if (r.skipped) return;
    ok(r.failures === 0, 'los 61 elementos coinciden en posición, tamaño y estilos calculados (±1 px)', `${r.failures} diferencias`);
  });
} finally {
  await browser.close();
}

console.log(`\n${failed ? 'FALLOS' : 'OK'}: ${passed} comprobaciones correctas, ${failed} fallidas`);
if (failed) {
  console.log(failures.map((f) => '  · ' + f).join('\n'));
  process.exit(1);
}
