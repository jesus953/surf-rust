// Ayuda de desarrollo: capturas del banco de pruebas en varios temas.
//   node test/shots.mjs <carpeta de salida> [tema,tema…] [nombre de la nota de ejemplo]
import path from 'node:path';
import fs from 'node:fs';
import { pathToFileURL } from 'node:url';
import { launch } from './lib/browser.mjs';
const outDir = path.resolve(process.argv[2] || '.');
const themes = (process.argv[3] || 'default-light,default-dark,glass,glass-dark,glass1,glass1-dark').split(',');
const sample = process.argv[4] || 'Tipografía (nota 06c)';
fs.mkdirSync(outDir, { recursive: true });
const browser = await launch({ width: 1180, height: 1000 });
try {
  for (const theme of themes) {
    const page = await browser.open(pathToFileURL(path.resolve(import.meta.dirname, 'harness.html')).href + `?theme=${theme}&sample=${encodeURIComponent(sample)}`);
    await page.waitFor(`document.getElementById('status').textContent.includes('Cargada')`, 10000).catch(async () => console.log('  estado:', await page.ev(`document.getElementById('status').textContent`), page.logs.slice(0, 5)));
    await page.sleep(500);
    const file = path.join(outDir, `harness-${theme}.png`);
    await page.screenshot(file);
    console.log(file, '·', await page.ev(`document.getElementById('status').textContent.slice(0, 80)`));
    const errs = page.logs.filter((l) => l.type === 'exception' || l.type === 'error');
    if (errs.length) console.log('  errores:', errs.map((e) => e.text.slice(0, 200)));
  }
} finally {
  await browser.close();
}
