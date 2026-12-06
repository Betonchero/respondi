import { icon } from '../icons.js';
import { escapeHtml } from '../format.js';

let current = null;

export function openDrawer({ title, subtitle = '', actions = '', body, onMount }) {
  closeDrawer({ restore: false });

  const previous = document.activeElement;
  const root = document.createElement('div');
  root.className = 'drawer-root';
  root.innerHTML = `
    <aside class="drawer" role="dialog" aria-modal="true" aria-labelledby="drawer-title">
      <div class="drawer__head">
        <div>
          <h2 class="drawer__title" id="drawer-title">${escapeHtml(title)}</h2>
          ${subtitle ? `<div class="drawer__sub">${escapeHtml(subtitle)}</div>` : ''}
        </div>
        <div class="page-actions">
          ${actions}
          <button class="btn btn--ghost btn--icon" type="button" data-drawer-close aria-label="Close">${icon('close')}</button>
        </div>
      </div>
      <div class="drawer__body">${body}</div>
    </aside>
  `;

  document.body.append(root);

  const close = () => closeDrawer();
  const onKey = (event) => {
    if (document.querySelector('dialog[open]')) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      close();
      return;
    }
    if (event.key === 'Tab') trapTab(root, event);
  };

  document.addEventListener('keydown', onKey);
  root.querySelector('[data-drawer-close]').addEventListener('click', close);

  current = { root, previous, onKey };
  onMount?.(root);
  root.querySelector('[data-drawer-close]').focus();
}

export function closeDrawer({ restore = true } = {}) {
  if (!current) return;
  const { root, previous, onKey } = current;
  document.removeEventListener('keydown', onKey);
  root.remove();
  current = null;
  if (restore && previous?.isConnected) previous.focus();
}

function trapTab(root, event) {
  const focusable = [
    ...root.querySelectorAll(
      'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])',
    ),
  ].filter((element) => element.offsetParent !== null);

  if (focusable.length === 0) return;
  const first = focusable[0];
  const last = focusable[focusable.length - 1];

  if (event.shiftKey && document.activeElement === first) {
    event.preventDefault();
    last.focus();
  } else if (!event.shiftKey && document.activeElement === last) {
    event.preventDefault();
    first.focus();
  }
}
