import { icon } from '../icons.js';
import {
  bytes as formatBytes,
  clock,
  compact,
  cost,
  duration,
  escapeHtml,
  humanDuration,
  number,
  statusKind,
  statusLabel,
  timeAgo,
  tokens,
} from '../format.js';
import { refreshTraffic, store, subscribe } from '../store.js';
import { pageHead } from '../components/shell.js';
import { openRequest } from '../components/requestDetail.js';
import { toast } from '../components/toast.js';

export function renderOverview(container) {
  container.innerHTML = `
    ${pageHead({
      title: 'Overview',
      actions: `
        <a class="btn" href="/ui/requests" data-nav>All calls ${icon('arrow')}</a>
        <button class="btn btn--icon" id="refresh" type="button" title="Refresh" aria-label="Refresh">${icon('refresh')}</button>
      `,
    })}
    <section class="panel traffic">
      <div class="panel__head">
        <h2 class="panel__title">Live tape</h2>
        <span class="panel__meta">
          <span class="tape-mark" id="tape-mark"></span>
          <span id="tape-count">—</span>
        </span>
      </div>
      <div class="table-wrap" id="tape"></div>
    </section>
    <div class="grid overview-grid">
      <section class="panel">
        <div class="panel__head">
          <h2 class="panel__title">Exchange ports</h2>
          <span class="panel__meta" id="port-count"></span>
        </div>
        <div class="panel__body panel__body--flush" id="ports"></div>
      </section>
      <section class="panel">
        <div class="panel__head">
          <h2 class="panel__title">Ledger</h2>
          <span class="panel__meta">since start</span>
        </div>
        <div class="panel__body panel__body--flush" id="ledger"></div>
      </section>
      <section class="panel">
        <div class="panel__head">
          <h2 class="panel__title">Store</h2>
        </div>
        <div class="panel__body panel__body--flush" id="store"></div>
      </section>
    </div>
  `;

  const els = {
    tape: container.querySelector('#tape'),
    tapeMark: container.querySelector('#tape-mark'),
    tapeCount: container.querySelector('#tape-count'),
    ports: container.querySelector('#ports'),
    portCount: container.querySelector('#port-count'),
    ledger: container.querySelector('#ledger'),
    store: container.querySelector('#store'),
    refresh: container.querySelector('#refresh'),
  };

  const seen = new Set(store.requests.slice(0, 20).map((request) => request.id));

  function render() {
    const recent = store.requests.slice(0, 20);
    const fresh = new Set();
    const pulsing = new Set();

    els.tapeCount.textContent = `${number(store.requests.length)} ${store.requests.length === 1 ? 'call' : 'calls'}`;
    els.tapeMark.classList.toggle('tape-mark--paused', store.connection !== 'live');

    if (recent.length === 0) {
      els.tape.innerHTML = `
        <div class="traffic__empty">
          <p>No calls yet. Send a request to <code>POST /v1/responses</code> and it will land here.</p>
        </div>`;
    } else {
      els.tape.innerHTML = `
        <table>
          <thead>
            <tr>
              <th>Time</th>
              <th>Call</th>
              <th>Model</th>
              <th class="hide-sm">Port</th>
              <th>Status</th>
              <th class="num">Latency</th>
              <th class="num hide-sm">In / out</th>
              <th class="num hide-sm">Cost</th>
            </tr>
          </thead>
          <tbody>
            ${recent
              .map((request) => {
                const isNew = !seen.has(request.id);
                if (isNew) {
                  fresh.add(request.id);
                  if (request.upstream) pulsing.add(request.upstream);
                }
                return tapeRow(request, isNew);
              })
              .join('')}
          </tbody>
        </table>`;
      for (const id of fresh) seen.add(id);
    }

    renderPorts(els, pulsing);
    renderLedger(els);
    renderStore(els);
  }

  function openFromRow(event) {
    const row = event.target.closest('tr[data-request-id]');
    if (!row) return;
    const request = store.requests.find((entry) => entry.id === row.dataset.requestId);
    if (request) openRequest(request);
  }

  els.tape.addEventListener('click', openFromRow);
  els.tape.addEventListener('keydown', (event) => {
    if (event.key !== 'Enter' && event.key !== ' ') return;
    if (!event.target.closest('tr[data-request-id]')) return;
    event.preventDefault();
    openFromRow(event);
  });

  els.refresh.addEventListener('click', async () => {
    els.refresh.disabled = true;
    try {
      await refreshTraffic();
      toast('Traffic refreshed');
    } catch (error) {
      toast(error?.message || 'Could not refresh');
    } finally {
      els.refresh.disabled = false;
    }
  });

  render();

  const unsubscribe = subscribe(render);
  const timer = setInterval(render, 5000);

  return () => {
    unsubscribe();
    clearInterval(timer);
  };
}

function tapeRow(request, isNew) {
  const kind = statusKind(request);
  return `
    <tr class="row${isNew ? ' row--new' : ''}" tabindex="0" data-request-id="${escapeHtml(request.id)}">
      <td class="mono muted">${clock(request.time)}</td>
      <td>
        <div class="truncate mono">${escapeHtml(request.path)}</div>
        <div class="cell-sub">${escapeHtml(request.method)} · ${timeAgo(request.time)}</div>
      </td>
      <td class="truncate">${escapeHtml(request.model || '—')}</td>
      <td class="hide-sm">${request.upstream ? `<span class="chip chip--quiet">${escapeHtml(request.upstream)}</span>` : '<span class="muted">—</span>'}</td>
      <td><span class="status"><span class="lamp lamp--${kind}" aria-hidden="true"></span>${escapeHtml(statusLabel(request))}</span></td>
      <td class="num">${duration(request.duration_ms)}</td>
      <td class="num hide-sm">${tokens(request.input_tokens)} / ${tokens(request.output_tokens)}</td>
      <td class="num hide-sm">${cost(request.cost_usd)}</td>
    </tr>`;
}

function renderPorts(els, pulsing = new Set()) {
  const providers = store.providers || [];
  els.portCount.textContent = `${providers.length} ${providers.length === 1 ? 'port' : 'ports'}`;

  if (providers.length === 0) {
    els.ports.innerHTML = `
      <div class="empty">
        <p class="empty__title">No upstreams configured</p>
        <p class="empty__copy">Add an <code>[upstreams.*]</code> entry and restart the gateway.</p>
      </div>`;
    return;
  }

  els.ports.innerHTML = providers
    .map((provider) => {
      const last = provider.last_call;
      const kind = last?.error ? 'error' : last ? (last.status >= 400 ? 'error' : 'ok') : 'idle';
      const lastLabel = last
        ? `${timeAgo(last.time)} · ${last.status || '—'}`
        : 'idle';
      const flash = pulsing.has(provider.name) ? ' lamp--flash' : '';
      return `
        <div class="port">
          <span class="port__socket"><span class="lamp lamp--${kind}${flash}" aria-hidden="true"></span></span>
          <div>
            <div class="port__name">${escapeHtml(provider.name)}</div>
            <div class="port__kind">${escapeHtml(provider.kind)} · ${number(provider.models)} models</div>
            <div class="cell-sub">default ${escapeHtml(provider.default_model || '—')}</div>
          </div>
          <div class="port__meta">${escapeHtml(lastLabel)}</div>
        </div>`;
    })
    .join('');
}

function renderLedger(els) {
  const totals = store.totals || {};
  const rows = [
    ['Calls', number(totals.requests ?? 0)],
    ['Streams', number(totals.streams ?? 0)],
    ['Errors', number(totals.errors ?? 0), totals.errors ? 'ledger__value--error' : ''],
    ['Mean latency', duration(totals.average_latency_ms ?? 0)],
    ['Input tokens', compact(totals.input_tokens ?? 0)],
    ['Output tokens', compact(totals.output_tokens ?? 0)],
    ['Cached', compact(totals.cached_tokens ?? 0)],
    ['Cost', cost(totals.cost_usd ?? 0)],
  ];

  els.ledger.innerHTML = rows
    .map(
      ([label, value, className = '']) => `
      <div class="ledger__row">
        <span class="ledger__label">${label}</span>
        <span class="ledger__value ${className}">${value}</span>
      </div>`,
    )
    .join('');
}

function renderStore(els) {
  const info = store.overview?.store;
  if (!info) {
    els.store.innerHTML = '<div class="empty">Store state unavailable.</div>';
    return;
  }

  const size = info.bytes;
  const hasBudget = info.max_bytes > 0 && size != null;
  const pct = hasBudget ? Math.min(100, Math.round((size / info.max_bytes) * 100)) : 0;
  const hint = info.enabled
    ? 'Only input and output items from explicit <code>store: true</code> turns are kept. Bodies, headers, and secrets never reach the dashboard.'
    : 'Persistence is off. Only an explicit <code>store: true</code> turn writes anything; enable a store backend to keep one.';

  els.store.innerHTML = `
    <div class="store">
      <div class="store__row"><span class="store__label">State</span><span class="store__value">${info.enabled ? 'on' : 'off'}</span></div>
      <div class="store__row"><span class="store__label">Backend</span><span class="store__value">${escapeHtml(info.backend || '—')}</span></div>
      <div class="store__row"><span class="store__label">Path</span><span class="store__value">${escapeHtml(info.path || '—')}</span></div>
      <div class="store__row"><span class="store__label">On disk</span><span class="store__value">${size == null ? '—' : formatBytes(size)}</span></div>
      ${hasBudget ? `<div class="meter" aria-hidden="true"><div class="meter__fill" style="--pct: ${pct}%"></div></div>` : ''}
      <div class="store__row"><span class="store__label">Retention</span><span class="store__value">${humanDuration(info.retention_secs)}</span></div>
      <div class="store__row"><span class="store__label">Budget</span><span class="store__value">${info.max_bytes ? formatBytes(info.max_bytes) : 'none'}</span></div>
      <p class="store__hint">${hint}</p>
    </div>`;
}
