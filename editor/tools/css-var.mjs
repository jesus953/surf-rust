// Ayuda de desarrollo: dónde se define una variable CSS en el CSS original de Surf.
// uso: node tools/css-var.mjs --color-text [--otra ...]
import fs from 'node:fs';
import path from 'node:path';
import postcss from 'postcss';
const ASSETS = path.resolve(import.meta.dirname, '../../reference/app/out/renderer/assets');
const ORDER = ['index-4a017691.css','env-c2d90e2c.css','output-dfd9631e.css','index-47129009.css','ImportStepDescription-891dd969.css','output-e1b2e7f2.css','MarkdownRenderer-bd923f35.css','index-6fc7535d.css'];
const want = new Set(process.argv.slice(2));
for (const f of ORDER) {
  const root = postcss.parse(fs.readFileSync(path.join(ASSETS, f), 'utf8'));
  root.walkDecls((d) => {
    if (!want.has(d.prop)) return;
    let ctx = '';
    for (let p = d.parent.parent; p && p.type === 'atrule'; p = p.parent) ctx = `@${p.name} ${p.params} ` + ctx;
    console.log(`[${f.slice(0, 14)}] ${ctx}${d.parent.selector} { ${d.prop}:${d.value} }`);
  });
}
