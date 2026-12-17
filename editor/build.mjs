// Construye el paquete del editor en ../app/assets/editor: index.html, editor.js, editor.css y fonts/.
// uso: npm run build   (añade --watch para reconstruir al guardar; --no-minify para depurar)
import { build, context } from 'esbuild';
import fs from 'node:fs';
import path from 'node:path';

const here = import.meta.dirname;
const out = path.resolve(here, '../app/assets/editor');
const watch = process.argv.includes('--watch');
const minify = !process.argv.includes('--no-minify');

fs.mkdirSync(path.join(out, 'fonts'), { recursive: true });

const options = {
  entryPoints: { editor: path.join(here, 'src/main.js') },
  outdir: out,
  bundle: true,
  format: 'iife',
  target: ['chrome120'],
  minify,
  legalComments: 'none',
  sourcemap: false,
  logLevel: 'info',
  metafile: true,
  // Las fuentes se copian aparte; el CSS las referencia como ./fonts/…
  external: ['./fonts/*'],
  define: { 'process.env.NODE_ENV': '"production"' },
};

function copyStatic() {
  fs.copyFileSync(path.join(here, 'src/index.html'), path.join(out, 'index.html'));
  const fonts = [
    ['Inter-VariableFont_opsz_wght-0be2399e.ttf', 'Inter-Variable.ttf'],
    ['InterVariable-Italic-d6f1f6a1.ttf', 'Inter-Variable-Italic.ttf'],
  ];
  const assets = path.resolve(here, '../reference/app/out/renderer/assets');
  for (const [src, dst] of fonts) {
    const from = path.join(assets, src);
    const to = path.join(out, 'fonts', dst);
    if (fs.existsSync(from)) fs.copyFileSync(from, to);
    else if (!fs.existsSync(to)) console.warn('AVISO: falta la fuente', from);
  }
}

/** Las notas de ejemplo del arnés (test/harness.html) salen de los fixtures: file:// no deja leerlos con fetch. */
function writeHarnessSamples() {
  const dir = path.join(here, 'test/fixtures');
  const names = { 'surf-typography.html': 'Tipografía (nota 06c)', 'surf-ai.html': 'Respuesta de IA y tablas', 'surf-nodes.html': 'Nodos propios de Surf', 'preserve.html': 'HTML desconocido (preserve)' };
  const samples = {};
  for (const f of Object.keys(names)) if (fs.existsSync(path.join(dir, f))) samples[names[f]] = fs.readFileSync(path.join(dir, f), 'utf8');
  fs.writeFileSync(path.join(here, 'test/harness-samples.js'), `// GENERADO por build.mjs a partir de test/fixtures/*.html — no editar.\nwindow.SURF_SAMPLES = ${JSON.stringify(samples, null, 1)};\n`);
}
writeHarnessSamples();

if (watch) {
  const ctx = await context(options);
  copyStatic();
  await ctx.watch();
  console.log('observando cambios…');
} else {
  const result = await build(options);
  copyStatic();
  const size = (f) => fs.statSync(path.join(out, f)).size;
  const js = size('editor.js'), css = size('editor.css'), html = size('index.html');
  console.log(`editor.js ${(js / 1024).toFixed(1)} KB · editor.css ${(css / 1024).toFixed(1)} KB · index.html ${(html / 1024).toFixed(1)} KB · total sin fuentes ${((js + css + html) / 1024).toFixed(1)} KB`);
  fs.writeFileSync(path.join(here, 'build-meta.json'), JSON.stringify(result.metafile));
}
