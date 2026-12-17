// Exporta de la IndexedDB de Surf (HorizonDatabase) los almacenes que no están en la SQLite: desktop, tabs, etc.
// uso: node export-idb.js <puerto> <salida.json>
const fs = require("fs"); const [port, out] = process.argv.slice(2);
const IN_PAGE = async function () {
  const db = await new Promise((res, rej) => { const r = indexedDB.open("HorizonDatabase"); r.onsuccess = () => res(r.result); r.onerror = () => rej(r.error); });
  const result = { version: db.version, stores: {} };
  for (const name of db.objectStoreNames) {
    result.stores[name] = await new Promise((res) => { const q = db.transaction(name).objectStore(name).getAll(); q.onsuccess = () => res(q.result); q.onerror = () => res({ error: String(q.error) }); });
  }
  const ls = {}; for (let i = 0; i < localStorage.length; i++) { const k = localStorage.key(i); ls[k] = localStorage.getItem(k); }
  result.localStorage = ls;
  return JSON.stringify(result, (k, v) => (v instanceof Date ? v.toISOString() : v));
};
(async () => {
  const list = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
  const t = list.find((x) => x.type === "page" && x.url.includes("index.html")); if (!t) { console.log("no index.html"); process.exit(1); }
  const ws = new WebSocket(t.webSocketDebuggerUrl); await new Promise((r) => (ws.onopen = r));
  ws.onmessage = (m) => { const d = JSON.parse(m.data); if (d.id !== 1) return; const v = d.result && d.result.result && d.result.result.value; if (!v) { console.log(JSON.stringify(d).slice(0, 300)); process.exit(1); }
    fs.writeFileSync(out, v); const j = JSON.parse(v); console.log("version", j.version, Object.entries(j.stores).map(([k, a]) => k + ":" + (Array.isArray(a) ? a.length : "err")).join(" "), "| localStorage", Object.keys(j.localStorage).length); process.exit(0); };
  ws.send(JSON.stringify({ id: 1, method: "Runtime.evaluate", params: { expression: `(${IN_PAGE.toString()})()`, awaitPromise: true, returnByValue: true } }));
  setTimeout(() => { console.log("timeout"); process.exit(2); }, 30000);
})();
