# Editor de notas (paquete web para WebView2)

El editor de texto enriquecido de las notas es lo único de la interfaz que no es nativo: una página pequeña
(tiptap v2 / ProseMirror) que la aplicación aloja en un WebView2 hijo dentro del panel derecho de notas (577 px).
Reproduce el editor de Surf 0.5.18 —mismo esquema, mismo CSS, mismos menús— y **carga y guarda las notas que ya
existen sin perder nada**.

```
editor/
  src/                fuentes (JS + CSS)
    main.js           puente con el anfitrión: window.surfEditor + eventos
    editor.js         lista de extensiones de tiptap (la de Surf, función EEe de su bundle)
    schema/           nodos propios de Surf, details, UniqueID y el mecanismo «preserve»
    plugins.js        línea activa/campo de chat, párrafo final, tirador, botones de tabla, enlaces, pegado, teclado
    menus.js          menú «/» y burbuja de formato
    i18n.js, icons.js textos (es/en) e iconos sacados de Surf
    surf.generated.css  CSS de Surf filtrado (lo genera tools/extract-css.mjs; no editar a mano)
    host.css          lo poco que es nuestro: fondo transparente, barras de desplazamiento, vistas de relleno
    index.html        esqueleto con la misma cadena de clases que el panel de Surf
  tools/extract-css.mjs  extrae del CSS de Surf solo las reglas que afectan al editor
  build.mjs           esbuild → ../app/assets/editor/
  test/               pruebas automáticas, fixtures y banco de pruebas manual (harness.html)
```

Salida de la compilación, en `app/assets/editor/` (lo único que este proyecto escribe bajo `app/`):
`index.html`, `editor.js`, `editor.css`, `fonts/Inter-Variable.ttf`, `fonts/Inter-Variable-Italic.ttf`.
Funciona sin red desde `file://` o desde un esquema propio; todas las rutas son relativas.

Tamaño: `editor.js` 628 KB + `editor.css` 78 KB + `index.html` 1,5 KB = **707 KB** sin fuentes
(las dos Inter variables de Surf suman 1,7 MB más).

## Compilar y probar

```
npm install          # una vez (tiptap 2.27, prosemirror, lowlight, esbuild, postcss)
npm run build        # → ../app/assets/editor/  (y test/harness-samples.js)
npm run watch        # reconstruye al guardar
npm run css          # regenera src/surf.generated.css desde reference/app/out/renderer/assets (solo si cambia Surf)
npm test             # 157 comprobaciones en Edge sin ventana (el mismo motor que WebView2)
npm run test:real    # ida y vuelta de las notas reales del perfil copiado; imprime solo recuentos
npm run test:geometry  # posiciones y estilos frente al volcado reference/dumps/06c-note-typography.json
```

Banco de pruebas manual: abrir `test/harness.html` en Edge o Chrome (doble clic). Carga el editor compilado en un
marco de 577 px sobre un fondo de colores, con botones para cada tema, notas de ejemplo con todos los tipos de
nodo, la API y el registro de eventos.

Las pruebas necesitan Edge o Chrome instalados (`SURF_TEST_BROWSER` para indicar otra ruta); si no hay, se omiten.
Arrancan un navegador sin ventana con un perfil temporal y lo cierran al acabar.

## Puente con el anfitrión

La página define `window.surfEditor` y avisa con mensajes JSON (cadenas) por, en este orden:
`window.ipc.postMessage(json)` (wry) → `window.chrome.webview.postMessage(json)` → `console.log(json)`.

### Métodos

| Método | Qué hace |
| --- | --- |
| `setContent(html, {noteId})` | Carga una nota tal cual se guardó. No emite `change`. Empieza un historial de deshacer nuevo y sube el desplazamiento (salvo `{keepScroll:true}`). Si había un cambio pendiente de la nota anterior, lo envía antes con su `noteId`. |
| `getContent()` | HTML listo para guardar. Tras `setContent` sin ediciones devuelve exactamente lo cargado. |
| `setTheme(nombre, {dark?, vars?})` | Cambia el tema sin recargar (ver «Temas»). Devuelve el tema aplicado. |
| `setCssVars({'--contrast-color': …})` | Variables de color que Surf calcula del fondo de escritorio. |
| `setEditable(bool)` | Solo lectura: no se puede escribir y se ocultan tirador y botones de tabla. |
| `focus(pos?)` / `blur()` | `pos`: `'start'`, `'end'`, número o nada (donde estaba). |
| `insertText(texto)` | Inserta texto plano en el cursor; los saltos de línea crean párrafos. |
| `insertHTML(html, {at?})` | Inserta HTML en el cursor, en `{at:'end'}` o en una posición. Lo que el esquema no conoce se descarta, como al pegar en Surf. |
| `setResourceBase(prefijo)` | Prefijo con el que se piden las imágenes `surf://resource/<id>` (p. ej. `https://surf.resource/`). El HTML guardado conserva `surf://resource/<id>`. |
| `scrollToTop()` | |
| `flush()` | Envía ya el `change` pendiente. Llamarlo antes de cerrar el panel o la ventana. |
| `isEmpty()`, `getText()`, `getTitleSuggestion()` | Utilidades. La última devuelve el primer texto de la nota por si se quiere proponer título. |
| `setLocale('es'｜'en')`, `setStrings({…})` | Idioma de marcadores y menús (por defecto `es`). |
| `setOptions({ai, forwardKeys})` | `ai:true` activa los gestos de «preguntar a Surf» (ver «Comportamiento»). `forwardKeys` sustituye la lista de teclas que se reenvían. |
| `generationStart({id, prompt, showPrompt, loadingText, autoScroll})` | Respuesta de la IA (como `EditorAIGeneration` de Surf): inserta `<generation data-status="initializing">` con `<prompt>` (si `showPrompt`), `<output>` vacío y `<loading>` al final de la nota, delante del párrafo vacío de cola. |
| `generationUpdate(id, {status?, loadingText?, html?})` | Estado, texto del indicador y contenido de `<output>` (el HTML se lee con `DOMParser`, documento inerte, y pasa por el esquema). Sin historial de deshacer. |
| `generationEnd(id, 'completed'｜'failed')` | Quita el indicador; con `failed` también la respuesta (Surf: `D0`). |
| `generationRemove(id)`, `generationHTML(id)` | Quitar el bloque entero; HTML guardable del bloque. Todas devuelven `false`/`null` si el id no está. |

También admite `?theme=<nombre>&lang=<es|en>` en la URL para arrancar ya con tema e idioma.

### Eventos

| Mensaje | Cuándo |
| --- | --- |
| `{type:"ready", version}` | La página está lista para recibir llamadas. |
| `{type:"change", noteId, html}` | 400 ms después de la última edición, y de inmediato al perder el foco, al ocultarse la página o al cargar otra nota. Nunca por un `setContent`. |
| `{type:"focus"}` / `{type:"blur"}` | El `change` pendiente sale antes que `blur`. |
| `{type:"open-link", url, newTab, background, action, resourceId}` | Clic en un enlace. La página nunca navega. `action` sigue la lógica de Surf: `current-tab` (clic: pestaña nueva en primer plano), `new-tab` (Ctrl+clic: en segundo plano, `background:true`), `preview` (Mayús+clic), `details` (Alt+clic). `resourceId` viene relleno en los enlaces `surf://resource/<id>`. Los enlaces `javascript:` se ignoran. |
| `{type:"height", px}` | Altura del contenido, cuando cambia. |
| `{type:"key", key}` | Teclas de la aplicación que el editor no consume: `ctrl+e`, `ctrl+t`, `ctrl+l`, `ctrl+w`, `ctrl+o`, `ctrl+shift+b`, `ctrl+tab`, `ctrl+shift+tab`, y `escape` cuando no hay ningún menú abierto. También se anulan y reenvían los aceleradores del navegador que no deben actuar en el panel: `ctrl+r`, `ctrl+shift+r`, `f5`, `ctrl+p`, `ctrl+s`, `ctrl+f`, `ctrl+g`, `ctrl+n`, `ctrl+h`, `ctrl+j`, `ctrl+d`. |
| `{type:"chat-anchor", mode, firstLine, writeMode, empty, rect}` | Dónde pondría Surf el campo de chat de la nota (lo dibuja la parte nativa): `mode:"floaty"` = flotando tras la última línea (o bajo la línea activa si `firstLine`), `"bottom"` = pegado abajo porque el final de la nota no se ve. `rect` = `{top, left, width, lineTop, lineHeight}` en px de la página. |
| `{type:"ask", noteId, query, selection, firstLine}` | Solo con `ai:true`: el usuario pide a la IA (Intro en la primera línea, Ctrl+Intro, Alt+Intro o «/» → Ask Surf). |
| `{type:"suggestions", noteId}` | Solo con `ai:true`: espacio en una línea vacía o «/» → Get Suggestions. |
| `{type:"slash-command", id}` | Elemento del menú «/» que necesita al anfitrión (`mention-context`). |
| `{type:"node-click", node, data}` | Clic en un nodo de Surf (`resource`, `citation`, `button`…). |

No hay evento `title`: Surf no saca el título del contenido (es un campo aparte de los metadatos y, si acaso, lo
genera la IA).

### Notas para la parte nativa (wry / WebView2)

- Crear el WebView con fondo transparente. La página deja `html` y `body` transparentes siempre; en los temas
  normales pinta ella el color del panel de Surf y en los de cristal no pinta nada.
- Llamar a `setContent` solo después de `ready`, y a `flush()` antes de destruir el WebView.
- Guardar el `html` de cada `change` tal cual, en el archivo de la nota que diga su `noteId`.
- Pasar los colores del fondo de escritorio con `setCssVars` (`--contrast-color`, `--base-color`,
  `--base-color-hue`, `--base-color-saturation`). Si no se pasan, se usan los del Surf de referencia.
- Las teclas de la tabla de arriba llegan como `key`; conviene además desactivar los aceleradores propios de
  WebView2 (`AreBrowserAcceleratorKeysEnabled = false`) y decidir si se quiere su menú contextual.
- El tirador de arrastre usa arrastrar y soltar de HTML5. Según la documentación de wry/Tauri, en Windows eso no
  funciona si el WebView tiene activado el gestor de arrastre de archivos de wry; no se ha probado dentro de la
  aplicación.
- La esquina inferior izquierda se redondea con `--surf-panel-radius` (10,5 px por defecto).

## Temas

`setTheme('<preset>[-light|-dark]')`, sin recargar. Pone `data-preset` y `data-theme` en `<html>` y la clase `dark`
en `html`, `body` y `#app-contents` (como Surf).

| Nombre | Aspecto | Fondo de la página |
| --- | --- | --- |
| `default-light`, `default-dark` | Surf normal | El del panel de Surf: blanco / `#181818` sobre gray-900 |
| `glass`, `glass-dark` | Cristal 2 | Transparente |
| `glass1`, `glass1-dark` | Cristal 1 | Transparente |
| `oled`, `nothing`, `contrast` | Resto de preajustes de `spec/css/12-theme-presets.css` | Negro / `#0b0b0b` / blanco |

Las reglas de los preajustes son las de `spec/css/12-theme-presets.css` limitadas a `html[data-preset=…]`, sin el
fondo, el desenfoque ni la sombra del panel: el cristal lo pinta la parte nativa por detrás.

## Aspecto

El CSS es el de Surf. `tools/extract-css.mjs` recorre sus ocho hojas en el orden de carga y se queda con las reglas
cuyos selectores usan el vocabulario del editor; `index.html` reproduce la cadena de antecesores del panel con las
mismas clases (incluidas las de Svelte), así las reglas se aplican igual sin tocarlas. Se descartan las consultas
`max-width` (en Surf hablan de la ventana entera, aquí el «viewport» es el panel).

Comprobado contra el Surf real: los 61 elementos de la nota de prueba `06c` coinciden en posición, tamaño y
estilos calculados con el volcado (desviación máxima 0,2 px), incluida la barra de desplazamiento de 6 px.

## Esquema

Misma lista de extensiones que Surf, con tiptap 2.27:

- StarterKit con títulos 1–3, sin su `codeBlock` ni su `blockquote`; subrayado; enlaces con protocolo `surf`.
- Bloque de código con lowlight, cita con regla `| `, lista desplegable (`details`) con regla `> `.
- Tablas redimensionables, listas de tareas, imágenes (también `surf://resource/<id>` y `data:`).
- `data-uuid` en los mismos tipos que el UniqueID de Surf.
- Párrafo vacío siempre al final (`trailingNode` + `ensureEmptyParagraph`).

Decisiones que se apartan del original, todas para no tocar una nota que solo se abre:

1. **Los `data-uuid` que falten se rellenan en la primera edición real, no al cargar.** Así cargar → guardar es la
   identidad.
2. **`setContent` crea un estado nuevo** en vez de una transacción: Ctrl+Z no puede traer la nota anterior.
3. **Los `style` se escriben literalmente.** prosemirror-model ≥ 1.22 los pone con `style.cssText` y el navegador
   les añade un `;` final; aquí se restauran como estaban.
4. Las extensiones de pago de tiptap que usa Surf (Details, UniqueID, DragHandle) están reimplementadas.

### Nodos propios de Surf

| Elemento | Nodo | Tratamiento |
| --- | --- | --- |
| `<generation data-id data-status>` | `generation` (`prompt? output? loading?`) | Estructura real, editable por dentro |
| `<output data-id data-uuid …>` | `output` (bloques) | Contenido editable; es donde viven las respuestas de la IA |
| `<prompt>` | `prompt` (en línea) | Editable |
| `<loading data-text>` | `loading` (átomo) | Indicador «Pensando…» |
| `<think expanded>` | `thinking` | Bloque de razonamiento |
| `<citation data-id data-info>` | `citation` (átomo en línea) | Ficha con el número; clic → `node-click` |
| `<resource id data-type data-expanded>` | `resource` (átomo) | Tarjeta de relleno; clic → `node-click` |
| `<surflet …>`, `<websearch …>` | átomos | Tarjetas de relleno |
| `<span data-type="mention" …>` | `mention` (átomo en línea) | Píldora con la etiqueta; Retroceso la convierte en «@» |
| `<button data-action …>` | `button` (átomo en línea) | Botón; clic → `node-click` |
| `<div data-type="default-browser-prompt｜open-stuff-prompt">` | átomos | Se conservan |
| `<details>`, `<summary>`, `<div data-type="detailsContent">` | details | Lista desplegable funcional |

Las tarjetas de `resource`, `citation`, `surflet`, `websearch` y `loading` son vistas sencillas, no los componentes
Svelte de Surf: guardan y devuelven todos sus atributos, pero no muestran vista previa del recurso.

### Mecanismo «preserve»

Lo que el esquema no conoce no se tira. `prepareForLoad()` (solo en `setContent`) recorre el HTML antes de que lo
lea ProseMirror:

- **Atributos de más en elementos conocidos** (`class`, `style`, `dir`, `title`, `data-*`, `onclick`…): se guardan
  en un atributo global `xattrs` de cada nodo y marca, junto con el orden original de los atributos.
- **Elementos desconocidos** se sustituyen por portadores con nodo propio:
  en línea (`span`, `mark`, `sub`, `kbd`…) → marca `keepInline`; bloques con bloques dentro (`div`, `section`,
  `figure`, `dl`…) → `keepBlock`; bloques con texto (`h4`–`h6`, `dt`, `figcaption`…) → `keepTextblock`. Siguen
  siendo editables y se ven con su etiqueta real.
- **HTML que no debe pintarse en vivo** (`script`, `style`, `iframe`, `svg`, `video`, `form`, `input`…) → átomo
  `keepRaw` que guarda el `outerHTML` y se enseña como una ficha inerte.

Al pintar, los atributos conservados pasan un filtro: nunca llegan al DOM vivo los `on*` ni las URL
`javascript:`. Al guardar, un serializador propio devuelve las etiquetas, los atributos, sus valores y su orden
originales. El pegado y `insertHTML` no usan este camino: ahí lo desconocido se descarta, como en Surf.

## Comportamiento

- **Nota vacía:** marcador «Pregunta a Surf o empieza a escribir una nota (esc) …» dentro de la caja de la línea
  activa, igual que Surf. Esc pasa a «Empieza a escribir una nota…» (y avisa con `key: escape`). En las líneas
  vacías siguientes, «Escribe o pulsa / para ver comandos…». En Surf estos textos salen en inglés porque su traductor
  no entra en el editor; aquí van en español por defecto y `setLocale('en')` da los originales.
- **Reglas de escritura:** `# `, `## `, `### `, `- `, `1. `, `[ ] `, `| ` (cita), `> ` (desplegable), ```` ``` ````,
  `---`, `**negrita**`, `*cursiva*`, `` `código` ``, `~~tachado~~`.
- **Menú «/»:** los 12 elementos básicos de Surf con sus iconos y atajos, filtro al escribir, flechas, Intro y Esc.
  Con `ai:true` aparecen además «Ask Surf...», «Get Suggestions» y «Mention Context».
- **Burbuja de formato** al seleccionar: negrita, cursiva, subrayado, tachado, código y enlace (Ctrl+K abre el
  campo de enlace; Intro aplica, vacío quita el enlace, Esc vuelve).
- **Atajos:** los de tiptap (Ctrl+B/I/U, Ctrl+Z/Y, Ctrl+Mayús+7/8/9, Tab en listas y tablas…), salvo Ctrl+E, que es
  de la aplicación. Mayús+Intro crea párrafo, como en Surf.
- **Pegar:** texto, HTML (limpiado por el esquema) e imágenes, que se incrustan como `data:` (máx. 8 MB cada una).
- **Tirador de arrastre** en el margen izquierdo de cada bloque y botones +/− de fila y columna en las tablas.
- **Enlaces:** nunca navegan; siempre `open-link`.

## Pruebas y resultados

`npm test` (157 comprobaciones, todas correctas):

- Ida y vuelta byte a byte de los cuatro fixtures (`test/fixtures/`, texto inventado con las mismas estructuras
  que las notas reales más todos los nodos de Surf y HTML desconocido a propósito).
- Editar cada fixture no pierde ninguna etiqueta ni atributo.
- Puente: `ready`, `change` (espera de 400 ms, envío al perder el foco, `noteId` correcto al cambiar de nota),
  `focus`/`blur`, `height`, inserciones, solo lectura, recursos, desplazamiento, teclas reenviadas, enlaces.
- Temas: clases y atributos, fondo del panel en los normales y transparencia de toda la cadena en los de cristal.
- «Preserve»: nada del HTML de la nota se ejecuta ni llega como `on*` al DOM, y aun así se guarda literalmente.
- Reglas de escritura, menús, tirador, tablas y pegado.
- Geometría y estilos calculados frente al volcado del Surf real.

`npm run test:real` sobre la copia del perfil (5 notas): **5/5 idénticas byte a byte** tras cargar → guardar;
editar y deshacer no pierde nada; y escribir un carácter en 91 puntos repartidos por las notas deja el resto del
HTML exactamente igual (salvo el párrafo vacío final que aparece al escribir en el último, como en Surf).

Inventario de las notas reales (nombre y apariciones):

- Etiquetas: `a` 3 · `br` 1 · `code` 21 · `col` 23 · `colgroup` 9 · `em` 1 · `generation` 3 · `h1` 2 · `h2` 24 ·
  `h3` 4 · `hr` 13 · `li` 60 · `ol` 4 · `output` 6 · `p` 195 · `strong` 58 · `table` 9 · `tbody` 9 · `td` 91 ·
  `th` 23 · `tr` 40 · `ul` 25.
- Atributos: `a@href` 3 · `a@rel` 3 · `a@target` 3 · `col@style` 23 · `generation@data-id` 3 ·
  `generation@data-status` 3 · `data-uuid` en `h1` 2, `h2` 24, `h3` 4, `li` 60, `ol` 4, `output` 6, `p` 195,
  `table` 9, `ul` 25 · `output@data-id` 6 · `table@style` 9 · `td@colspan`/`rowspan` 91 · `th@colspan`/`rowspan` 23.
- Sin clases, sin `pre`, sin imágenes, sin fórmulas, sin comentarios y sin espacios entre etiquetas.

## Limitaciones conocidas

Lo que falta respecto a Surf:

- **Fórmulas KaTeX** (`$…$`): se ven como texto. Las notas reales no tienen ninguna; el texto se conserva.
- **Resaltado de código** con las 37 gramáticas comunes de highlight.js, no con todas.
- **Menciones con «@»** y búsqueda en «Mis cosas» (menú «/» y campo de enlace): necesitan datos del anfitrión. Las
  menciones que ya estén en una nota se ven y se conservan.
- **Botones de IA de la burbuja** («Rewrite», «Find similar») y la generación en sí: el editor solo avisa (`ask`,
  `suggestions`); insertar la respuesta es cosa del anfitrión (`insertHTML`).
- **Vistas ricas** de `resource`, `citation`, `surflet` y `websearch` (son fichas de relleno).
- El campo de chat flotante de la nota no se dibuja aquí: se informa de su sitio con `chat-anchor`.

Lo que tiptap no deja conservar al cargar → guardar (ninguna nota real lo usa):

- Comentarios HTML y espacios en blanco entre bloques.
- Atributos de elementos sin nodo propio: `tbody`/`thead`/`tfoot` (todo sale como `tbody`), `colgroup`/`col`
  (se regeneran), el `<code>` interior de un `<pre>`, y la etiqueta y la casilla de una tarea.
- El orden de anidado de las marcas se normaliza, y `b`/`i`/`del`/`strike` salen como `strong`/`em`/`s`.
- Valores normalizados: `data-checked`, `open`, `start="1"` (se omite).
- Texto suelto entre bloques queda envuelto en `<p>`.
- Copiar y pegar dentro del editor pierde los envoltorios desconocidos (pasa por el camino de pegado).

Otras diferencias deliberadas: las imágenes `data:` se aceptan (Surf las descarta); `--contrast-color` y compañía
tienen valor por defecto; el icono de «Título 3» del menú es el mismo que el de «Título 2», igual que en Surf.

Notas sobre las pruebas: Ctrl+T, Ctrl+W y Ctrl+Tab son atajos reservados del navegador de pruebas y se comprueban
con un evento sintético; en WebView2 no existe esa reserva, pero no se ha probado dentro de la aplicación real.
