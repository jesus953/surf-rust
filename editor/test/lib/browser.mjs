// Navegador sin ventana para las pruebas: Microsoft Edge (mismo motor que WebView2) por CDP. Sin red.
// Se cierra con Browser.close (nunca matando procesos) y usa un perfil temporal propio.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const CANDIDATES = [
  process.env.SURF_TEST_BROWSER,
  'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe',
  'C:/Program Files/Microsoft/Edge/Application/msedge.exe',
  'C:/Program Files/Google/Chrome/Application/chrome.exe',
  '/usr/bin/chromium',
  '/usr/bin/google-chrome',
].filter(Boolean);

export function findBrowser() {
  return CANDIDATES.find((p) => fs.existsSync(p)) || null;
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export async function launch({ width = 577, height = 1346, port = 9400 + Math.floor(Math.random() * 400) } = {}) {
  const exe = findBrowser();
  if (!exe) throw new Error('No hay navegador Chromium para las pruebas (define SURF_TEST_BROWSER)');
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'surf-editor-test-'));
  const child = spawn(exe, [
    '--headless=new', `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`, '--no-first-run', '--no-default-browser-check',
    '--disable-extensions', '--disable-sync', '--disable-background-networking', '--disable-component-update',
    '--force-device-scale-factor=1', `--window-size=${width},${height}`, '--allow-file-access-from-files', 'about:blank',
  ], { stdio: 'ignore' });
  let version = null;
  for (let i = 0; i < 100 && !version; i++) {
    await sleep(100);
    try {
      version = await (await fetch(`http://127.0.0.1:${port}/json/version`)).json();
    } catch { /* aún arrancando */ }
  }
  if (!version) throw new Error('El navegador de pruebas no arrancó');

  async function open(target) {
    const url = /^[a-z]+:/i.test(target) && !/^[a-z]:[\\/]/i.test(target) ? target : pathToFileURL(target).href;
    const info = await (await fetch(`http://127.0.0.1:${port}/json/new?${encodeURIComponent(url)}`, { method: 'PUT' })).json();
    const ws = new WebSocket(info.webSocketDebuggerUrl);
    await new Promise((res, rej) => { ws.onopen = res; ws.onerror = () => rej(new Error('ws')); });
    let id = 0;
    const pending = new Map();
    const logs = [];
    ws.onmessage = (m) => {
      const d = JSON.parse(m.data);
      if (d.id && pending.has(d.id)) {
        const [res, rej] = pending.get(d.id);
        pending.delete(d.id);
        d.error ? rej(new Error(JSON.stringify(d.error))) : res(d.result);
      } else if (d.method === 'Runtime.consoleAPICalled') logs.push({ type: d.params.type, text: d.params.args.map((a) => a.value ?? a.description ?? '').join(' ') });
      else if (d.method === 'Runtime.exceptionThrown') logs.push({ type: 'exception', text: d.params.exceptionDetails.exception?.description || d.params.exceptionDetails.text });
    };
    const send = (method, params = {}) => new Promise((res, rej) => {
      const i = ++id;
      pending.set(i, [res, rej]);
      ws.send(JSON.stringify({ id: i, method, params }));
      setTimeout(() => pending.has(i) && (pending.delete(i), rej(new Error('timeout ' + method))), 30000);
    });
    await send('Runtime.enable');
    await send('Page.enable');
    // el modo sin ventana oculta las barras de desplazamiento; en WebView2 ocupan sus 6 px
    await send('Emulation.setScrollbarsHidden', { hidden: false }).catch(() => {});
    await send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });
    const ev = async (expression) => {
      const r = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true, userGesture: true });
      if (r.exceptionDetails) throw new Error('JS: ' + (r.exceptionDetails.exception?.description || r.exceptionDetails.text));
      return r.result.value;
    };
    const waitFor = async (expression, ms = 8000) => {
      const t0 = Date.now();
      while (Date.now() - t0 < ms) {
        if (await ev(expression).catch(() => false)) return true;
        await sleep(50);
      }
      throw new Error('waitFor: ' + expression);
    };
    const screenshot = async (file, clip) => {
      const r = await send('Page.captureScreenshot', { format: 'png', ...(clip ? { clip: { ...clip, scale: 1 } } : {}), captureBeyondViewport: false });
      fs.writeFileSync(file, Buffer.from(r.data, 'base64'));
    };
    const key = async (keyName, { ctrl = false, shift = false, alt = false, text } = {}) => {
      // Signos (# . / ! …): su código ASCII coincide con teclas de control (35 = Fin, 46 = Supr), así que van como carácter.
      if (keyName.length === 1 && !/[a-z0-9 ]/i.test(keyName) && !ctrl && !alt) return send('Input.dispatchKeyEvent', { type: 'char', text: keyName, key: keyName, unmodifiedText: keyName });
      const VK = { Enter: 13, Escape: 27, Tab: 9, Backspace: 8, ArrowDown: 40, ArrowUp: 38, ArrowLeft: 37, ArrowRight: 39, ' ': 32 };
      const vk = VK[keyName] ?? keyName.toUpperCase().charCodeAt(0);
      const modifiers = (alt ? 1 : 0) | (ctrl ? 2 : 0) | (shift ? 8 : 0);
      const code = VK[keyName] ? (keyName === ' ' ? 'Space' : keyName) : /[0-9]/.test(keyName) ? `Digit${keyName}` : `Key${keyName.toUpperCase()}`;
      const base = { modifiers, key: keyName, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk };
      const t = text ?? (keyName === 'Enter' ? '\r' : keyName.length === 1 && !ctrl && !alt ? keyName : undefined);
      await send('Input.dispatchKeyEvent', { type: t ? 'keyDown' : 'rawKeyDown', ...base, ...(t ? { text: t } : {}) });
      await send('Input.dispatchKeyEvent', { type: 'keyUp', ...base });
    };
    const type = async (text) => { for (const ch of text) await key(ch); };
    const mouse = async (type, x, y, extra = {}) => send('Input.dispatchMouseEvent', { type, x, y, button: 'none', buttons: 0, ...extra });
    const click = async (x, y, extra = {}) => {
      await mouse('mouseMoved', x, y);
      await mouse('mousePressed', x, y, { button: 'left', buttons: 1, clickCount: 1, ...extra });
      await mouse('mouseReleased', x, y, { button: 'left', buttons: 0, clickCount: 1, ...extra });
    };
    return { send, ev, waitFor, screenshot, key, type, mouse, click, logs, sleep, close: () => ws.close() };
  }

  async function close() {
    try {
      const ws = new WebSocket(version.webSocketDebuggerUrl);
      await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej; });
      ws.send(JSON.stringify({ id: 1, method: 'Browser.close' }));
      await new Promise((res) => { child.once('exit', res); setTimeout(res, 4000); });
    } catch { /* ya cerrado */ }
    for (let i = 0; i < 10; i++) {
      try { fs.rmSync(profile, { recursive: true, force: true }); break; } catch { await sleep(200); }
    }
  }
  return { open, close, port };
}
