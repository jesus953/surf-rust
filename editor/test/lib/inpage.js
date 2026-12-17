// Funciones que las pruebas inyectan en la página del editor (navegador o jsdom). Sin dependencias.
// OJO: nunca devuelven texto de las notas, solo nombres de etiquetas/atributos y recuentos.
(function () {
  /** Inventario de un HTML: nº de cada etiqueta, de cada etiqueta@atributo, de cada valor de atributo y longitud del texto. */
  function inventory(html) {
    const tpl = document.createElement('template');
    tpl.innerHTML = html;
    const tags = {}, attrs = {}, values = {};
    let text = 0, comments = 0, elements = 0;
    const bump = (o, k) => { o[k] = (o[k] || 0) + 1; };
    const walk = (node) => {
      for (const child of node.childNodes) {
        if (child.nodeType === 1) {
          elements++;
          const tag = child.localName;
          bump(tags, tag);
          for (const a of child.attributes) {
            bump(attrs, `${tag}@${a.name}`);
            bump(values, `${tag}@${a.name}=${a.value}`);
          }
          walk(child.localName === 'template' ? child.content : child);
        } else if (child.nodeType === 3) text += child.nodeValue.length;
        else if (child.nodeType === 8) comments++;
      }
    };
    walk(tpl.content);
    return { tags, attrs, values, text, comments, elements };
  }
  function diffCounts(a, b) {
    const lost = {}, added = {};
    for (const k of new Set([...Object.keys(a), ...Object.keys(b)])) {
      const d = (a[k] || 0) - (b[k] || 0);
      if (d > 0) lost[k] = d;
      else if (d < 0) added[k] = -d;
    }
    return { lost, added };
  }
  const sum = (o) => Object.values(o).reduce((x, y) => x + y, 0);

  /** Carga `html`, lo vuelve a leer y compara. No incluye contenido en el resultado. */
  function roundTrip(html, opts) {
    window.surfEditor.setContent(html, { noteId: 'round-trip' });
    const out = window.surfEditor.getContent();
    const a = inventory(html), b = inventory(out);
    const tags = diffCounts(a.tags, b.tags);
    const attrs = diffCounts(a.attrs, b.attrs);
    const values = diffCounts(a.values, b.values);
    let firstDiff = -1;
    if (out !== html) {
      const n = Math.min(out.length, html.length);
      firstDiff = n;
      for (let i = 0; i < n; i++) if (out[i] !== html[i]) { firstDiff = i; break; }
    }
    const res = {
      identical: out === html,
      bytesIn: html.length,
      bytesOut: out.length,
      elementsIn: a.elements,
      elementsOut: b.elements,
      attributesIn: sum(a.attrs),
      attributesOut: sum(b.attrs),
      textIn: a.text,
      textOut: b.text,
      commentsIn: a.comments,
      commentsOut: b.comments,
      lostTags: tags.lost,
      addedTags: tags.added,
      lostAttrs: attrs.lost,
      addedAttrs: attrs.added,
      changedValues: sum(values.lost),
      // qué atributos cambiaron de valor (solo el nombre) y, para los de estructura de tabla, el valor (no es texto del usuario)
      changedValueNames: Object.keys(values.lost).reduce((o, k) => { const n = k.slice(0, k.indexOf('=')); o[n] = (o[n] || 0) + values.lost[k]; return o; }, {}),
      tableStyles: {
        lost: Object.fromEntries(Object.entries(values.lost).filter(([k]) => /^(table|col)@style=/.test(k))),
        added: Object.fromEntries(Object.entries(values.added).filter(([k]) => /^(table|col)@style=/.test(k))),
      },
      firstDiff,
    };
    if (opts && opts.debug && firstDiff >= 0) {
      res.context = { expected: html.slice(Math.max(0, firstDiff - 60), firstDiff + 100), got: out.slice(Math.max(0, firstDiff - 60), firstDiff + 100) };
    }
    if (opts && opts.returnOutput) res.output = out;
    return res;
  }
  /** Etiquetas y atributos de `before` que ya no están en `after` (solo nombres y recuentos). */
  function lost(before, after) {
    const a = inventory(before), b = inventory(after);
    const tags = diffCounts(a.tags, b.tags).lost, attrs = diffCounts(a.attrs, b.attrs).lost;
    return { tags, attrs, count: sum(tags) + sum(attrs), textDelta: b.text - a.text };
  }
  window.surfTest = { inventory, diffCounts, roundTrip, lost };
})();
