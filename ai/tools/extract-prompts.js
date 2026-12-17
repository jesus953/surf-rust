// Extrae los prompts de Surf 0.5.18 a assets/prompts/*.txt (texto literal, sin tocar).
// Fuentes:
//   - reference/read/main.read.js y shared.read.js (JS legible del renderer)
//   - el chunk index-61d50517.js desofuscado con tools/deob.js (argumento --index)
//   - el addon nativo @horizon/backend/index.node (argumento --node), que es quien monta el chat
// uso: node tools/extract-prompts.js --node <index.node> --index <index.read.js> [--ref <carpeta reference>]
const fs = require("fs"), path = require("path");
const arg = (n, d) => { const i = process.argv.indexOf(n); return i > 0 ? process.argv[i + 1] : d; };
const REF = arg("--ref", path.join(__dirname, "..", "..", "reference"));
const OUT = path.join(__dirname, "..", "assets", "prompts");
const rows = [];
const save = (name, text, src, off) => {
  fs.writeFileSync(path.join(OUT, name + ".txt"), text);
  rows.push(`| \`${name}.txt\` | ${src} | ${off} | ${text.length} |`);
};

// Literal de cadena JS que empieza en `pos` (comilla incluida). Sin eval.
function jsString(s, pos) {
  const q = s[pos]; let i = pos + 1;
  while (i < s.length) { if (s[i] === "\\") i += 2; else if (s[i] === q) break; else i++; }
  const raw = s.slice(pos + 1, i);
  if (q === '"') return JSON.parse('"' + raw + '"');
  return raw.replace(/\\([\\`$nrt])/g, (_, c) => ({ n: "\n", r: "\r", t: "\t" }[c] || c));
}
function fromJs(file, label, specs) {
  const s = fs.readFileSync(file, "utf8");
  for (const [name, ident, starts] of specs) {
    const re = new RegExp("[,; ]" + ident.replace(/\$/g, "\\$") + "=([\"`])", "g");
    let m, done = false;
    while ((m = re.exec(s))) {
      const pos = m.index + m[0].length - 1;
      const text = jsString(s, pos);
      if (text.startsWith(starts)) { save(name, text, label, pos + 1); done = true; break; }
    }
    if (!done) { console.error("NO ENCONTRADO:", name, ident); process.exitCode = 1; }
  }
}
fromJs(path.join(REF, "read", "main.read.js"), "`reference/read/main.read.js`", [
  ["chat_mode_prompts", "qO", "You are a smart prompt classifier"],
  ["chat_mode_note", "BO", "You are a smart prompt classifier"],
  ["page_prompts_generator", "UO", "You are a smart prompt generator"],
  ["note_prompts_generator", "zO", "You are part of a"],
  ["rewrite", "HO", "Rewrite the following text"],
  ["wikipedia_titles", "jO", "From the given user prompt"],
  ["filename_cleanup", "VO", "You are a concise filename generator"],
  ["history_search", "WO", "You are a browser history search assistant"],
]);
fromJs(path.join(REF, "read", "shared.read.js"), "`reference/read/shared.read.js`", [
  ["title_generator", "Pc", "You are a concise title generator"],
]);
const idx = arg("--index");
if (idx) fromJs(idx, "`index-61d50517.js` (desofuscado)", [
  ["inline_summarize", "Jhe", "You are a summarizer"],
  ["inline_explain", "Zhe", "Explain the following"],
  ["inline_translate", "epe", "Translate the following"],
  ["inline_grammar", "tpe", "Fix all grammar"],
  ["inline_transform_user", "xpe", "Answer the user's question"],
  ["page_summarize", "npe", "Generate a short summary"],
  ["page_toc", "rpe", "Generate a table of contents"],
  ["page_translate", "ipe", "Translate the following text into English"],
  ["text_summarizer", "Cwe", "You are a summarizer, summarize the text"],
]);

// Addon nativo: los prompts son literales de Rust seguidos; se cortan por su frase inicial.
const node = arg("--node");
if (node) {
  const b = fs.readFileSync(node);
  const cut = (name, start, end, endInclusive = true) => {
    const a = b.indexOf(start);
    if (a < 0) { console.error("NO ENCONTRADO (nativo):", name); process.exitCode = 1; return; }
    let e = b.indexOf(end, a);
    if (e < 0) { console.error("SIN FINAL (nativo):", name); process.exitCode = 1; return; }
    if (endInclusive) e += Buffer.byteLength(end);
    save(name, b.slice(a, e).toString("utf8"), "`@horizon/backend/index.node`", a);
  };
  cut("should_narrow_search", "You are a helpful assistant that is being used in a question answering pipeline", "The current date and time in UTC is: ");
  cut("needs_search_boolean", "Evaluate if this query needs a search for specific information.", "'what are the key points').");
  cut("create_app", "You are an AI that creates self-contained web applications called", "- Current date/time: ");
  cut("general_chat", "You are a Q&A expert system who also knows how to code.", "Here's the current date and time in UTC: ");
  cut("note_chat", "You are an AI assistant who helps users create documents.", "Current date/time (UTC): ");
  cut("context_chat", "You are a Q&A expert system. The user will provide a set of contexts and a query.", "The current date and time in UTC is: ");
  cut("sql_query_generator", "You are an AI language model that generates SQL queries based on natural language input.", "unless the query explicitly includes deleted resources.");
}
console.log("| Archivo | Fuente | Offset | Caracteres |\n|---|---|---|---|\n" + rows.join("\n"));
