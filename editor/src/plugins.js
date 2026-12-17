// Comportamientos del editor de Surf que no son nodos: línea activa y hueco final (floatyInput), párrafo final,
// tirador de arrastre, botones de fila/columna de las tablas, clic en enlaces y atajos.
import { Extension } from '@tiptap/core';
import { Plugin, PluginKey, NodeSelection, TextSelection } from '@tiptap/pm/state';
import { Decoration, DecorationSet } from '@tiptap/pm/view';
import { LOAD_META } from './schema/unique-id.js';
import { stripCarriers } from './schema/preserve.js';
import { icon } from './icons.js';
import { t } from './i18n.js';

// ---------------------------------------------------------------------------------------------------------
// floatyInput de Surf: clase .active-line en el bloque del cursor, <div.editor-spacer> de 200 px al final y
// los dos avisos que usa el campo de chat de la nota (¿primera línea?, ¿se ve el final?).
// ---------------------------------------------------------------------------------------------------------
export const floatyKey = new PluginKey('floatyInput');

export function computeFirstLine(doc, selection) {
  let first = null;
  let more = false;
  doc.forEach((node, pos) => {
    if (more || node.textContent.trim() === '') return;
    if (first === null) first = { node, pos, end: pos + node.nodeSize };
    else more = true;
  });
  if (first === null) return true;
  const { from } = selection;
  return from >= first.pos && from <= first.end && first.node.type.name === 'paragraph' && !more;
}

export const FloatyInput = Extension.create({
  name: 'floatyInput',
  addOptions: () => ({ onFirstLineChanged: () => {}, onLastLineVisibilityChanged: () => {} }),
  addStorage: () => ({ observer: null, isVisible: true, spacer: null, firstLine: true }),
  onDestroy() {
    this.storage.observer?.disconnect();
    this.storage.observer = null;
  },
  addProseMirrorPlugins() {
    const ext = this;
    const build = (state) => {
      const { doc, selection } = state;
      const first = computeFirstLine(doc, selection);
      if (first !== ext.storage.firstLine) {
        ext.storage.firstLine = first;
        ext.options.onFirstLineChanged(first);
      }
      const decos = [];
      const $head = selection.$head;
      for (let d = $head.depth; d > 0; d--) {
        const node = $head.node(d);
        if (node.isBlock) {
          const pos = $head.before(d);
          decos.push(Decoration.node(pos, pos + node.nodeSize, { class: 'active-line', style: 'anchor-name: --editor-active-line;' }));
          break;
        }
      }
      decos.push(
        Decoration.widget(
          doc.content.size,
          () => {
            const el = document.createElement('div');
            el.className = 'editor-spacer';
            el.style.height = '200px';
            el.style.setProperty('anchor-name', '--editor-last-line');
            ext.storage.spacer = el;
            setTimeout(() => ext.storage.observer && ext.storage.spacer && ext.storage.observer.observe(ext.storage.spacer), 0);
            return el;
          },
          { key: 'end-spacer', side: 1 },
        ),
      );
      return DecorationSet.create(doc, decos);
    };
    return [
      new Plugin({
        key: floatyKey,
        state: {
          init: (_, state) => build(state),
          apply: (tr, old, oldState, newState) => build(newState),
        },
        props: {
          decorations(state) {
            return this.getState(state);
          },
        },
        view(view) {
          const start = () => {
            if (typeof IntersectionObserver === 'undefined') return;
            ext.storage.observer?.disconnect();
            ext.storage.observer = new IntersectionObserver(
              (entries) => {
                const e = entries[entries.length - 1];
                if (!e) return;
                if (e.isIntersecting !== ext.storage.isVisible) {
                  ext.storage.isVisible = e.isIntersecting;
                  ext.options.onLastLineVisibilityChanged(e.isIntersecting);
                }
              },
              { threshold: 1, rootMargin: '0px', root: view.dom.closest('.editor-wrapper') },
            );
            if (ext.storage.spacer) ext.storage.observer.observe(ext.storage.spacer);
          };
          start();
          return {
            update: () => {
              if (!ext.storage.observer) start();
            },
            destroy: () => {
              ext.storage.observer?.disconnect();
              ext.storage.observer = null;
            },
          };
        },
      }),
    ];
  },
});

// ---------------------------------------------------------------------------------------------------------
// trailingNode + ensureEmptyParagraph de Surf: la nota acaba siempre en un párrafo vacío.
// (No actúan al cargar ni con el editor en solo lectura: abrir una nota no la modifica.)
// ---------------------------------------------------------------------------------------------------------
export const TrailingParagraph = Extension.create({
  name: 'trailingNode',
  addProseMirrorPlugins() {
    const editor = this.editor;
    const trailingKey = new PluginKey('trailingNode');
    const ensureKey = new PluginKey('ensureEmptyParagraph');
    const lastIsParagraph = (doc) => doc.lastChild?.type.name === 'paragraph';
    return [
      new Plugin({
        key: trailingKey,
        appendTransaction: (trs, _old, state) => {
          if (!editor.isEditable || trs.some((tr) => tr.getMeta(LOAD_META))) return undefined;
          if (lastIsParagraph(state.doc)) return undefined;
          return state.tr.insert(state.doc.content.size, state.schema.nodes.paragraph.create());
        },
      }),
      new Plugin({
        key: ensureKey,
        appendTransaction: (trs, _old, state) => {
          if (!editor.isEditable) return null;
          if (!trs.some((tr) => tr.docChanged) || trs.some((tr) => tr.getMeta(ensureKey) || tr.getMeta(LOAD_META))) return null;
          const { doc, schema, tr } = state;
          if (doc.childCount === 0) return tr.insert(0, schema.nodes.paragraph.create()).setMeta(ensureKey, true);
          const last = doc.lastChild;
          if (last.type.name === 'paragraph' && last.textContent.trim() === '' && last.childCount === 0) return null;
          return tr.insert(doc.content.size, schema.nodes.paragraph.create()).setMeta(ensureKey, true);
        },
      }),
    ];
  },
});

// ---------------------------------------------------------------------------------------------------------
// Tirador de arrastre (los seis puntos a la izquierda del bloque), como el plugin de Surf (ancho 24).
// ---------------------------------------------------------------------------------------------------------
const DRAG_SELECTOR = ['li', 'p:not(:first-child)', 'pre', 'blockquote', 'h1, h2, h3', 'resource', 'output', '[data-type=callout]', '[data-type=horizontalRule]', '.tableWrapper'].join(', ');
function blockAt(x, y) {
  if (!document.elementsFromPoint) return null;
  return document.elementsFromPoint(x, y).find((el) => el.parentElement?.matches?.('.ProseMirror') || el.matches(DRAG_SELECTOR)) || null;
}
function posOfBlock(el, view) {
  const rect = el.getBoundingClientRect();
  const hit = view.posAtCoords({ left: rect.left + 1, top: rect.top + 1 });
  if (!hit) return undefined;
  if (el.matches('li')) {
    const $pos = view.state.doc.resolve(hit.pos);
    if ($pos.parent.type.name === 'listItem' || $pos.parent.type.name === 'bulletList') return $pos.before($pos.depth);
  }
  if (el.matches('output')) {
    const $pos = view.state.doc.resolve(hit.pos);
    return $pos.before($pos.depth);
  }
  return hit.inside > -1 ? hit.inside : hit.pos;
}

export const DragHandle = Extension.create({
  name: 'DragHandle',
  addOptions: () => ({ dragHandleWidth: 24 }),
  addProseMirrorPlugins() {
    const width = this.options.dragHandleWidth;
    let handle = null;
    const hide = () => handle?.classList.add('hidden');
    const show = () => handle?.classList.remove('hidden');
    const target = (e) => blockAt(e.clientX + 50 + width, e.clientY);

    const onDragStart = (e, view) => {
      view.focus();
      if (!e.dataTransfer) return;
      const el = target(e);
      if (!(el instanceof Element)) return;
      const pos = posOfBlock(el, view);
      if (pos === undefined) return;
      const $pos = view.state.doc.resolve(pos);
      let selection;
      try {
        selection = NodeSelection.create(view.state.doc, pos);
      } catch {
        return;
      }
      if ($pos.parent.type.name === 'listItem' || $pos.node().type.name === 'listItem') {
        selection = NodeSelection.create(view.state.doc, $pos.before($pos.depth));
      }
      view.dispatch(view.state.tr.setSelection(selection));
      const slice = view.state.selection.content();
      const { dom, text } = view.serializeForClipboard ? view.serializeForClipboard(slice) : { dom: document.createElement('div'), text: '' };
      e.dataTransfer.clearData();
      e.dataTransfer.setData('text/html', dom.innerHTML);
      e.dataTransfer.setData('text/plain', text);
      e.dataTransfer.effectAllowed = 'copyMove';
      e.dataTransfer.setDragImage((el.matches('li') && el.closest('li')) || el, 0, 0);
      view.dragging = { slice, move: !e.ctrlKey };
    };
    const onClick = (e, view) => {
      view.focus();
      view.dom.classList.remove('dragging');
      const el = target(e);
      if (!(el instanceof Element)) return;
      const pos = posOfBlock(el, view);
      if (!pos) return;
      try {
        view.dispatch(view.state.tr.setSelection(NodeSelection.create(view.state.doc, pos)));
      } catch {
        /* posición sin nodo seleccionable */
      }
    };

    return [
      new Plugin({
        key: new PluginKey('dragHandle'),
        view: (view) => {
          handle = document.createElement('div');
          handle.draggable = true;
          handle.dataset.dragHandle = '';
          handle.classList.add('drag-handle');
          handle.addEventListener('dragstart', (e) => onDragStart(e, view));
          handle.addEventListener('click', (e) => onClick(e, view));
          hide();
          view.dom.parentElement?.appendChild(handle);
          return {
            destroy: () => {
              handle?.remove();
              handle = null;
            },
          };
        },
        props: {
          handleDOMEvents: {
            mousemove: (view, e) => {
              if (!view.editable) return;
              const el = target(e);
              if (!(el instanceof Element)) {
                hide();
                return;
              }
              const cs = window.getComputedStyle(el);
              const lineHeight = parseInt(cs.lineHeight, 10);
              const paddingTop = parseInt(cs.paddingTop, 10);
              const parent = view.dom.parentElement;
              const r = el.getBoundingClientRect();
              const pr = parent.getBoundingClientRect();
              let top = r.top - pr.top + (lineHeight - 24) / 2 + paddingTop;
              let left = r.left - pr.left;
              if (el.matches('ul:not([data-type=taskList]) li, ol li')) left -= width;
              if (handle) {
                handle.style.left = `${left - width}px`;
                handle.style.top = `${top}px`;
                show();
              }
            },
            keydown: () => hide(),
            mousewheel: () => hide(),
            dragstart: (view) => view.dom.classList.add('dragging'),
            drop: (view) => view.dom.classList.remove('dragging'),
            dragend: (view) => view.dom.classList.remove('dragging'),
          },
        },
      }),
    ];
  },
});

// ---------------------------------------------------------------------------------------------------------
// Botones + / − de fila (bajo la tabla) y de columna (a su derecha), como tableAddRowColumn de Surf.
// ---------------------------------------------------------------------------------------------------------
export const TableAddRowColumn = Extension.create({
  name: 'tableAddRowColumn',
  addProseMirrorPlugins() {
    const editor = this.editor;
    return [
      new Plugin({
        key: new PluginKey('tableAddRowColumn'),
        view(view) {
          const make = (position) => {
            const host = document.createElement('div');
            const box = document.createElement('div');
            box.className = `table-add-button ${position} svelte-ogxpxt`;
            box.style.display = 'none';
            const add = document.createElement('button');
            add.className = 'svelte-ogxpxt';
            add.title = t(position === 'row' ? 'Add row' : 'Add column');
            add.innerHTML = icon('add', 12);
            const remove = document.createElement('button');
            remove.className = 'svelte-ogxpxt';
            remove.title = t(position === 'row' ? 'Remove row' : 'Remove column');
            remove.innerHTML = icon('minus', 12);
            box.append(add, remove);
            host.append(box);
            const state = { host, box, add, remove, hovered: false, visible: false };
            box.addEventListener('mouseenter', () => (state.hovered = true));
            box.addEventListener('mouseleave', () => (state.hovered = false));
            // mousedown: no robar el foco al editor
            box.addEventListener('mousedown', (e) => e.preventDefault());
            return state;
          };
          const row = make('row');
          const col = make('column');
          view.dom.parentElement?.append(row.host, col.host);
          let cell = null;

          const setVisible = (b, on, pos) => {
            b.visible = on;
            b.box.style.display = on ? '' : 'none';
            if (on && pos) {
              b.box.style.left = `${pos.x}px`;
              b.box.style.top = `${pos.y}px`;
            } else if (!on) b.hovered = false;
          };
          const hideAll = (force = false) => {
            if (!row.hovered || force) setVisible(row, false);
            if (!col.hovered || force) setVisible(col, false);
          };
          const onMove = (e) => {
            if (!view.hasFocus() || !editor.isEditable) {
              if (!row.hovered && !col.hovered) hideAll();
              return;
            }
            const el = e.target;
            if (!el || row.hovered || col.hovered || row.host.contains(el) || col.host.contains(el)) return;
            const td = el.closest?.('td, th');
            const table = el.closest?.('table');
            if (!table || !td) {
              hideAll();
              return;
            }
            const parent = view.dom.parentElement.getBoundingClientRect();
            const r = table.getBoundingClientRect();
            const rect = { top: r.top - parent.top, bottom: r.bottom - parent.top, left: r.left - parent.left, right: r.right - parent.left, width: r.width, height: r.height };
            const rows = table.querySelectorAll('tr');
            if (!rows.length) {
              hideAll();
              return;
            }
            const tr = td.closest('tr');
            const cells = tr?.querySelectorAll('td, th') || [];
            const isLastRow = tr === rows[rows.length - 1];
            const isLastCol = td === cells[cells.length - 1];
            if (isLastRow) {
              cell = td;
              setVisible(row, true, { x: rect.left + rect.width / 2, y: rect.bottom + 2 });
            } else if (row.visible && !row.hovered) setVisible(row, false);
            if (isLastCol) {
              cell = td;
              setVisible(col, true, { x: rect.right + 2, y: rect.top + rect.height / 2 });
            } else if (col.visible && !col.hovered) setVisible(col, false);
          };
          const onLeave = () => setTimeout(() => !row.hovered && !col.hovered && hideAll(), 50);

          const run = (fn) => (e) => {
            e.preventDefault();
            e.stopPropagation();
            if (!cell || !cell.isConnected) return;
            const pos = view.state.doc.resolve(view.posAtDOM(cell, 0)).pos;
            const { from } = view.state.selection;
            const inCell = editor.chain().focus().command(({ tr }) => {
              tr.setSelection(TextSelection.near(tr.doc.resolve(pos)));
              return true;
            });
            fn(inCell, from).run();
            hideAll(true);
          };
          const restore = (chain, from) => chain.command(({ tr }) => {
            try {
              tr.setSelection(TextSelection.near(tr.doc.resolve(Math.min(from, tr.doc.content.size))));
            } catch { /* la selección anterior ya no existe */ }
            return true;
          });
          row.add.addEventListener('click', run((c, from) => restore(c.addRowAfter(), from)));
          row.remove.addEventListener('click', run((c) => c.deleteRow()));
          col.add.addEventListener('click', run((c, from) => restore(c.addColumnAfter(), from)));
          col.remove.addEventListener('click', run((c) => c.deleteColumn()));
          view.dom.addEventListener('mousemove', onMove);
          view.dom.addEventListener('mouseleave', onLeave);
          return {
            destroy() {
              view.dom.removeEventListener('mousemove', onMove);
              view.dom.removeEventListener('mouseleave', onLeave);
              row.host.remove();
              col.host.remove();
            },
          };
        },
      }),
    ];
  },
});

// ---------------------------------------------------------------------------------------------------------
// Enlaces: el editor nunca navega; avisa al anfitrión con la misma lógica de teclas que Surf.
//   clic → pestaña nueva activa · Ctrl+clic → pestaña nueva en segundo plano · Mayús+clic → vista previa ·
//   Alt+clic → detalles.  surf://resource/<id> lleva además resourceId.
// ---------------------------------------------------------------------------------------------------------
export function linkActionOf(e) {
  const mod = e.ctrlKey || e.metaKey;
  return e.shiftKey && !mod ? 'preview' : e.altKey ? 'details' : mod || e.button === 1 ? 'new-tab' : 'current-tab';
}
export function resourceIdOf(url) {
  const m = /^surf:\/\/resource\/([^/?#]+)/i.exec(url || '');
  return m ? m[1] : null;
}

export const LinkClicks = Extension.create({
  name: 'linkClicks',
  addOptions: () => ({ onOpen: () => {} }),
  addProseMirrorPlugins() {
    const { onOpen } = this.options;
    const handle = (view, e) => {
      const a = e.target?.closest?.('a');
      if (!a || !view.dom.contains(a)) return false;
      if (e.type === 'mousedown') {
        // Ctrl+clic abre el enlace en segundo plano; sin esto ProseMirror además seleccionaría el bloque entero.
        if (!(e.ctrlKey || e.metaKey) || e.button !== 0) return false;
        e.preventDefault();
        return true;
      }
      // Nunca dejar que el webview navegue, pase lo que pase con el enlace.
      e.preventDefault();
      if (e.type === 'click' && e.button !== 0) return true;
      if (e.type === 'auxclick' && e.button !== 1) return true;
      const href = a.getAttribute('href');
      if (!href || /^[\u0000- ]*(javascript|vbscript|data):/i.test(href)) return true;
      const action = linkActionOf(e);
      onOpen({ url: href, newTab: true, background: action === 'new-tab', action, resourceId: resourceIdOf(href) });
      return true;
    };
    return [
      new Plugin({
        key: new PluginKey('handleClickLink'),
        props: { handleDOMEvents: { mousedown: handle, click: handle, auxclick: handle } },
      }),
    ];
  },
});

// ---------------------------------------------------------------------------------------------------------
// Pegado: como Surf, los archivos del portapapeles no los pega el navegador por su cuenta; aquí las imágenes
// se insertan como data: URL. El HTML pegado no puede traer portadores internos.
// ---------------------------------------------------------------------------------------------------------
export const PasteHandler = Extension.create({
  name: 'paste-handler',
  addOptions: () => ({ maxImageBytes: 8 * 1024 * 1024 }),
  addProseMirrorPlugins() {
    const editor = this.editor;
    const max = this.options.maxImageBytes;
    const insertImages = (files, pos) => {
      const images = files.filter((f) => f && /^image\//.test(f.type) && f.size <= max);
      if (!images.length) return false;
      images.forEach((file) => {
        const reader = new FileReader();
        reader.onload = () => {
          const node = { type: 'image', attrs: { src: String(reader.result), alt: file.name || null } };
          if (pos == null) editor.chain().focus().insertContent(node).run();
          else editor.chain().focus().insertContentAt(pos, node).run();
        };
        reader.readAsDataURL(file);
      });
      return true;
    };
    return [
      new Plugin({
        key: new PluginKey('paste-handler'),
        props: {
          transformPastedHTML: (html) => stripCarriers(html),
          handlePaste: (view, e) => {
            const items = Array.from(e.clipboardData?.items || []);
            if (!items.some((i) => i.kind === 'file')) return false;
            // Con texto/HTML además de archivos (p. ej. copiar de Word) gana el texto.
            if (e.clipboardData.getData('text/html') || e.clipboardData.getData('text/plain')) return false;
            e.preventDefault();
            insertImages(items.filter((i) => i.kind === 'file').map((i) => i.getAsFile()));
            return true;
          },
          handleDrop: (view, e, _slice, moved) => {
            if (moved) return false;
            const files = Array.from(e.dataTransfer?.files || []);
            if (!files.length) return false;
            const at = view.posAtCoords({ left: e.clientX, top: e.clientY });
            if (!insertImages(files, at?.pos)) return false;
            e.preventDefault();
            return true;
          },
        },
      }),
    ];
  },
});

// ---------------------------------------------------------------------------------------------------------
// Atajos del componente Editor de Surf (keyboardHandler) y modo «pregunta a Surf» de la primera línea.
// ---------------------------------------------------------------------------------------------------------
export const KeyboardHandler = Extension.create({
  name: 'keyboardHandler',
  addOptions: () => ({
    isAskEnabled: () => false, // = prop «autocomplete» de Surf
    isFirstLine: () => false,
    isFloatingLine: () => false, // línea vacía de primer nivel (donde Surf enseña el menú flotante)
    onAsk: () => {},
    onSuggestions: () => {},
  }),
  addKeyboardShortcuts() {
    const o = this.options;
    const ask = () => {
      o.onAsk();
      return true;
    };
    return {
      'Shift-Enter': () =>
        this.editor.commands.first(({ commands }) => [
          () => commands.newlineInCode(),
          () => commands.createParagraphNear(),
          () => commands.liftEmptyBlock(),
          () => commands.splitBlock(),
        ]),
      'Alt-Enter': () => {
        if (o.isAskEnabled()) o.onAsk();
        return false;
      },
      Enter: () => (o.isAskEnabled() && o.isFirstLine() ? ask() : false),
      'Mod-Enter': () => (o.isAskEnabled() ? ask() : false),
      Space: () => {
        if (!o.isAskEnabled() || !o.isFloatingLine()) return false;
        o.onSuggestions();
        return true;
      },
    };
  },
});
