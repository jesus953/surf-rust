// «Toggle list» de Surf = extensión Details de tiptap (de pago en v2): se reimplementa con el mismo esquema y HTML.
//   <details class="details" [open]><summary>…</summary><div data-type="detailsContent">bloques</div></details>
// Surf la configura con persist:true y la activa con la regla de entrada «> ».
import { Node, mergeAttributes, InputRule, findParentNode, findChildren } from '@tiptap/core';
import { Selection, TextSelection } from '@tiptap/pm/state';

export const Details = Node.create({
  name: 'details',
  content: 'detailsSummary detailsContent',
  group: 'block',
  defining: true,
  isolating: true,
  allowGapCursor: false,
  addOptions: () => ({ persist: true, openClassName: 'is-open', HTMLAttributes: { class: 'details' } }),
  addAttributes() {
    if (!this.options.persist) return {};
    return {
      open: {
        default: false,
        parseHTML: (el) => el.hasAttribute('open'),
        renderHTML: ({ open }) => (open ? { open: '' } : {}),
      },
    };
  },
  parseHTML: () => [{ tag: 'details' }],
  renderHTML({ HTMLAttributes }) {
    return ['details', mergeAttributes(this.options.HTMLAttributes, HTMLAttributes), 0];
  },
  addNodeView() {
    return ({ editor, getPos, node, HTMLAttributes }) => {
      const dom = document.createElement('div');
      const attrs = mergeAttributes(this.options.HTMLAttributes, HTMLAttributes, { 'data-type': this.name });
      Object.entries(attrs).forEach(([k, v]) => dom.setAttribute(k, v));
      const toggle = document.createElement('button');
      toggle.type = 'button';
      dom.append(toggle);
      const content = document.createElement('div');
      dom.append(content);

      const setOpen = (open) => {
        if (open !== undefined) {
          if (open === dom.classList.contains(this.options.openClassName)) return;
          dom.classList.toggle(this.options.openClassName, open);
        } else {
          dom.classList.toggle(this.options.openClassName);
        }
        const body = content.querySelector(':scope > div[data-type="detailsContent"]');
        body?.dispatchEvent(new Event('toggleDetailsContent'));
      };
      if (node.attrs.open) setTimeout(() => setOpen());

      toggle.addEventListener('click', () => {
        setOpen();
        if (!this.options.persist) {
          editor.commands.focus(undefined, { scrollIntoView: false });
          return;
        }
        if (editor.isEditable && typeof getPos === 'function') {
          const { from, to } = editor.state.selection;
          editor
            .chain()
            .command(({ tr }) => {
              const pos = getPos();
              const current = tr.doc.nodeAt(pos);
              if (current?.type !== this.type) return false;
              tr.setNodeMarkup(pos, undefined, { ...current.attrs, open: !current.attrs.open });
              return true;
            })
            .setTextSelection({ from, to })
            .focus(undefined, { scrollIntoView: false })
            .run();
        }
      });

      return {
        dom,
        contentDOM: content,
        ignoreMutation: (m) => m.type !== 'selection' && (!dom.contains(m.target) || dom === m.target),
        update: (updated) => {
          if (updated.type !== this.type) return false;
          if (updated.attrs.open !== undefined) setOpen(updated.attrs.open);
          return true;
        },
      };
    };
  },
  addCommands() {
    return {
      setDetails:
        () =>
        ({ state, chain }) => {
          const { schema, selection } = state;
          const { $from, $to } = selection;
          const range = $from.blockRange($to);
          if (!range) return false;
          const slice = state.doc.slice(range.start, range.end);
          if (!schema.nodes.detailsContent.contentMatch.matchFragment(slice.content)) return false;
          const content = slice.toJSON()?.content || [];
          return chain()
            .insertContentAt(
              { from: range.start, to: range.end },
              { type: this.name, content: [{ type: 'detailsSummary' }, { type: 'detailsContent', content }] },
            )
            .setTextSelection(range.start + 2)
            .run();
        },
      unsetDetails:
        () =>
        ({ state, chain }) => {
          const { selection, schema } = state;
          const details = findParentNode((n) => n.type === this.type)(selection);
          if (!details) return false;
          const summaries = findChildren(details.node, (n) => n.type === schema.nodes.detailsSummary);
          const contents = findChildren(details.node, (n) => n.type === schema.nodes.detailsContent);
          if (!summaries.length || !contents.length) return false;
          const from = details.pos;
          const $from = state.doc.resolve(from);
          const range = { from, to: from + details.node.nodeSize };
          const body = contents[0].node.content.toJSON() || [];
          const defaultType = $from.parent.type.contentMatch.defaultType;
          const first = defaultType?.create(null, summaries[0].node.content).toJSON();
          return chain()
            .insertContentAt(range, [first, ...body])
            .setTextSelection(from + 1)
            .run();
        },
    };
  },
  addKeyboardShortcuts() {
    return {
      Backspace: () => {
        const { schema, selection } = this.editor.state;
        const { empty, $anchor } = selection;
        if (!empty || $anchor.parent.type !== schema.nodes.detailsSummary) return false;
        if ($anchor.parentOffset !== 0) {
          return this.editor.commands.command(({ tr }) => {
            tr.delete($anchor.pos - 1, $anchor.pos);
            return true;
          });
        }
        return this.editor.commands.unsetDetails();
      },
      // Intro en el título: pasa al contenido (lo abre si estaba cerrado).
      Enter: ({ editor }) => {
        const { state, view } = editor;
        const { schema, selection } = state;
        const { $head } = selection;
        if ($head.parent.type !== schema.nodes.detailsSummary) return false;
        const details = $head.node(-1);
        const detailsPos = $head.before(-1);
        const tr = state.tr;
        if (!details.attrs.open) tr.setNodeMarkup(detailsPos, undefined, { ...details.attrs, open: true });
        const contentStart = $head.after() + 1;
        const para = schema.nodes.paragraph.create();
        tr.insert(contentStart, para);
        tr.setSelection(TextSelection.create(tr.doc, contentStart + 1));
        tr.scrollIntoView();
        view.dispatch(tr);
        return true;
      },
    };
  },
});

export const DetailsSummary = Node.create({
  name: 'detailsSummary',
  content: 'text*',
  defining: true,
  selectable: false,
  isolating: true,
  addOptions: () => ({ HTMLAttributes: {} }),
  parseHTML: () => [{ tag: 'summary' }],
  renderHTML({ HTMLAttributes }) {
    return ['summary', mergeAttributes(this.options.HTMLAttributes, HTMLAttributes), 0];
  },
});

export const DetailsContent = Node.create({
  name: 'detailsContent',
  content: 'block+',
  defining: true,
  selectable: false,
  addOptions: () => ({ HTMLAttributes: {} }),
  parseHTML() {
    return [{ tag: `div[data-type="${this.name}"]` }];
  },
  renderHTML({ HTMLAttributes }) {
    return ['div', mergeAttributes(this.options.HTMLAttributes, HTMLAttributes, { 'data-type': this.name }), 0];
  },
  addNodeView() {
    return ({ HTMLAttributes }) => {
      const dom = document.createElement('div');
      const attrs = mergeAttributes(this.options.HTMLAttributes, HTMLAttributes, { 'data-type': this.name, hidden: 'hidden' });
      Object.entries(attrs).forEach(([k, v]) => dom.setAttribute(k, v));
      dom.addEventListener('toggleDetailsContent', () => dom.toggleAttribute('hidden'));
      return {
        dom,
        contentDOM: dom,
        ignoreMutation: (m) => m.type !== 'selection' && (!dom.contains(m.target) || dom === m.target),
        update: (updated) => updated.type === this.type,
      };
    };
  },
  addKeyboardShortcuts() {
    return {
      // Intro dos veces en la última línea vacía: sale del bloque.
      Enter: ({ editor }) => {
        const { state, view } = editor;
        const { selection } = state;
        const { $from, empty } = selection;
        const content = findParentNode((n) => n.type === this.type)(selection);
        if (!empty || !content || !content.node.childCount) return false;
        const index = $from.index(content.depth);
        const { childCount } = content.node;
        if (childCount !== index + 1) return false;
        const fill = content.node.type.contentMatch.defaultType?.createAndFill();
        if (!fill) return false;
        const last = content.node.child(childCount - 1);
        if (!last.eq(fill)) return false;
        const above = $from.node(-3);
        if (!above) return false;
        const indexAfter = $from.indexAfter(-3);
        const type = above.contentMatchAt(indexAfter).defaultType;
        if (!type || !above.canReplaceWith(indexAfter, indexAfter, type)) return false;
        const node = type.createAndFill();
        if (!node) return false;
        const { tr } = state;
        const after = $from.after(-2);
        tr.replaceWith(after, after, node);
        tr.setSelection(Selection.near(tr.doc.resolve(after), 1));
        const lastStart = state.doc.resolve(content.pos + 1).posAtIndex(childCount - 1, content.depth);
        tr.delete(lastStart, lastStart + last.nodeSize);
        tr.scrollIntoView();
        view.dispatch(tr);
        return true;
      },
    };
  },
});

/** Regla de entrada de Surf: «> » al principio de un bloque lo convierte en lista plegable. */
export function detailsInputRule() {
  return new InputRule({
    find: /^\s*>\s$/,
    handler: ({ state, chain }) => {
      const { schema, selection } = state;
      const { $from, $to } = selection;
      const range = $from.blockRange($to);
      if (!range) return;
      const slice = state.doc.slice(range.start, range.end);
      if (!schema.nodes.detailsContent.contentMatch.matchFragment(slice.content)) return;
      const text = slice.content.textBetween(0, slice.content.size, ' ').trim().replace(/^>\s?/, '');
      chain()
        .insertContentAt(
          { from: range.start, to: range.end },
          {
            type: 'details',
            attrs: { open: !!text },
            content: [
              { type: 'detailsSummary', content: text ? [{ type: 'text', text }] : undefined },
              { type: 'detailsContent', content: [{ type: 'paragraph', content: [] }] },
            ],
          },
        )
        .setTextSelection(range.start + (text ? text.length + 4 : 2))
        .run();
    },
  });
}
