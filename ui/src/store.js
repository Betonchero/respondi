import { api } from './api.js';

const KEY_STORAGE = 'respondi.admin_key';
const MAX_REQUESTS = 500;

function readKey() {
  try {
    return localStorage.getItem(KEY_STORAGE) || '';
  } catch {
    return '';
  }
}

export const store = {
  key: readKey(),
  unlocked: false,
  connection: 'connecting',
  loading: false,
  error: null,
  overview: null,
  totals: null,
  providers: [],
  requests: [],
  models: null,
  config: null,
  lastEventAt: 0,
};

const listeners = new Set();

export function getKey() {
  return store.key;
}

export function setKey(key) {
  store.key = key.trim();
  try {
    if (store.key) localStorage.setItem(KEY_STORAGE, store.key);
    else localStorage.removeItem(KEY_STORAGE);
  } catch {
    // Private mode may refuse storage; the key still works for this tab.
  }
}

export function subscribe(listener) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function notify() {
  for (const listener of [...listeners]) listener(store);
}

export function patch(changes) {
  Object.assign(store, changes);
  notify();
}

export async function loadAll() {
  const [overview, models, config, requests] = await Promise.all([
    api('/ui/api/overview'),
    api('/ui/api/models'),
    api('/ui/api/config'),
    api('/ui/api/requests?limit=500'),
  ]);

  Object.assign(store, {
    overview,
    models,
    config,
    providers: overview.upstreams || [],
    totals: overview.totals || null,
    requests: requests.requests || [],
    unlocked: true,
    loading: false,
    error: null,
  });
  notify();
}

export async function refreshTraffic() {
  const [overview, requests] = await Promise.all([
    api('/ui/api/overview'),
    api('/ui/api/requests?limit=500'),
  ]);

  Object.assign(store, {
    overview,
    providers: overview.upstreams || [],
    totals: overview.totals || null,
    requests: requests.requests || [],
    lastEventAt: Date.now(),
  });
  notify();
}

export function applyActivity(activity) {
  const index = store.requests.findIndex((entry) => entry.id === activity.id);
  if (index === -1) {
    store.requests.unshift(activity);
    if (store.requests.length > MAX_REQUESTS) store.requests.length = MAX_REQUESTS;
  } else {
    store.requests[index] = activity;
  }
  store.lastEventAt = Date.now();
  notify();
}

export function applyTotals(totals) {
  store.totals = totals;
  store.lastEventAt = Date.now();
  notify();
}

export function reset() {
  Object.assign(store, {
    unlocked: false,
    connection: 'connecting',
    overview: null,
    totals: null,
    providers: [],
    requests: [],
    models: null,
    config: null,
    lastEventAt: 0,
  });
  notify();
}
