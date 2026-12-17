// Menú «/» y barra flotante de selección, con el mismo DOM y clases que los componentes Svelte de Surf
// (svelte-1jix2oh y svelte-aff0u2) para que se les aplique su CSS original. Surf los coloca con tippy.js;
// aquí se colocan a mano (mismo sitio: 10 px bajo el «/», 10 px sobre la selección).
import { Extension } from '@tiptap/core';
import { Plugin, PluginKey } from '@tiptap/pm/state';
import { Suggestion } from '@tiptap/suggestion';
import { icon } from './icons.js';
import { t } from './i18n.js';

const el = (tag, cls, html) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (html != null) e.innerHTML = html;
  return e;
};

// ---------------------------------------------------------------------------------------------------------
// Menú «/»
// ---------------------------------------------------------------------------------------------------------
const S = 'svelte-1jix2oh';

/** Elementos del menú, copiados de Surf (id, icono, título, sección, palabras clave, atajo). */
export const SLASH_ITEMS = [
  { id: 'autocomplete', icon: 'cursor', title: 'Ask Surf...', section: 'Smart Note', keywords: ['ai', 'surf', '@', 'smart', 'ask'], tagline: 'ctrl + ↵', ai: true },
  { id: 'suggestions', icon: 'sparkles', title: 'Get Suggestions', section: 'Smart Note', keywords: ['ai', 'surf', 'smart'], tagline: 'space', ai: true },
  { id: 'mention-context', icon: 'mention', title: 'Mention Context', section: 'Smart Note', keywords: ['ai', 'surf', 'smart', 'context', 'space', 'stuff', '@'], tagline: '@', ai: true,
    command: (editor, range) => editor.chain().deleteRange(range).focus().insertContent('@').run() },
  { id: 'plain-text', icon: 'paragraph', title: 'Plain Text', section: 'Basic Elements', keywords: ['plain', 'text', 'paragraph', 'p'],
    command: (editor, range) => editor.chain().focus().deleteRange(range).setParagraph().run() },
  { id: 'heading-1', icon: 'h1', title: 'Heading 1', section: 'Basic Elements', keywords: ['1', 'first', 'heading', 'title', 'header', '#'], tagline: '#',
    command: (editor, range) => editor.chain().focus().deleteRange(range).setNode('heading', { level: 1 }).run() },
  { id: 'heading-2', icon: 'h2', title: 'Heading 2', section: 'Basic Elements', keywords: ['2', 'second', 'heading', 'title', 'header', '##'], tagline: '##',
    command: (editor, range) => editor.chain().focus().deleteRange(range).setNode('heading', { level: 2 }).run() },
  { id: 'heading-3', icon: 'h3', title: 'Heading 3', section: 'Basic Elements', keywords: ['3', 'third', 'heading', 'title', 'header', '###'], tagline: '###',
    command: (editor, range) => editor.chain().focus().deleteRange(range).setNode('heading', { level: 3 }).run() },
  { id: 'list-bulleted', icon: 'list', title: 'Bulleted List', section: 'Basic Elements', keywords: ['list', 'bullet', '-', 'unordered', '•'], tagline: '‒',
    command: (editor, range) => editor.chain().deleteRange(range).focus().toggleBulletList().run() },
  { id: 'list-numbered', icon: 'list-numbered', title: 'Numbered List', section: 'Basic Elements', keywords: ['list', 'numbered', 'ordered', '1.', '2.', '3.', '4.', '5.', '6.', '7.', '8.', '9.', '10.'], tagline: '1.',
    command: (editor, range) => editor.chain().deleteRange(range).focus().toggleOrderedList().run() },
  { id: 'list-tasks', icon: 'list-check', title: 'To-Do List', section: 'Basic Elements', keywords: ['list', 'tasks', 'to do', 'checked', 'unchecked', '[]'], tagline: '[]',
    command: (editor, range) => editor.chain().deleteRange(range).focus().toggleTaskList().run() },
  { id: 'details-block', icon: 'list-details', title: 'Toggle List', section: 'Basic Elements', keywords: ['list', 'block', '>', 'details', 'summary'], tagline: '>',
    command: (editor, range) => editor.chain().deleteRange(range).focus().setDetails().run() },
  { id: 'table-block', icon: 'table', title: 'Table', section: 'Basic Elements', keywords: ['table', 'grid', '|'], tagline: '',
    command: (editor, range) => editor.chain().deleteRange(range).focus().insertTable().run() },
  { id: 'blockquote', icon: 'quote', title: 'Blockquote', section: 'Basic Elements', keywords: ['quote', '|'], tagline: '|',
    command: (editor, range) => editor.chain().deleteRange(range).focus().toggleBlockquote().run() },
  { id: 'code-block', icon: 'code-block', title: 'Code Block', section: 'Basic Elements', keywords: ['code', 'block', '```'], tagline: '```',
    command: (editor, range) => editor.chain().deleteRange(range).focus().toggleCodeBlock().run() },
  { id: 'divider', icon: 'minus', title: 'Divider', section: 'Basic Elements', keywords: ['divider', 'horizontal rule', 'line', '---'], tagline: '---',
    command: (editor, range) => editor.chain().deleteRange(range).focus().setHorizontalRule().run() },
];

export function filterSlashItems(query, aiEnabled) {
  const q = (query || '').toLowerCase();
  return SLASH_ITEMS.filter((item) => {
    if (item.ai && !aiEnabled) return false;
    return item.title.toLowerCase().includes(q) || t(item.title).toLowerCase().includes(q) || item.keywords.some((k) => k.includes(q));
  });
}

class SlashMenu {
  constructor({ onSelect }) {
    this.onSelect = onSelect;
    this.items = [];
    this.index = 0;
    this.root = el('div', 'surf-popup surf-slash-popup');
    this.root.setAttribute('data-tippy-root', '');
    this.container = el('div', `slash-container ${S}`);
    this.list = el('div', `slash-list ${S}`);
    this.list.tabIndex = -1;
    this.list.setAttribute('role', 'listbox');
    this.list.setAttribute('aria-labelledby', 'slash-command-menu');
    this.container.append(this.list);
    this.root.append(this.container);
    // No quitar el foco al editor al pulsar en el menú.
    this.root.addEventListener('mousedown', (e) => e.preventDefault());
    document.body.append(this.root);
  }
  setItems(items) {
    this.items = items;
    this.index = 0;
    this.render();
  }
  render() {
    this.list.textContent = '';
    this.rows = [];
    if (!this.items.length) {
      const row = el('div', `slash-item ${S}`);
      row.append(el('p', `slash-item-title ${S}`, null));
      row.firstChild.textContent = t('Nothing found');
      this.list.append(row);
      return;
    }
    let section = null;
    this.items.forEach((item, i) => {
      const name = item.section ?? 'General';
      if (name !== section) {
        section = name;
        const head = el('div', `slash-section ${S}`);
        head.textContent = t(name);
        this.list.append(head);
      }
      const row = el('div', `slash-item ${i === this.index ? 'slash-item-selected' : ''} ${S}`);
      row.id = `listbox-option-${i}`;
      const content = el('div', `slash-item-content ${S}`);
      content.append(el('div', `slash-item-icon ${S}`, icon(item.icon, 18)));
      const title = el('p', `slash-item-title ${S}`);
      title.textContent = t(item.title);
      content.append(title);
      row.append(content);
      if (item.tagline) {
        const tag = el('div', `slash-item-tagline ${S}`);
        tag.textContent = item.tagline;
        row.append(tag);
      }
      row.addEventListener('mouseenter', () => this.select(i, false));
      row.addEventListener('click', () => this.onSelect(item));
      this.list.append(row);
      this.rows.push(row);
    });
  }
  select(i, scroll = true) {
    if (!this.items.length) return;
    this.index = (i + this.items.length) % this.items.length;
    this.rows.forEach((row, k) => row.classList.toggle('slash-item-selected', k === this.index));
    this.list.setAttribute('aria-activedescendant', `listbox-option-${this.index}`);
    if (scroll) this.rows[this.index]?.scrollIntoView?.({ block: 'nearest' });
  }
  onKeyDown(event) {
    switch (event.key) {
      case 'ArrowUp':
        event.preventDefault();
        this.select(this.index - 1);
        return true;
      case 'ArrowDown':
        event.preventDefault();
        this.select(this.index + 1);
        return true;
      case 'Enter':
        event.preventDefault();
        if (this.items[this.index]) this.onSelect(this.items[this.index]);
        return true;
      default:
        return false;
    }
  }
  place(rect) {
    if (!rect) return;
    const gap = 10;
    this.root.style.display = '';
    const h = this.container.offsetHeight || 0;
    const w = this.container.offsetWidth || 0;
    const vw = document.documentElement.clientWidth;
    const vh = document.documentElement.clientHeight;
    let top = rect.bottom + gap;
    if (top + h > vh - 4 && rect.top - gap - h >= 4) top = rect.top - gap - h; // sin sitio abajo: arriba
    let left = Math.min(rect.left, vw - w - 5);
    this.root.style.transform = `translate(${Math.max(5, Math.round(left))}px, ${Math.round(Math.max(4, top))}px)`;
  }
  hide() {
    this.root.style.display = 'none';
  }
  get visible() {
    return this.root.isConnected && this.root.style.display !== 'none';
  }
  destroy() {
    this.root.remove();
  }
}

export const slashKey = new PluginKey('slash');

export const SlashCommands = Extension.create({
  name: 'slash',
  addOptions: () => ({ isAiEnabled: () => false, onCommand: () => {} }),
  addStorage: () => ({ open: false }),
  addProseMirrorPlugins() {
    const ext = this;
    return [
      Suggestion({
        pluginKey: slashKey,
        editor: this.editor,
        char: '/',
        allowSpaces: true,
        decorationClass: 'suggestion',
        decorationContent: t('filter or search stuff…'),
        items: ({ query }) => filterSlashItems(query, ext.options.isAiEnabled()),
        command: ({ editor, range, props }) => {
          const item = props.item;
          if (item.command) item.command(editor, range);
          else {
            editor.chain().deleteRange(range).focus().run();
            ext.options.onCommand(item.id);
          }
        },
        render: () => {
          let menu = null;
          let dismissed = false;
          let lastRect = null;
          const update = (props) => {
            // Como «dismissOnSpace» de Surf: un espacio sin ninguna coincidencia cierra el menú.
            if (/\s/.test(props.query) && !props.items.length) dismissed = true;
            if (dismissed) {
              menu.hide();
              ext.storage.open = false;
              return;
            }
            menu.setItems(props.items);
            lastRect = props.clientRect?.() || lastRect;
            menu.place(lastRect);
            ext.storage.open = true;
          };
          return {
            onStart: (props) => {
              dismissed = false;
              menu = new SlashMenu({ onSelect: (item) => props.command({ item }) });
              menu.onSelect = (item) => currentCommand({ item });
              currentCommand = props.command;
              update(props);
            },
            onUpdate: (props) => {
              currentCommand = props.command;
              update(props);
            },
            onKeyDown: ({ event }) => {
              if (!menu || !menu.visible) return false;
              if (event.key === 'Escape') {
                dismissed = true;
                menu.hide();
                ext.storage.open = false;
                return true;
              }
              return menu.onKeyDown(event);
            },
            onExit: () => {
              menu?.destroy();
              menu = null;
              ext.storage.open = false;
            },
          };
        },
      }),
    ];
  },
});
let currentCommand = () => {};

// ---------------------------------------------------------------------------------------------------------
// Barra flotante de selección (negrita, cursiva, subrayado, tachado, código, enlace)
// ---------------------------------------------------------------------------------------------------------
const B = 'svelte-aff0u2';
const BUTTONS = [
  { name: 'bold', icon: 'bold', title: 'Bold (ctrl + B)', run: (e) => e.chain().focus().toggleBold().run() },
  { name: 'italic', icon: 'italic', title: 'Italic (ctrl + I)', run: (e) => e.chain().focus().toggleItalic().run() },
  { name: 'underline', icon: 'underline', size: 20, title: 'Underline (ctrl + U)', run: (e) => e.chain().focus().toggleUnderline().run() },
  { name: 'strike', icon: 'strike', title: 'Strike-through (ctrl + Shift + S)', run: (e) => e.chain().focus().toggleStrike().run() },
  { name: 'code', icon: 'code', title: 'Code', run: (e) => e.chain().focus().toggleCode().run() },
  { name: 'link', icon: 'link', title: 'Link (ctrl + K)', run: null },
];
export const bubbleKey = new PluginKey('bubbleMenu');

class BubbleMenuView {
  constructor(editor, view, storage) {
    this.editor = editor;
    this.view = view;
    this.storage = storage;
    this.mode = 'format';
    this.preventHide = false;
    this.timer = null;

    this.root = el('div', 'surf-popup surf-bubble-popup');
    this.root.setAttribute('data-tippy-root', '');
    this.root.style.display = 'none';
    this.wrapper = el('div', `bubble-menu-wrapper ${B}`);
    this.root.append(this.wrapper);
    this.root.addEventListener('mousedown', (e) => {
      this.preventHide = true;
      if (e.target.tagName !== 'INPUT') e.preventDefault();
    }, true);
    (view.dom.closest('.editor-wrapper') || view.dom.parentElement || document.body).append(this.root);

    this.onFocus = () => setTimeout(() => this.update(this.view));
    this.onBlur = ({ event }) => {
      if (this.preventHide) {
        this.preventHide = false;
        return;
      }
      if (event?.relatedTarget && this.root.contains(event.relatedTarget)) return;
      this.hide();
    };
    editor.on('focus', this.onFocus);
    editor.on('blur', this.onBlur);
    this.onDragStart = () => this.hide();
    view.dom.addEventListener('dragstart', this.onDragStart);
    this.renderFormat();
  }

  renderFormat() {
    this.mode = 'format';
    this.wrapper.textContent = '';
    const menu = el('div', `bubble-menu ${B}`);
    const section = el('div', `menu-section ${B}`);
    this.buttons = {};
    for (const b of BUTTONS) {
      const btn = el('button', B, icon(b.icon, b.size || 18));
      btn.type = 'button';
      btn.title = b.title;
      btn.addEventListener('click', () => {
        if (b.name === 'link') this.openLink();
        else {
          b.run(this.editor);
          this.refreshActive();
        }
      });
      this.buttons[b.name] = btn;
      section.append(btn);
    }
    menu.append(section);
    this.wrapper.append(menu);
    this.refreshActive();
  }

  refreshActive() {
    if (this.mode !== 'format') return;
    for (const [name, btn] of Object.entries(this.buttons)) btn.classList.toggle('active', this.editor.isActive(name));
  }

  /** Modo enlace: campo de URL (Intro aplica; vacío quita el enlace; Esc vuelve). */
  openLink() {
    this.mode = 'link';
    this.wrapper.textContent = '';
    const menu = el('div', `link-menu not-prose ${B}`);
    const row = el('div', `input-wrapper ${B}`);
    const input = el('input', B);
    input.placeholder = t('Enter a URL or search your stuff');
    input.value = this.editor.getAttributes('link').href || '';
    const go = el('button', B, icon('arrow.right', 18));
    go.type = 'button';
    const apply = () => {
      const href = input.value.trim();
      const chain = this.editor.chain().focus().extendMarkRange('link');
      if (href) chain.setLink({ href: /^[a-z][a-z0-9+.-]*:|^[/#?]/i.test(href) ? href : `https://${href}` }).run();
      else chain.unsetLink().run();
      this.renderFormat();
      this.place();
    };
    input.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') {
        e.preventDefault();
        apply();
      } else if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        this.renderFormat();
        this.editor.commands.focus();
        this.place();
      }
    });
    input.addEventListener('blur', (e) => {
      if (this.root.contains(e.relatedTarget)) return;
      setTimeout(() => {
        if (this.mode === 'link' && !this.root.contains(document.activeElement)) {
          this.renderFormat();
          if (!this.view.hasFocus()) this.hide();
        }
      }, 0);
    });
    go.addEventListener('click', apply);
    row.append(input, go);
    menu.append(row);
    this.wrapper.append(menu);
    this.show();
    this.place();
    setTimeout(() => input.focus(), 0);
  }

  shouldShow() {
    const { state } = this.view;
    const { selection, doc } = state;
    const { empty, from, to } = selection;
    if (this.mode === 'link' && this.root.contains(document.activeElement)) return true;
    const emptyText = !doc.textBetween(from, to).length && selection.$from != null && selection.node == null;
    const focused = this.view.hasFocus() || this.root.contains(document.activeElement);
    if (!focused || empty || emptyText || !this.editor.isEditable) return false;
    if (selection.node) return false; // imagen, tarjeta…: sin barra de formato
    if (selection.$from.parent.type.spec.code) return false;
    return true;
  }

  update(view, oldState) {
    this.view = view;
    const { state } = view;
    const selChanged = !oldState || !oldState.selection.eq(state.selection);
    const docChanged = !oldState || !oldState.doc.eq(state.doc);
    if (!selChanged && !docChanged) return;
    clearTimeout(this.timer);
    if (view.composing) return;
    const hasRange = state.selection.from !== state.selection.to;
    // Surf espera 250 ms antes de enseñar la barra (updateDelay).
    this.timer = setTimeout(() => this.apply(), hasRange && this.root.style.display === 'none' ? 250 : 0);
  }

  apply() {
    if (!this.root.isConnected) return;
    if (!this.shouldShow()) {
      this.hide();
      return;
    }
    this.refreshActive();
    this.show();
    this.place();
  }

  place() {
    if (this.root.style.display === 'none') return;
    const host = this.root.parentElement;
    if (!host || !host.getBoundingClientRect) return;
    const { from, to } = this.view.state.selection;
    let a, b;
    try {
      a = this.view.coordsAtPos(from);
      b = this.view.coordsAtPos(to, -1);
    } catch {
      return;
    }
    const hostRect = host.getBoundingClientRect();
    const top = Math.min(a.top, b.top);
    const bottom = Math.max(a.bottom, b.bottom);
    const left = Math.min(a.left, b.left);
    const right = Math.max(a.right, b.right);
    const w = this.wrapper.offsetWidth;
    const h = this.wrapper.offsetHeight;
    const gap = 10;
    let x = (left + right) / 2 - w / 2;
    x = Math.max(hostRect.left + 5, Math.min(x, hostRect.left + host.clientWidth - w - 5));
    let y = top - gap - h;
    if (y < hostRect.top + 4) y = bottom + gap; // sin sitio arriba: debajo
    this.root.style.transform = `translate(${Math.round(x - hostRect.left + host.scrollLeft)}px, ${Math.round(y - hostRect.top + host.scrollTop)}px)`;
  }

  show() {
    this.root.style.display = '';
    this.storage.open = true;
  }
  hide() {
    this.root.style.display = 'none';
    this.storage.open = false;
    if (this.mode !== 'format') this.renderFormat();
  }
  destroy() {
    clearTimeout(this.timer);
    this.editor.off('focus', this.onFocus);
    this.editor.off('blur', this.onBlur);
    this.view.dom.removeEventListener('dragstart', this.onDragStart);
    this.root.remove();
  }
}

export const BubbleMenu = Extension.create({
  name: 'bubbleMenu',
  addStorage: () => ({ open: false, view: null }),
  addKeyboardShortcuts() {
    return {
      // Ctrl+K: abre el campo de enlace de la barra (con texto seleccionado).
      'Mod-k': () => {
        const v = this.storage.view;
        if (!v || this.editor.state.selection.empty) return false;
        v.apply();
        if (this.storage.open) v.openLink();
        return true;
      },
    };
  },
  addProseMirrorPlugins() {
    const ext = this;
    return [
      new Plugin({
        key: bubbleKey,
        view: (view) => {
          const menu = new BubbleMenuView(ext.editor, view, ext.storage);
          ext.storage.view = menu;
          return {
            update: (v, old) => menu.update(v, old),
            destroy: () => {
              menu.destroy();
              ext.storage.view = null;
            },
          };
        },
      }),
    ];
  },
});
