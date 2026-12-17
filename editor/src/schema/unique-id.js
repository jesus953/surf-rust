// data-uuid de Surf (extensión UniqueID de tiptap, de pago): atributo global `uuid` en los mismos tipos.
// Diferencia deliberada: Surf rellena los uuid que faltan al crear el editor; aquí se rellenan en la primera
// edición real, para que cargar una nota y leerla sin tocarla devuelva exactamente el mismo HTML.
import { Extension } from '@tiptap/core';
import { Plugin, PluginKey } from '@tiptap/pm/state';
import { Fragment, Slice } from '@tiptap/pm/model';

export const UNIQUE_ID_TYPES = [
  'heading', 'paragraph', 'resource', 'output', 'surflet', 'taskItem', 'taskList', 'blockquote', 'details',
  'image', 'link', 'codeBlock', 'orderedList', 'bulletList', 'listItem', 'table',
];
export const LOAD_META = 'surfLoad';

export function newId() {
  if (globalThis.crypto?.randomUUID) return globalThis.crypto.randomUUID();
  return 'xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx'.replace(/[xy]/g, (c) => {
    const r = (Math.random() * 16) | 0;
    return (c === 'x' ? r : (r & 0x3) | 0x8).toString(16);
  });
}

export const UniqueID = Extension.create({
  name: 'uniqueID',
  priority: 10000,
  addOptions: () => ({ attributeName: 'uuid', types: UNIQUE_ID_TYPES, generateID: newId }),
  addGlobalAttributes() {
    const name = this.options.attributeName;
    return [
      {
        types: this.options.types,
        attributes: {
          [name]: {
            default: null,
            parseHTML: (el) => el.getAttribute(`data-${name}`),
            renderHTML: (attrs) => (attrs[name] ? { [`data-${name}`]: attrs[name] } : {}),
          },
        },
      },
    ];
  },
  addProseMirrorPlugins() {
    const { attributeName: attr, generateID } = this.options;
    const nodeTypes = new Set(this.options.types);
    return [
      new Plugin({
        key: new PluginKey('uniqueID'),
        appendTransaction: (transactions, oldState, newState) => {
          if (!transactions.some((t) => t.docChanged) || transactions.some((t) => t.getMeta(LOAD_META))) return undefined;
          if (oldState.doc.eq(newState.doc)) return undefined;
          const tr = newState.tr;
          const seen = new Map(); // id → { pos, empty }
          newState.doc.descendants((node, pos) => {
            if (!nodeTypes.has(node.type.name)) return;
            const id = node.attrs[attr];
            if (id == null) {
              tr.setNodeMarkup(pos, undefined, { ...node.attrs, [attr]: generateID() });
              return;
            }
            const prev = seen.get(id);
            if (!prev) {
              seen.set(id, { pos, node });
              return;
            }
            // Duplicado (al partir un bloque con Intro las dos mitades heredan el id): como en Surf, el id se
            // queda en la mitad que conserva el contenido.
            if (prev.node.content.size === 0 && node.content.size > 0) {
              tr.setNodeMarkup(prev.pos, undefined, { ...prev.node.attrs, [attr]: generateID() });
              seen.set(id, { pos, node });
            } else {
              tr.setNodeMarkup(pos, undefined, { ...node.attrs, [attr]: generateID() });
            }
          });
          if (!tr.steps.length) return undefined;
          tr.setStoredMarks(newState.tr.storedMarks);
          tr.setMeta('addToHistory', false);
          return tr;
        },
        props: {
          // Lo pegado recibe ids nuevos.
          transformPasted: (slice) => {
            const strip = (fragment) => {
              const out = [];
              fragment.forEach((node) => {
                if (node.isText) out.push(node);
                else if (!nodeTypes.has(node.type.name)) out.push(node.copy(strip(node.content)));
                else out.push(node.type.create({ ...node.attrs, [attr]: null }, strip(node.content), node.marks));
              });
              return Fragment.from(out);
            };
            return new Slice(strip(slice.content), slice.openStart, slice.openEnd);
          },
        },
      }),
    ];
  },
});
