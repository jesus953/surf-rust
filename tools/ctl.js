// Envía órdenes al control de pruebas de la app (SURF_TEST_PORT).
// uso: node tools/ctl.js <puerto> '{"click":[100,200]}' '{"key":"ctrl+t"}' 'sleep 300' '{"shot":"C:\\ruta\\x.png"}' …
const net = require("net");
const [port, ...cmds] = process.argv.slice(2);
const s = net.connect(Number(port), "127.0.0.1");
let buf = "";
s.on("data", (d) => (buf += d));
s.on("error", (e) => { console.log("ERR", e.message); process.exit(1); });
(async () => {
  await new Promise((r) => s.on("connect", r));
  for (const c of cmds) {
    const m = /^sleep (\d+)$/.exec(c);
    if (m) { await new Promise((r) => setTimeout(r, Number(m[1]))); continue; }
    s.write(c + "\n");
    await new Promise((r) => setTimeout(r, 120));
  }
  await new Promise((r) => setTimeout(r, 200));
  console.log(buf.trim().split("\n").join(" "));
  s.end(); process.exit(0);
})();
