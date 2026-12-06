import { icon } from '../icons.js';
import { escapeHtml } from '../format.js';

let current = null;

export function openModal({ title, subtitle = '', actions = '', body, onMount }) {
  closeModal({ restore: false });

  const previous = document.activeElement;
  const dialog = document.createElement('dialog');
  dialog.className = 'modal';
  dialog.setAttribute('aria-labelledby', 'modal-title');
  dialog.innerHTML = `
    <div class="modal__head">
      <div>
        <h2 class="modal__title" id="modal-title">${escapeHtml(title)}</h2>
        ${subtitle ? `<div class="modal__sub">${escapeHtml(subtitle)}</div>` : ''}
      </div>
      <div class="page-actions">
        ${actions}
        <button class="btn btn--ghost btn--icon" type="button" data-modal-close aria-label="Close">${icon('close')}</button>
      </div>
    </div>
    <div class="modal__body">${body}</div>
  `;

  document.body.append(dialog);

  const close = () => closeModal();
  dialog.querySelector('[data-modal-close]').addEventListener('click', close);
  dialog.addEventListener('cancel', (event) => {
    event.preventDefault();
    close();
  });
  dialog.addEventListener('click', (event) => {
    const bounds = dialog.getBoundingClientRect();
    const outside =
      event.clientX < bounds.left ||
      event.clientX > bounds.right ||
      event.clientY < bounds.top ||
      event.clientY > bounds.bottom;
    if (outside) close();
  });

  current = { dialog, previous };
  dialog.showModal();
  onMount?.(dialog);
  dialog.querySelector('[data-modal-close]')?.focus();
}

export function closeModal({ restore = true } = {}) {
  if (!current) return;
  const { dialog, previous } = current;
  current = null;
  dialog.close();
  dialog.remove();
  if (restore && previous?.isConnected) previous.focus();
}
