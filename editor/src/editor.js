// Montaje del editor: mismas extensiones y opciones que la función EEe() del bundle de Surf 0.5.18.
import { Editor, wrappingInputRule, mergeAttributes } from '@tiptap/core';
import { EditorState } from '@tiptap/pm/state';
import { DOMParser as PMDOMParser } from '@tiptap/pm/model';
import StarterKit from '@tiptap/starter-kit';
import Underline from '@tiptap/extension-underline';
import Link from '@tiptap/extension-link';
import Blockquote from '@tiptap/extension-blockquote';
import CodeBlockLowlight from '@tiptap/extension-code-block-lowlight';
import Table from '@tiptap/extension-table';
import TableRow from '@tiptap/extension-table-row';
import TableHeader from '@tiptap/extension-table-header';
import TableCell from '@tiptap/extension-table-cell';
import TaskItem from '@tiptap/extension-task-item';
import TaskList from '@tiptap/extension-task-list';
import ListKeymap from '@tiptap/extension-list-keymap';
import Image from '@tiptap/extension-image';
import Placeholder from '@tiptap/extension-placeholder';
import { common, createLowlight } from 'lowlight';

import { surfNodes } from './schema/surf-nodes.js';
import { Details, DetailsSummary, DetailsContent, detailsInputRule } from './schema/details.js';
import { UniqueID, LOAD_META } from './schema/unique-id.js';
import { preserveExtensions, prepareForLoad, createExactSerializer, serializeDoc } from './schema/preserve.js';
import { FloatyInput, TrailingParagraph, DragHandle, TableAddRowColumn, LinkClicks, PasteHandler, KeyboardHandler } from './plugins.js';
import { SlashCommands, BubbleMenu } from './menus.js';
import { t } from './i18n.js';

export { LOAD_META };

const SURF_RESOURCE = 'surf://resource/';

// Misma validación de href que la marca link de tiptap/Surf (protocolos habituales + surf:).
const ATTR_WHITESPACE = /[\u0000- \u00A0\u1680\u180E\u2000-\u2029\u205F\u3000]/g;
const PROTOCOLS = ['http', 'https', 'ftp', 'ftps', 'mailto', 'tel', 'callto', 'sms', 'cid', 'xmpp', 'surf'];
const ALLOWED_URI = new RegExp(`^(?:(?:${PROTOCOLS.join('|')}):|[^a-z]|[a-z0-9+.\\-]+(?:[^a-z+.\\-:]|$))`, 'i');
export const isAllowedUri = (uri) => !uri || !!uri.replace(ATTR_WHITESPACE, '').match(ALLOWED_URI);

/**
 * @param {object} o
 * @param {Element} o.element        contenedor (hijo de .editor-wrapper)
 * @param {object}  o.host           funciones que conectan con el puente (ver main.js)
 */
export function createSurfEditor({ element, host }) {
  const lowlight = createLowlight(common);

  /** Imagen de Surf + data: URL + traducción de surf://resource/<id> solo en la vista (el documento no cambia). */
  const SurfImage = Image.extend({
    addNodeView() {
      return ({ node, HTMLAttributes }) => {
        const dom = document.createElement('img');
        const apply = (n, attrs) => {
          for (const [k, v] of Object.entries(attrs)) if (k !== 'src' && v != null) dom.setAttribute(k, v);
          dom.dataset.surfSrc = n.attrs.src || '';
          dom.setAttribute('src', host.resolveSrc(n.attrs.src || ''));
        };
        apply(node, HTMLAttributes);
        return {
          dom,
          update: (updated) => {
            if (updated.type.name !== 'image') return false;
            for (const k of ['alt', 'title']) {
              if (updated.attrs[k] == null) dom.removeAttribute(k);
              else dom.setAttribute(k, updated.attrs[k]);
            }
            dom.dataset.surfSrc = updated.attrs.src || '';
            dom.setAttribute('src', host.resolveSrc(updated.attrs.src || ''));
            return true;
          },
        };
      };
    },
  }).configure({ allowBase64: true });

  const extensions = [
    StarterKit.configure({
      heading: { levels: [1, 2, 3] },
      dropcursor: { color: 'var(--contrast-color)', width: 2 },
      codeBlock: false,
      blockquote: false,
    }),
    Underline,
    Link.configure({ openOnClick: false, protocols: ['surf'], HTMLAttributes: { target: '_blank' } }),
    CodeBlockLowlight.configure({ lowlight }),
    // En Surf la cita se escribe con «| » (el «> » crea una lista plegable).
    Blockquote.extend({
      addInputRules() {
        return [wrappingInputRule({ find: /^\s*\|\s$/, type: this.type })];
      },
    }),
    Details.extend({
      addInputRules() {
        return [detailsInputRule()];
      },
    }),
    DetailsSummary,
    DetailsContent,
    Table.configure({ resizable: true }),
    TableRow,
    TableHeader,
    TableCell,
    TableAddRowColumn,
    Placeholder.configure({
      placeholder: ({ node }) => (node.type.name === 'detailsSummary' ? t('Toggle') : host.placeholder()),
    }),
    UniqueID,
    ...preserveExtensions,
    DragHandle,
    SlashCommands.configure({ isAiEnabled: () => host.aiEnabled(), onCommand: (id) => host.onSlashCommand(id) }),
    TaskItem,
    TaskList,
    ListKeymap,
    TrailingParagraph,
    ...surfNodes.map((n) => (['button', 'resource', 'citation'].includes(n.name) ? n.configure({ onClick: (data) => host.onNodeClick(n.name, data) }) : n)),
    SurfImage,
    FloatyInput.configure({
      onFirstLineChanged: (v) => host.onFirstLine(v),
      onLastLineVisibilityChanged: (v) => host.onLastLineVisible(v),
    }),
    PasteHandler,
    LinkClicks.configure({ onOpen: (data) => host.onOpenLink(data) }),
    BubbleMenu,
    KeyboardHandler.configure({
      isAskEnabled: () => host.askEnabled(),
      isFirstLine: () => host.isFirstLine(),
      isFloatingLine: () => {
        const { selection } = editor.state;
        const { $anchor, empty } = selection;
        return empty && $anchor.depth === 1 && $anchor.parent.isTextblock && !$anchor.parent.type.spec.code && !$anchor.parent.textContent;
      },
      onAsk: () => host.onAsk(),
      onSuggestions: () => host.onSuggestions(),
    }),
  ];

  const editor = new Editor({
    element,
    extensions,
    content: '',
    editable: true,
    autofocus: false,
    editorProps: {
      attributes: { 'aria-label': 'Rich-Text Editor', role: 'textbox' },
    },
  });

  const schema = editor.schema;
  const exact = createExactSerializer(schema);
  const parser = PMDOMParser.fromSchema(schema);

  /** HTML → documento de ProseMirror, conservando lo que el esquema no conoce. */
  function parseNote(html) {
    const body = new window.DOMParser().parseFromString(`<body>${html ?? ''}</body>`, 'text/html').body;
    // Igual que tiptap (elementFromString): fuera los saltos de línea sueltos entre etiquetas.
    const strip = (node) => {
      for (let i = node.childNodes.length - 1; i >= 0; i -= 1) {
        const child = node.childNodes[i];
        if (child.nodeType === 3 && child.nodeValue && /^(\n\s\s|\n)$/.test(child.nodeValue)) node.removeChild(child);
        else if (child.nodeType === 1) strip(child);
      }
    };
    strip(body);
    prepareForLoad(body, { isAllowedUri });
    return parser.parse(body, {});
  }

  /** Documento → HTML de guardado (idéntico a editor.getHTML() de Surf + elementos conservados). */
  function toHTML(doc = editor.state.doc) {
    const container = serializeDoc(doc, exact);
    const base = host.resourceBase();
    if (base) {
      container.querySelectorAll('img[src]').forEach((img) => {
        const src = img.getAttribute('src');
        if (src.startsWith(base)) img.setAttribute('src', SURF_RESOURCE + src.slice(base.length));
      });
    }
    return container.innerHTML;
  }

  /** Sustituye la nota entera: estado nuevo (sin historial de deshacer de la nota anterior). */
  function load(html) {
    const doc = parseNote(html);
    const state = EditorState.create({ schema, doc, plugins: editor.state.plugins });
    editor.view.updateState(state);
    // Las decoraciones (línea activa, marcador de posición) dependen de una transacción: se fuerza una neutra.
    editor.view.dispatch(editor.state.tr.setMeta(LOAD_META, true).setMeta('addToHistory', false));
  }

  return { editor, schema, parseNote, toHTML, load };
}

export { mergeAttributes };
