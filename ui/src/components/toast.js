let root = null;

function ensureRoot() {
  if (root?.isConnected) return root;
  root = document.createElement('div');
  root.className = 'toast-root';
  root.setAttribute('aria-live', 'polite');
  document.body.append(root);
  return root;
}

export function toast(message) {
  const host = ensureRoot();
  const item = document.createElement('div');
  item.className = 'toast';
  item.textContent = message;
  host.append(item);
  setTimeout(() => item.remove(), 3200);
}
