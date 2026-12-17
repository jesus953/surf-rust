// Textos del editor. Las claves son los textos originales de Surf (inglés); la tabla ES es la de Surf
// (reference/app/out/renderer/surf-i18n.js). Lo que el parche de Surf no traduce se deja igual que en la
// aplicación real (p. ej. «Blockquote»), salvo los textos de dentro del editor (marcadores de posición), que la
// aplicación real enseña en inglés porque su traductor no entra en el editor: aquí salen en español por defecto
// y vuelven al original con setLocale('en').
const ES = {
  'Ask Surf...': 'Pregunta a Surf...',
  'Get Suggestions': 'Obtener sugerencias',
  'Mention Context': 'Mencionar contexto',
  'Plain Text': 'Texto sin formato',
  'Heading 1': 'Título 1',
  'Heading 2': 'Título 2',
  'Heading 3': 'Título 3',
  'Bulleted List': 'Lista con viñetas',
  'Numbered List': 'Lista numerada',
  'To-Do List': 'Lista de tareas',
  'Toggle List': 'Alternar lista',
  Table: 'Tabla',
  'Code Block': 'Bloque de código',
  Divider: 'Separador',
  'Smart Note': 'Nota inteligente',
  'Basic Elements': 'Elementos básicos',
  'Nothing found': 'No se ha encontrado nada',
  'Add row': 'Añadir fila',
  'Add column': 'Añadir columna',
  'Remove row': 'Quitar fila',
  'Remove column': 'Quitar columna',
  'Ask Surf or start writing a note (esc) …': 'Pregunta a Surf o empieza a escribir una nota (esc) …',
  'Start writing a note…': 'Empieza a escribir una nota…',
  "Write or type '/' for options…": "Escribe o pulsa '/' para ver opciones…",
  'filter or search stuff…': 'filtra o busca en Mis cosas…',
  'Enter a URL or search your stuff': 'Escribe una URL o busca en Mis cosas',
  // No están en la tabla de Surf (en la aplicación real salen en inglés); traducción propia:
  'Write or type / for commands…': 'Escribe o pulsa / para ver comandos…',
  Toggle: 'Desplegable',
  'Toggle list': 'Lista desplegable',
};

let locale = 'es';
const overrides = {};

export function setLocale(lang) {
  locale = lang === 'en' ? 'en' : 'es';
  return locale;
}
export const getLocale = () => locale;
/** Sustituye textos concretos (clave = texto original en inglés). */
export function setStrings(map) {
  Object.assign(overrides, map || {});
}
export function t(key) {
  if (overrides[key] != null) return overrides[key];
  return locale === 'es' && ES[key] != null ? ES[key] : key;
}
