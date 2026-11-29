const routes = {
  '/ui': 'overview',
  '/ui/': 'overview',
  '/ui/overview': 'overview',
  '/ui/requests': 'requests',
  '/ui/models': 'models',
  '/ui/settings': 'settings',
};

export const paths = {
  overview: '/ui/',
  requests: '/ui/requests',
  models: '/ui/models',
  settings: '/ui/settings',
};

export function currentRoute() {
  const path = location.pathname.replace(/\/+$/, '') || '/ui';
  return routes[path] || 'overview';
}

export function navigate(path, { replace = false } = {}) {
  if (path === location.pathname) return;
  if (replace) history.replaceState({}, '', path);
  else history.pushState({}, '', path);
  window.dispatchEvent(new PopStateEvent('popstate'));
}

export function startRouter(onRoute) {
  const handler = () => onRoute(currentRoute());
  window.addEventListener('popstate', handler);
  document.addEventListener('click', (event) => {
    if (event.defaultPrevented || event.button !== 0) return;
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    const link = event.target.closest('a[data-nav]');
    if (!link) return;
    event.preventDefault();
    navigate(link.getAttribute('href'));
  });
  handler();
}
