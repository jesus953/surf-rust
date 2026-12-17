// Comprueba que las notas REALES del perfil de Surf pasan por el editor sin perder nada.
// Lee una COPIA de la base de datos (nunca escribe en el perfil) y solo imprime nombres de etiquetas/atributos
// y recuentos: jamás el texto de las notas.
//   uso: node test/real-notes.mjs [carpeta sffs_backend]     (por defecto %LOCALAPPDATA%\Temp\s60\Surf\sffs_backend)
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { launch } from './lib/browser.mjs';

const backend = process.argv[2] || path.join(process.env.LOCALAPPDATA || '', 'Temp', 's60', 'Surf', 'sffs_backend');
const dbFile = path.join(backend, 'surf-0-01.sqlite');
if (!fs.existsSync(dbFile)) {
  console.log('No hay perfil de Surf en', backend, '— prueba omitida.');
  process.exit(0);
}
// copia de trabajo (con -wal/-shm) para no tocar el original
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'surf-notes-db-'));
for (const suffix of ['', '-wal', '-shm']) if (fs.existsSync(dbFile + suffix)) fs.copyFileSync(dbFile + suffix, path.join(tmp, 'db.sqlite' + suffix));
const db = new DatabaseSync(path.join(tmp, 'db.sqlite'));
const rows = db.prepare("select id, resource_path, deleted from resources where resource_type like 'application/vnd.space.document.space-note%'").all();
db.close();
fs.rmSync(tmp, { recursive: true, force: true });

const notes = [];
for (const row of rows) {
  const candidates = [path.join(backend, 'resources', row.id), path.join(backend, 'resources', path.basename(row.resource_path))];
  const file = candidates.find((f) => fs.existsSync(f));
  if (file) notes.push({ html: fs.readFileSync(file, 'utf8'), deleted: row.deleted });
}

const inpage = fs.readFileSync(path.join(import.meta.dirname, 'lib/inpage.js'), 'utf8');
const dist = path.resolve(import.meta.dirname, '../../app/assets/editor/index.html');
const browser = await launch();
let failed = 0;
try {
  const page = await browser.open(dist);
  await page.waitFor('!!window.surfEditor');
  await page.ev(inpage);
  const total = { tags: {}, attrs: {} };
  const add = (into, from) => { for (const [k, v] of Object.entries(from)) into[k] = (into[k] || 0) + v; };
  console.log(`Notas en la base de datos: ${rows.length} · con archivo: ${notes.length}`);
  let i = 0;
  for (const note of notes) {
    i++;
    const inv = await page.ev(`(() => { const v = surfTest.inventory(${JSON.stringify(note.html)}); return { tags: v.tags, attrs: v.attrs }; })()`);
    add(total.tags, inv.tags);
    add(total.attrs, inv.attrs);
    const r = await page.ev(`surfTest.roundTrip(${JSON.stringify(note.html)})`);
    // segunda pasada: una edición real (escribir y borrar una letra) no debe perder nada tampoco
    const edit = await page.ev(`(() => {
      const before = surfTest.inventory(surfEditor.getContent());
      const ed = surfEditor._editor;
      ed.chain().focus('end').insertContent('x').run();
      ed.commands.undo();
      const after = surfTest.inventory(surfEditor.getContent());
      const d = surfTest.diffCounts(before.tags, after.tags), a = surfTest.diffCounts(before.attrs, after.attrs);
      return { lostTags: d.lost, lostAttrs: a.lost, textDelta: after.text - before.text };
    })()`);
    // tercera pasada: escribir una marca en muchos puntos repartidos por la nota; quitando la marca del HTML
    // guardado tiene que quedar EXACTAMENTE el original (editar en un sitio no toca nada más).
    const local = await page.ev(`(() => {
      const original = ${JSON.stringify(note.html)};
      surfEditor.setContent(original, { noteId: 'local' });
      const ed = surfEditor._editor;
      const mark = String.fromCharCode(0xE000);
      const spots = [];
      ed.state.doc.descendants((node, pos) => { if (node.isTextblock && node.type.spec.code !== true) spots.push(pos + 1 + Math.floor(node.content.size / 2)); });
      const step = Math.max(1, Math.floor(spots.length / 40));
      let tried = 0, exact = 0, trailing = 0;
      for (let i = 0; i < spots.length; i += step) {
        surfEditor.setContent(original, { noteId: 'local' });
        const okInsert = ed.chain().insertContentAt(spots[i], mark).run();
        if (!okInsert) continue;
        tried++;
        const out = surfEditor.getContent();
        const clean = out.split(mark).join('');
        if (clean === original) exact++;
        // Escribir en el párrafo vacío final hace que aparezca otro detrás (igual que en Surf): es lo único permitido.
        else if (clean.replace(/<p data-uuid="[0-9a-f-]{36}"><\\/p>$/, '') === original) { exact++; trailing++; }
      }
      return { textblocks: spots.length, tried, exact, trailing };
    })()`);
    if (local.tried !== local.exact) failed++;
    console.log(`           edición local en ${local.tried} puntos (de ${local.textblocks} bloques de texto): ${local.exact} dejan el resto del HTML exactamente igual${local.trailing ? ` (${local.trailing} añade además el párrafo vacío final, como Surf)` : ''}`);
    const ok = r.identical && !Object.keys(edit.lostTags).length && !Object.keys(edit.lostAttrs).length && edit.textDelta === 0;
    if (!ok) failed++;
    console.log(
      `  nota ${i}: ${r.bytesIn} bytes · ${r.elementsIn} elementos · ${r.attributesIn} atributos · texto ${r.textIn} → ` +
      `${r.identical ? 'IDÉNTICA byte a byte' : 'DISTINTA (primer byte distinto: ' + r.firstDiff + ')'}` +
      (r.identical ? '' : ` · perdido: ${JSON.stringify(r.lostTags)} ${JSON.stringify(r.lostAttrs)} · valores cambiados: ${JSON.stringify(r.changedValueNames)} ${JSON.stringify(r.tableStyles)} · texto ${r.textOut - r.textIn}`) +
      ` · tras editar+deshacer: ${Object.keys(edit.lostTags).length + Object.keys(edit.lostAttrs).length === 0 && edit.textDelta === 0 ? 'sin pérdidas' : 'PÉRDIDAS ' + JSON.stringify(edit)}`,
    );
  }
  const sorted = (o) => Object.entries(o).sort((a, b) => a[0].localeCompare(b[0])).map(([k, v]) => `${k} ${v}`).join(' · ');
  console.log('\nInventario de las notas reales (nombre y nº de apariciones):');
  console.log('  etiquetas:', sorted(total.tags));
  console.log('  atributos:', sorted(total.attrs));
  const errors = page.logs.filter((l) => l.type === 'exception' || l.type === 'error');
  if (errors.length) { failed++; console.log('Errores de la página:', errors.length); }
  console.log(failed ? `\nFALLO: ${failed} nota(s) con diferencias` : `\nOK: ${notes.length}/${notes.length} notas idénticas tras cargar → guardar`);
} finally {
  await browser.close();
}
process.exit(failed ? 1 : 0);
