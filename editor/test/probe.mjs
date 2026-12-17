// ayuda de desarrollo: node test/probe.mjs <fixture|-> "<expresión JS>" [--theme x] [--shot f.png] [--h 900]
import fs from 'node:fs';
import path from 'node:path';
import { launch } from './lib/browser.mjs';
const here = import.meta.dirname;
const args = process.argv.slice(2);
const opt = (n, d) => { const i = args.indexOf('--' + n); return i >= 0 ? args[i + 1] : d; };
const dist = path.resolve(here, '../../app/assets/editor/index.html');
const browser = await launch({ width: 577, height: +opt('h', 1254) });
try {
  const page = await browser.open(dist);
  await page.waitFor('!!window.surfEditor');
  if (args[0] && args[0] !== '-') {
    const html = fs.readFileSync(args[0], 'utf8');
    await page.ev(`surfEditor.setContent(${JSON.stringify(html)})`);
  }
  if (opt('theme')) await page.ev(`surfEditor.setTheme(${JSON.stringify(opt('theme'))})`);
  await page.ev(`document.fonts.ready.then(() => new Promise(r => setTimeout(r, 250)))`);
  const r = await page.ev(args[1] || '1');
  console.log(typeof r === 'string' ? r : JSON.stringify(r, null, 1));
  if (opt('shot')) await page.screenshot(opt('shot'));
  const errs = page.logs.filter((l) => l.type === 'exception' || l.type === 'error');
  if (errs.length) console.log('ERRORES', errs.map((e) => e.text.slice(0, 300)));
} finally { await browser.close(); }
