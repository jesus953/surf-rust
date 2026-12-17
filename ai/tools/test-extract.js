// Prueba de assets/extract/page-extract.js en jsdom. uso: node test-extract.js <carpeta assets/extract> <node_modules con jsdom>
const fs = require("fs"), path = require("path");
const [dir, nm] = process.argv.slice(2);
const { JSDOM } = require(path.join(nm, "jsdom"));
const read = (f) => fs.readFileSync(path.join(dir, f), "utf8");
const script = read("page-extract.js")
  .replace("/*__SURF_READABILITY__*/", read("readability.js") + "\n" + read("readability-readerable.js") + "\n")
  .replace("/*__SURF_OPTS__*/ { includeHtml: false, maxChars: 400000 }", JSON.stringify({ includeHtml: true, maxChars: 1000 }));
const para = (n) => Array.from({ length: n }, (_, i) => `<p>Este es el párrafo ${i} del artículo sobre la paella valenciana, que lleva arroz, pollo, conejo, judía verde y garrofó, cocinado en una paellera ancha y poco profunda.</p>`).join("");
const article = `<!doctype html><html lang="es"><head><title>La paella | Cocina</title>
<meta property="og:title" content="La paella valenciana"><meta name="description" content="Todo sobre la paella">
<meta property="og:site_name" content="Cocina"><meta property="article:published_time" content="2026-01-02T10:00:00Z">
<meta property="article:tag" content="arroz"><link rel="icon" href="/fav.ico"></head>
<body><nav>Menú Inicio Contacto</nav><article><h1>La paella valenciana</h1><p class="byline">Por Ana</p>${para(12)}</article><footer>pie</footer></body></html>`;
const link = `<!doctype html><html><head><title>Panel</title></head><body><div><button>Entrar</button><span>Hola</span></div></body></html>`;
let fails = 0;
const check = (c, m) => { if (!c) { fails++; console.error("FALLO:", m); } };
for (const [name, html] of [["article", article], ["link", link]]) {
  const dom = new JSDOM(html, { url: "https://cocina.example/paella", runScripts: "outside-only" });
  // innerText no existe en jsdom: se aproxima con textContent.
  Object.defineProperty(dom.window.HTMLElement.prototype, "innerText", { get() { return this.textContent; } });
  dom.window.module = { exports: "de la página" };
  const r = dom.window.eval(script);
  const j = JSON.parse(JSON.stringify(r));
  console.log(name, j.kind, j.readerable, JSON.stringify(j.data.title), j.data.content_plain.length, j.truncated, JSON.stringify(j.metadata.icon));
  check(dom.window.module.exports === "de la página", "Readability tocó module de la página");
  check(typeof dom.window.Readability === "undefined", "Readability quedó global");
  if (name === "article") {
    check(j.kind === "article" && j.readerable, "debería ser artículo");
    check(j.data.title === "La paella valenciana", "título");
    check(j.data.site_name === "Cocina" && j.metadata.keywords[0] === "arroz", "metadatos");
    check(j.metadata.icon === "https://cocina.example/fav.ico", "icono absoluto");
    check(!j.data.content_plain.includes("Menú Inicio"), "Readability debía quitar la navegación");
    check(j.data.content_plain.length === 1000 && j.truncated, "corte en maxChars");
    check(typeof j.data.content_html === "string", "html incluido");
    check(j.lang === "es" && j.metadata.date_published === "2026-01-02T10:00:00.000Z", "idioma y fecha");
  } else {
    check(j.kind === "link" && !j.readerable, "debería ser enlace");
    check(j.data.content_plain.includes("Hola"), "texto visible");
    check(j.data.site_name === "cocina.example", "proveedor = host");
  }
}
// youtube-tracks.js
const yt = new JSDOM(`<html><body></body></html>`, { url: "https://www.youtube.com/watch?v=abcdefghijk", runScripts: "outside-only" });
yt.window.ytInitialPlayerResponse = { videoDetails: { videoId: "abcdefghijk", title: "V" }, captions: { playerCaptionsTracklistRenderer: { captionTracks: [{ baseUrl: "https://www.youtube.com/api/timedtext?v=1", languageCode: "es", name: { simpleText: "Español" } }] } } };
const tr = JSON.parse(JSON.stringify(yt.window.eval(read("youtube-tracks.js"))));
console.log("tracks", JSON.stringify(tr));
check(tr.video_id === "abcdefghijk" && tr.tracks[0].language_code === "es" && tr.tracks[0].name === "Español", "pistas");
const ye = JSON.parse(JSON.stringify(yt.window.eval(script)));
check(ye.kind === "youtube" && ye.youtube.video_id === "abcdefghijk", "página de YouTube");
console.log(fails ? `${fails} fallos` : "todo bien");
process.exit(fails ? 1 : 0);
