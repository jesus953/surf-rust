// Nodos propios de Surf, copiados del bundle de Surf 0.5.18 (index-61d50517.js, función EEe).
// Mismos nombres, grupos, contenido, atributos y renderHTML: el HTML que sale es idéntico al de Surf.
// Lo que en Surf pinta un componente Svelte (resource, citation, surflet, websearch, button…) aquí se pinta con
// una vista sencilla; el dato guardado no cambia.
import { Node, mergeAttributes } from '@tiptap/core';

const dataAttr = (name, attr = `data-${name}`) => ({
  default: null,
  parseHTML: (el) => el.getAttribute(attr),
  renderHTML: (attrs) => (attrs[name] ? { [attr]: attrs[name] } : {}),
});

/** <generation data-id data-status> = envoltorio de una respuesta de la IA: prompt? output? loading? */
export const Generation = Node.create({
  name: 'generation',
  priority: 1000,
  group: 'block',
  content: 'prompt? output? loading?',
  selectable: true,
  draggable: true,
  addOptions: () => ({ HTMLAttributes: {} }),
  addAttributes() {
    return {
      id: dataAttr('id'),
      status: dataAttr('status'),
    };
  },
  parseHTML: () => [{ tag: 'generation' }],
  renderHTML({ HTMLAttributes }) {
    return ['generation', mergeAttributes(this.options.HTMLAttributes, HTMLAttributes), 0];
  },
});

/** <prompt data-id> = la pregunta que originó la respuesta (texto en línea). */
export const Prompt = Node.create({
  name: 'prompt',
  priority: 1000,
  group: 'block',
  content: 'inline*',
  selectable: true,
  draggable: true,
  addOptions: () => ({ HTMLAttributes: {} }),
  addAttributes() {
    return { id: dataAttr('id') };
  },
  parseHTML: () => [{ tag: 'prompt' }],
  renderHTML({ HTMLAttributes }) {
    return ['prompt', mergeAttributes(this.options.HTMLAttributes, HTMLAttributes), 0];
  },
});

/** <output data-id data-tooltip-target data-prompt> = el texto de la respuesta (bloques). */
export const Output = Node.create({
  name: 'output',
  priority: 1000,
  group: 'block',
  content: 'block*',
  selectable: true,
  draggable: true,
  defining: true,
  addOptions: () => ({ HTMLAttributes: {} }),
  addAttributes() {
    return {
      id: dataAttr('id'),
      tooltipTarget: dataAttr('tooltipTarget', 'data-tooltip-target'),
      prompt: dataAttr('prompt'),
    };
  },
  parseHTML: () => [{ tag: 'output' }],
  renderHTML({ HTMLAttributes }) {
    return ['output', mergeAttributes(this.options.HTMLAttributes, HTMLAttributes), 0];
  },
});

/** <loading data-text> = indicador «generando…» dentro de una generation. */
export const Loading = Node.create({
  name: 'loading',
  priority: 1000,
  group: 'block',
  inline: false,
  atom: true,
  selectable: false,
  draggable: false,
  addOptions: () => ({ HTMLAttributes: {} }),
  addAttributes() {
    return {
      text: {
        default: '',
        parseHTML: (el) => el.getAttribute('data-text'),
        renderHTML: (attrs) => (attrs.text ? { 'data-text': attrs.text } : {}),
      },
    };
  },
  parseHTML: () => [{ tag: 'loading' }],
  renderHTML({ HTMLAttributes }) {
    return ['loading', mergeAttributes(this.options.HTMLAttributes, HTMLAttributes)];
  },
  addNodeView() {
    return ({ node }) => {
      const dom = document.createElement('loading');
      dom.className = 'surf-loading';
      dom.contentEditable = 'false';
      const spinner = document.createElement('span');
      spinner.className = 'surf-spinner';
      const label = document.createElement('span');
      label.textContent = node.attrs.text || '';
      dom.append(spinner, label);
      return { dom };
    };
  },
});

/** <think expanded> = razonamiento plegable de la IA. (Surf guarda siempre expanded="true": se respeta.) */
export const Thinking = Node.create({
  name: 'thinking',
  priority: 1000,
  group: 'block',
  content: 'block*',
  draggable: true,
  addOptions: () => ({ HTMLAttributes: {} }),
  addAttributes() {
    return {
      expanded: {
        default: false,
        // Igual que Surf (devuelve un objeto, así que al guardar siempre sale "true").
        parseHTML: (el) => ({ expanded: el.getAttribute('expanded') === 'true' }),
        renderHTML: (attrs) => ({ expanded: attrs.expanded ? 'true' : 'false' }),
      },
    };
  },
  parseHTML: () => [{ tag: 'think' }],
  renderHTML({ HTMLAttributes }) {
    return ['think', mergeAttributes(this.options.HTMLAttributes, HTMLAttributes), 0];
  },
});

/** <button data-icon data-action> en línea (botones de las notas de bienvenida). */
export const ButtonNode = Node.create({
  name: 'button',
  priority: 1000,
  group: 'inline',
  inline: true,
  atom: true,
  selectable: false,
  draggable: false,
  addOptions: () => ({ HTMLAttributes: {}, onClick: null }),
  addAttributes() {
    return {
      text: {
        default: '',
        parseHTML: (el) => ({ text: el.textContent }),
        renderHTML: (attrs) => ({ text: attrs.text }),
      },
      icon: dataAttr('icon'),
      action: dataAttr('action'),
    };
  },
  parseHTML: () => [{ tag: 'button' }],
  renderHTML({ HTMLAttributes }) {
    return ['button', mergeAttributes(this.options.HTMLAttributes, HTMLAttributes)];
  },
  addNodeView() {
    return ({ node }) => {
      const dom = document.createElement('span');
      dom.className = 'surf-note-button';
      dom.contentEditable = 'false';
      const t = node.attrs.text;
      dom.textContent = (t && typeof t === 'object' ? t.text : t) || node.attrs.action || '';
      dom.addEventListener('click', () => this.options.onClick && this.options.onClick(node.attrs.action));
      return { dom };
    };
  },
});

/** <resource id data-type data-expanded> = tarjeta incrustada de un elemento de «Mis cosas». */
export const Resource = Node.create({
  name: 'resource',
  priority: 1000,
  group: 'block',
  inline: false,
  atom: true,
  selectable: false,
  draggable: true,
  addOptions: () => ({ HTMLAttributes: {}, onClick: null }),
  addAttributes() {
    return {
      id: {
        default: null,
        parseHTML: (el) => el.getAttribute('id'),
        renderHTML: (attrs) => (attrs.id ? { id: attrs.id } : {}),
      },
      type: dataAttr('type'),
      expanded: {
        default: undefined,
        parseHTML: (el) => el.getAttribute('data-expanded') === 'true',
        renderHTML: (attrs) => ({ 'data-expanded': attrs.expanded ? 'true' : undefined }),
      },
    };
  },
  parseHTML: () => [{ tag: 'resource' }],
  renderHTML({ HTMLAttributes }) {
    return ['resource', mergeAttributes(this.options.HTMLAttributes, HTMLAttributes)];
  },
  addNodeView() {
    return ({ node }) => {
      const dom = document.createElement('resource');
      dom.className = 'surf-embed';
      dom.contentEditable = 'false';
      dom.setAttribute('data-id', String(node.attrs.id));
      dom.setAttribute('data-type', String(node.attrs.type));
      const icon = document.createElement('span');
      icon.className = 'surf-embed-icon';
      const label = document.createElement('span');
      label.className = 'surf-embed-label';
      label.textContent = node.attrs.type || 'resource';
      const id = document.createElement('span');
      id.className = 'surf-embed-id';
      id.textContent = node.attrs.id || '';
      dom.append(icon, label, id);
      dom.addEventListener('click', () => this.options.onClick && this.options.onClick(node.attrs));
      return { dom };
    };
  },
});

const promptBlock = (name, type) =>
  Node.create({
    name,
    priority: 1000,
    group: 'block',
    inline: false,
    atom: true,
    selectable: false,
    draggable: false,
    addOptions: () => ({ HTMLAttributes: {} }),
    parseHTML: () => [{ tag: `div[data-type="${type}"]` }],
    renderHTML({ HTMLAttributes }) {
      return ['div', mergeAttributes(this.options.HTMLAttributes, { 'data-type': type }, HTMLAttributes)];
    },
  });
/** Avisos de las notas de bienvenida. */
export const UseAsDefaultBrowser = promptBlock('useAsDefaultBrowser', 'default-browser-prompt');
export const OpenStuff = promptBlock('openStuff', 'open-stuff-prompt');

/** <citation data-id data-info id info>N</citation> = cita numerada de una fuente. */
export const Citation = Node.create({
  name: 'citation',
  group: 'inline',
  inline: true,
  atom: true,
  draggable: true,
  addOptions: () => ({ HTMLAttributes: {}, onClick: null }),
  addAttributes() {
    return {
      id: { default: null, parseHTML: (el) => el.textContent },
      info: {
        default: null,
        parseHTML: (el) => {
          const raw = el.getAttribute('data-info');
          if (!raw) return undefined;
          try {
            return JSON.parse(decodeURIComponent(raw));
          } catch {
            return undefined;
          }
        },
      },
    };
  },
  parseHTML: () => [{ tag: 'citation' }],
  renderHTML({ node }) {
    // Igual que Surf: además de data-id/data-info vuelca los atributos tal cual (id="…" info="[object Object]").
    const { id, info } = node.attrs;
    return ['citation', { 'data-id': id, 'data-info': encodeURIComponent(JSON.stringify(info)), id, info }, id];
  },
  addNodeView() {
    return ({ node }) => {
      const dom = document.createElement('span');
      dom.setAttribute('data-citation-id', node.attrs.id);
      dom.className = 'surf-citation';
      dom.contentEditable = 'false';
      dom.textContent = node.attrs.id ?? '';
      dom.addEventListener('click', () => this.options.onClick && this.options.onClick(node.attrs));
      return { dom };
    };
  },
});

const embedView = (tag, labelOf) =>
  function addNodeView() {
    return ({ node }) => {
      const dom = document.createElement('div');
      dom.className = `surf-embed surf-embed-${tag}`;
      dom.contentEditable = 'false';
      const icon = document.createElement('span');
      icon.className = 'surf-embed-icon';
      const label = document.createElement('span');
      label.className = 'surf-embed-label';
      label.textContent = labelOf(node.attrs);
      dom.append(icon, label);
      return { dom };
    };
  };

/** <surflet data-resource-id data-prompt data-done data-name> = mini-aplicación generada. */
export const Surflet = Node.create({
  name: 'surflet',
  group: 'block',
  code: true,
  selectable: false,
  isolating: true,
  addOptions: () => ({ HTMLAttributes: {} }),
  addAttributes() {
    return {
      resourceId: dataAttr('resourceId', 'data-resource-id'),
      prompt: dataAttr('prompt'),
      done: {
        default: 'false',
        parseHTML: (el) => el.getAttribute('data-done'),
        renderHTML: (attrs) => ({ 'data-done': attrs.done === 'true' ? 'true' : 'false' }),
      },
      name: {
        default: 'Surflet',
        parseHTML: (el) => el.getAttribute('data-name'),
        renderHTML: (attrs) => (attrs.name ? { 'data-name': attrs.name } : {}),
      },
    };
  },
  parseHTML: () => [{ tag: 'surflet' }],
  renderHTML({ HTMLAttributes }) {
    return ['surflet', mergeAttributes(this.options.HTMLAttributes, HTMLAttributes)];
  },
  addNodeView: embedView('surflet', (a) => a.name || 'Surflet'),
});

/** <websearch data-query data-results data-done data-name data-limit> = resultados de búsqueda web. */
export const WebSearch = Node.create({
  name: 'websearch',
  group: 'block',
  code: true,
  selectable: false,
  isolating: true,
  addOptions: () => ({ HTMLAttributes: {} }),
  addAttributes() {
    return {
      query: dataAttr('query'),
      results: {
        default: null,
        parseHTML: (el) => {
          const raw = el.getAttribute('data-results');
          if (!raw) return null;
          try {
            return JSON.parse(raw);
          } catch {
            return null;
          }
        },
        renderHTML: (attrs) => (attrs.results ? { 'data-results': JSON.stringify(attrs.results) } : {}),
      },
      done: {
        default: 'false',
        parseHTML: (el) => el.getAttribute('data-done'),
        renderHTML: (attrs) => ({ 'data-done': attrs.done === 'true' ? 'true' : 'false' }),
      },
      name: {
        default: 'Web Search',
        parseHTML: (el) => el.getAttribute('data-name'),
        renderHTML: (attrs) => (attrs.name ? { 'data-name': attrs.name } : {}),
      },
      limit: {
        default: 5,
        parseHTML: (el) => {
          const raw = el.getAttribute('data-limit');
          return raw ? parseInt(raw, 10) : 5;
        },
        renderHTML: (attrs) => ({ 'data-limit': attrs.limit?.toString() || '5' }),
      },
    };
  },
  parseHTML: () => [{ tag: 'websearch' }],
  renderHTML({ HTMLAttributes }) {
    return ['websearch', mergeAttributes(this.options.HTMLAttributes, HTMLAttributes)];
  },
  addNodeView: embedView('websearch', (a) => `${a.name || 'Web Search'}${a.query ? ': ' + a.query : ''}`),
});

const inlineRef = (name, char, extraAttrs) =>
  Node.create({
    name,
    priority: name === 'mention' ? 101 : 100,
    group: 'inline',
    inline: true,
    selectable: false,
    atom: true,
    addOptions: () => ({ HTMLAttributes: { class: name }, onClick: null }),
    addAttributes() {
      return {
        id: dataAttr('id'),
        label: dataAttr('label'),
        ...extraAttrs,
      };
    },
    parseHTML() {
      return [{ tag: `span[data-type="${this.name}"]` }];
    },
    renderHTML({ node, HTMLAttributes }) {
      return [
        'span',
        mergeAttributes({ 'data-type': this.name }, this.options.HTMLAttributes, HTMLAttributes),
        `${char}${node.attrs.label ?? node.attrs.id}`,
      ];
    },
    renderText({ node }) {
      return `${char}${node.attrs.label ?? node.attrs.id}`;
    },
    addKeyboardShortcuts() {
      return {
        // Como en Surf: Retroceso sobre la mención la convierte en el carácter «@» / «#».
        Backspace: () =>
          this.editor.commands.command(({ tr, state }) => {
            let isRef = false;
            const { selection } = state;
            const { empty, anchor } = selection;
            if (!empty) return false;
            state.doc.nodesBetween(anchor - 1, anchor, (node, pos) => {
              if (node.type.name === this.name) {
                isRef = true;
                tr.insertText(char, pos, pos + node.nodeSize);
                return false;
              }
              return undefined;
            });
            return isRef;
          }),
      };
    },
  });

/** <span data-type="mention" class="mention" data-id data-label data-mention-type data-icon>@etiqueta</span> */
export const Mention = inlineRef('mention', '@', {
  mentionType: dataAttr('mentionType', 'data-mention-type'),
  icon: dataAttr('icon'),
});
// Nota: el nodo «hashtag» de Surf solo se registra con parseHashtags (el editor de notas no lo activa),
// así que aquí tampoco existe; un <span data-type="hashtag"> se conserva con el mecanismo genérico.

export const surfNodes = [
  ButtonNode, UseAsDefaultBrowser, OpenStuff, Mention, Resource, Citation, Surflet, WebSearch,
  Loading, Thinking, Output, Prompt, Generation,
];
