// Ayuda de desarrollo: lista las reglas del CSS original de Surf cuyo selector casa con una expresión.
// uso: node tools/css-grep.mjs <regex> [archivo.css ...]
import fs from 'node:fs';
import path from 'node:path';
import postcss from 'postcss';
const ASSETS = path.resolve(import.meta.dirname, '../../reference/app/out/renderer/assets');
const ORDER = ['index-4a017691.css','env-c2d90e2c.css','output-dfd9631e.css','index-47129009.css','ImportStepDescription-891dd969.css','output-e1b2e7f2.css','MarkdownRenderer-bd923f35.css','index-6fc7535d.css'];
const re = new RegExp(process.argv[2]);
const files = process.argv.length > 3 ? process.argv.slice(3) : ORDER;
for (const f of files) {
  const root = postcss.parse(fs.readFileSync(path.join(ASSETS, f), 'utf8'));
  root.walkRules((rule) => {
    if (!re.test(rule.selector)) return;
    let ctx = '';
    for (let p = rule.parent; p && p.type === 'atrule'; p = p.parent) ctx = `@${p.name} ${p.params} ` + ctx;
    const decls = rule.nodes.filter(n => n.type === 'decl').map(d => `${d.prop}:${d.value}${d.important ? '!important' : ''}`).join('; ');
    console.log(`[${f.slice(0, 14)}] ${ctx}${rule.selector} { ${decls} }`);
  });
}
