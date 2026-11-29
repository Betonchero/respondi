const paths = {
  exchange: `
    <rect x="3" y="4" width="7" height="7" rx="1"/>
    <rect x="14" y="4" width="7" height="7" rx="1"/>
    <rect x="3" y="14" width="7" height="7" rx="1"/>
    <rect x="14" y="14" width="7" height="7" rx="1"/>
    <path d="M10 7.5h4M7.5 10v4"/>`,
  search: `
    <circle cx="11" cy="11" r="6"/>
    <path d="m16 16 4 4"/>`,
  close: `
    <path d="m6 6 12 12M18 6 6 18"/>`,
  copy: `
    <rect x="9" y="9" width="11" height="11" rx="1"/>
    <path d="M15 9V5H5v10h4"/>`,
  refresh: `
    <path d="M20 11a8 8 0 1 0-2.3 5.7"/>
    <path d="M20 4v7h-7"/>`,
  lock: `
    <rect x="5" y="11" width="14" height="9" rx="1"/>
    <path d="M8 11V8a4 4 0 0 1 8 0v3"/>`,
  arrow: `
    <path d="M5 12h14M13 6l6 6-6 6"/>`,
};

export function icon(name, className = '') {
  const body = paths[name] ?? '';
  return `<svg class="icon ${className}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">${body}</svg>`;
}
