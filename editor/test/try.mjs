// Ayuda de desarrollo: node test/try.mjs <fixture.html> → resultado del viaje de ida y vuelta (con contexto).
import fs from 'node:fs';
import path from 'node:path';
import { launch } from './lib/browser.mjs';
const dist = path.resolve(import.meta.dirname, '../../app/assets/editor/index.html');
const b = await launch();
try {
  const p = await b.open(dist);
  await p.waitFor('!!window.surfEditor');
  await p.ev(fs.readFileSync(path.join(import.meta.dirname, 'lib/inpage.js'), 'utf8'));
  for (const f of process.argv.slice(2)) {
    const html = fs.readFileSync(f, 'utf8');
    const r = await p.ev(`surfTest.roundTrip(${JSON.stringify(html)}, {debug:true, returnOutput: ${process.env.OUT ? 'true' : 'false'}})`);
    console.log(f, JSON.stringify(r, null, 1));
  }
  console.log(p.logs.filter((l) => l.type !== 'log'));
} finally { await b.close(); }
