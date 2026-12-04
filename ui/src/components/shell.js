import { icon } from '../icons.js';
import { escapeHtml, number, uptime } from '../format.js';
import { paths } from '../router.js';
import {
  applyTheme,
  currentTheme,
  setTheme,
  storedTheme,
  systemTheme,
} from '../theme-mode.js';

const navItems = [
  { route: 'overview', label: 'Overview', href: paths.overview },
  { route: 'requests', label: 'Requests', href: paths.requests },
  { route: 'models', label: 'Models', href: paths.models },
  { route: 'settings', label: 'Settings', href: paths.settings },
];

const connections = {
  live: ['lamp--live', 'live'],
  connecting: ['lamp--warn', 'connecting'],
  reconnecting: ['lamp--warn', 'reconnecting'],
  offline: ['lamp--error', 'offline'],
};

let els = {};
let lastState = null;

export function renderShell(root, { onLock }) {
  root.innerHTML = `
    <div class="app">
      <header class="spine">
        <a class="wordmark" href="${paths.overview}" data-nav>
          ${icon('exchange')}
          <span class="wordmark__name">respondi</span>
        </a>
        <span class="spine__divider"></span>
        <span class="live" id="live-status"></span>
        <div class="spine__meta">
          <div class="spine__stat"><span>requests</span><strong id="stat-requests">—</strong></div>
          <div class="spine__stat"><span>errors</span><strong id="stat-errors">—</strong></div>
          <div class="spine__stat"><span>uptime</span><strong id="stat-uptime">—</strong></div>
          <button class="btn btn--ghost btn--icon" id="theme" type="button" aria-label="Dark theme" aria-pressed="false">${icon('moon')}</button>
          <button class="btn btn--ghost btn--icon" id="lock" type="button" title="Lock dashboard" aria-label="Lock dashboard">${icon('lock')}</button>
        </div>
      </header>
      <div class="body">
        <aside class="rail">
          <nav class="nav" aria-label="Sections">
            <div class="nav__label">Patch bay</div>
            ${navItems
              .map(
                (item, index) => `
              <a class="nav__item" href="${item.href}" data-nav data-route="${item.route}">
                <span class="jack" aria-hidden="true"><span class="jack__pin"></span></span>
                <span>${item.label}</span>
                <span class="nav__code">${String(index + 1).padStart(2, '0')}</span>
              </a>`,
              )
              .join('')}
          </nav>
          <div class="rail__foot">
            <div class="rail__status" id="rail-status"></div>
            <div class="rail__version" id="rail-version"></div>
          </div>
        </aside>
        <main class="main" id="main" tabindex="-1"></main>
      </div>
    </div>
  `;

  els = {
    live: root.querySelector('#live-status'),
    requests: root.querySelector('#stat-requests'),
    errors: root.querySelector('#stat-errors'),
    uptime: root.querySelector('#stat-uptime'),
    lock: root.querySelector('#lock'),
    theme: root.querySelector('#theme'),
    railStatus: root.querySelector('#rail-status'),
    railVersion: root.querySelector('#rail-version'),
    main: root.querySelector('#main'),
    nav: [...root.querySelectorAll('.nav__item')],
  };

  els.lock.addEventListener('click', onLock);
  bindTheme(els.theme);

  setInterval(() => {
    if (!lastState) return;
    els.uptime.textContent = uptime(secondsUp(lastState));
  }, 1000);
}

export function mainElement() {
  return els.main;
}

let themeMediaBound = false;

function bindTheme(button) {
  if (!button) return;
  syncThemeKey(button);
  button.addEventListener('click', () => {
    setTheme(currentTheme() === 'dark' ? 'light' : 'dark');
    syncThemeKey(button);
  });

  if (themeMediaBound) return;
  themeMediaBound = true;

  const media = window.matchMedia('(prefers-color-scheme: dark)');
  const onChange = () => {
    if (storedTheme()) return;
    applyTheme(systemTheme());
    if (els.theme) syncThemeKey(els.theme);
  };
  if (media.addEventListener) media.addEventListener('change', onChange);
  else media.addListener(onChange);
}

function syncThemeKey(button) {
  const dark = currentTheme() === 'dark';
  button.innerHTML = icon(dark ? 'sun' : 'moon');
  button.setAttribute('aria-pressed', dark ? 'true' : 'false');
  button.title = dark ? 'Switch to light theme' : 'Switch to dark theme';
}

export function updateShell(state, route) {
  lastState = state;

  const [lampClass, label] = connections[state.connection] || connections.offline;
  els.live.innerHTML = `<span class="lamp ${lampClass}" aria-hidden="true"></span><span>${label}</span>`;

  const totals = state.totals;
  els.requests.textContent = totals ? number(totals.requests) : '—';
  els.errors.textContent = totals ? number(totals.errors) : '—';
  els.errors.classList.toggle('error-text', Boolean(totals?.errors));
  els.uptime.textContent = uptime(secondsUp(state));

  const keyed = Boolean(state.config?.api_key_configured);
  els.railStatus.innerHTML = `<span class="lamp ${keyed ? 'lamp--ok' : 'lamp--warn'}" aria-hidden="true"></span><span>${keyed ? 'admin keyed' : 'admin open'}</span>`;
  els.railVersion.textContent = state.overview ? `v${state.overview.version}` : '';
  els.lock.hidden = !keyed;

  for (const item of els.nav) {
    if (item.dataset.route === route) item.setAttribute('aria-current', 'page');
    else item.removeAttribute('aria-current');
  }

  const title = navItems.find((item) => item.route === route)?.label || 'Overview';
  document.title = `${title} — respondi exchange`;
}

function secondsUp(state) {
  if (state.overview?.started_at) {
    return Math.max(0, Math.floor(Date.now() / 1000) - state.overview.started_at);
  }
  return state.overview?.uptime_secs ?? 0;
}

export function pageHead({ title, actions = '' }) {
  return `
    <div class="page-head">
      <div>
        <h1 class="page-title">${escapeHtml(title)}</h1>
      </div>
      ${actions ? `<div class="page-actions">${actions}</div>` : ''}
    </div>
  `;
}
