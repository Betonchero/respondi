import './styles.css';

import { ApiError, openEventStream, setKeyProvider } from './api.js';
import {
  applyActivity,
  applyTotals,
  getKey,
  loadAll,
  patch,
  refreshTraffic,
  reset,
  setKey,
  store,
  subscribe,
} from './store.js';
import { mainElement, renderShell, updateShell } from './components/shell.js';
import { closeDrawer } from './components/drawer.js';
import { closeModal } from './components/modal.js';
import { renderFatal, renderUnlock } from './components/unlock.js';
import { currentRoute, startRouter } from './router.js';
import { renderOverview } from './pages/overview.js';
import { renderRequests } from './pages/requests.js';
import { renderModels } from './pages/models.js';
import { renderSettings } from './pages/settings.js';

const root = document.getElementById('app');
const pages = {
  overview: renderOverview,
  requests: renderRequests,
  models: renderModels,
  settings: renderSettings,
};

let shellReady = false;
let routeStarted = false;
let shellSubscribed = false;
let destroyPage = null;
let streamController = null;

setKeyProvider(getKey);

async function boot() {
  try {
    await loadAll();
    showDashboard();
  } catch (error) {
    if (isAuth(error)) {
      showUnlock();
    } else {
      showFatal(error);
    }
  }
}

function showDashboard() {
  if (!shellReady) {
    root.innerHTML = '';
    renderShell(root, { onLock: () => lock() });
    shellReady = true;

    if (!shellSubscribed) {
      shellSubscribed = true;
      subscribe((state) => {
        if (shellReady) updateShell(state, currentRoute());
      });
    }

    if (!routeStarted) {
      routeStarted = true;
      startRouter(renderRoute);
    } else {
      renderRoute(currentRoute());
    }
  } else {
    updateShell(store, currentRoute());
  }

  startEvents();
}

function renderRoute(route) {
  if (!shellReady) return;

  // A detail belongs to the tab that opened it: navigating away closes it
  // before the next page replaces the row that would restore focus.
  closeDrawer();
  closeModal();

  if (destroyPage) {
    destroyPage();
    destroyPage = null;
  }

  const main = mainElement();
  main.innerHTML = '';
  const render = pages[route] || pages.overview;
  destroyPage = render(main) || null;
  updateShell(store, route);
  window.scrollTo(0, 0);
}

function showUnlock(message = '') {
  stopEvents();
  closeDrawer();
  closeModal();
  shellReady = false;
  if (destroyPage) {
    destroyPage();
    destroyPage = null;
  }
  root.innerHTML = '';
  document.title = 'Unlock — respondi exchange';
  renderUnlock(root, {
    message,
    onSubmit: async (key) => {
      setKey(key);
      try {
        await loadAll();
      } catch (error) {
        if (isAuth(error)) {
          setKey('');
          throw new Error('That key was refused.');
        }
        throw error;
      }
      showDashboard();
    },
  });
}

function showFatal(error) {
  stopEvents();
  closeDrawer();
  closeModal();
  shellReady = false;
  if (destroyPage) {
    destroyPage();
    destroyPage = null;
  }
  root.innerHTML = '';
  document.title = 'Unreachable — respondi exchange';
  renderFatal(root, {
    message: error?.message || 'The gateway did not answer the dashboard API.',
    onRetry: boot,
  });
}

function lock(message = '') {
  setKey('');
  reset();
  showUnlock(message);
}

function isAuth(error) {
  return error instanceof ApiError && (error.status === 401 || error.status === 403);
}

function stopEvents() {
  if (streamController) {
    streamController.abort();
    streamController = null;
  }
}

function startEvents() {
  if (streamController) return;

  const controller = new AbortController();
  streamController = controller;
  let failures = 0;

  (async () => {
    while (!controller.signal.aborted) {
      try {
        await openEventStream({
          signal: controller.signal,
          onOpen: () => {
            failures = 0;
            patch({ connection: 'live' });
          },
          onEvent: (name, payload) => {
            if (name === 'activity') applyActivity(payload);
            else if (name === 'totals') applyTotals(payload);
          },
        });
        if (controller.signal.aborted) break;
        patch({ connection: 'reconnecting' });
      } catch (error) {
        if (controller.signal.aborted) break;
        if (isAuth(error)) {
          lock('The admin key was refused. Enter it again.');
          return;
        }
        failures += 1;
        patch({ connection: failures > 1 ? 'offline' : 'reconnecting' });
      }

      const delay = Math.min(1000 * 2 ** Math.min(failures, 4), 15000);
      await sleep(delay);
      if (controller.signal.aborted) break;

      if (failures > 0) {
        try {
          await refreshTraffic();
        } catch (error) {
          if (isAuth(error)) {
            lock('The admin key was refused. Enter it again.');
            return;
          }
        }
      }
    }
  })().finally(() => {
    if (streamController === controller) streamController = null;
  });
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

boot();
