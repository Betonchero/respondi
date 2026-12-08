import { icon } from '../icons.js';
import {
  clock,
  cost,
  duration,
  escapeHtml,
  number,
  statusKind,
  statusLabel,
  timeAgo,
  tokens,
} from '../format.js';
import { store, subscribe } from '../store.js';
import { pageHead } from '../components/shell.js';
import { openRequest } from '../components/requestDetail.js';

const statusOptions = [
  ['all', 'all'],
  ['ok', 'ok'],
  ['error', 'error'],
  ['pending', 'in flight'],
];

const streamOptions = [
  ['all', 'all'],
  ['stream', 'stream'],
  ['nostream', 'buffered'],
];

export function renderRequests(container) {
  const logging = Boolean(store.config?.request_log?.enabled);
  container.innerHTML = `
    ${pageHead({
      title: 'Requests',
      actions: `<span class="chip chip--copper">${logging ? 'ring + request log' : 'ring · 500 max'}</span>`,
    })}
    <div class="toolbar">
      <div class="search">
        ${icon('search')}
        <input class="input" id="q" type="search" placeholder="Search id, model, path, error" autocomplete="off" spellcheck="false" aria-label="Search requests" />
      </div>
      <div class="field">
        <label for="status">Status</label>
        <select class="select" id="status">
          ${statusOptions.map(([value, label]) => `<option value="${value}">${label}</option>`).join('')}
        </select>
      </div>
      <div class="field">
        <label for="upstream">Port</label>
        <select class="select" id="upstream"><option value="all">all</option></select>
      </div>
      <div class="field">
        <label for="stream">Transport</label>
        <select class="select" id="stream">
          ${streamOptions.map(([value, label]) => `<option value="${value}">${label}</option>`).join('')}
        </select>
      </div>
    </div>
    <section class="panel">
      <div class="panel__head">
        <h2 class="panel__title">Call log</h2>
        <span class="panel__meta" id="count">—</span>
      </div>
      <div class="table-wrap" id="rows"></div>
    </section>
  `;

  const els = {
    query: container.querySelector('#q'),
    status: container.querySelector('#status'),
    upstream: container.querySelector('#upstream'),
    stream: container.querySelector('#stream'),
    count: container.querySelector('#count'),
    rows: container.querySelector('#rows'),
  };

  let query = '';
  let status = 'all';
  let upstream = 'all';
  let transport = 'all';
  const seen = new Set(store.requests.map((request) => request.id));

  function syncUpstreams() {
    const names = new Set((store.providers || []).map((provider) => provider.name));
    for (const request of store.requests) {
      if (request.upstream) names.add(request.upstream);
    }
    const sorted = [...names].sort((left, right) => left.localeCompare(right));
    const signature = sorted.join('\u0000');
    if (els.upstream.dataset.signature === signature) return;
    els.upstream.dataset.signature = signature;
    els.upstream.innerHTML = ['all', ...sorted]
      .map((name) => `<option value="${escapeHtml(name)}">${escapeHtml(name)}</option>`)
      .join('');
    if (!sorted.includes(upstream)) upstream = 'all';
    els.upstream.value = upstream;
  }

  function matches(request) {
    if (status === 'ok' && !(request.finished && request.status < 400 && !request.error)) {
      return false;
    }
    if (status === 'error' && !(request.status >= 400 || request.error)) return false;
    if (status === 'pending' && request.finished) return false;
    if (upstream !== 'all' && request.upstream !== upstream) return false;
    if (transport === 'stream' && !request.stream) return false;
    if (transport === 'nostream' && request.stream) return false;
    if (query) {
      const haystack = [
        request.id,
        request.path,
        request.model || '',
        request.upstream || '',
        request.response_id || '',
        request.error || '',
      ]
        .join(' ')
        .toLowerCase();
      if (!haystack.includes(query)) return false;
    }
    return true;
  }

  function render() {
    syncUpstreams();
    const filtered = store.requests.filter(matches);
    const fresh = new Set();

    els.count.textContent = `${number(filtered.length)} of ${number(store.requests.length)}`;

    if (filtered.length === 0) {
      const empty =
        store.requests.length === 0
          ? `<p class="empty__title">No calls recorded</p>
             <p class="empty__copy">Send a request to <code>POST /v1/responses</code>. It will appear here as soon as the gateway starts it.</p>`
          : `<p class="empty__title">No calls match</p>
             <p class="empty__copy">Clear the search or loosen the filters.</p>
             <p><button class="btn" type="button" data-clear>Clear filters</button></p>`;
      els.rows.innerHTML = `<div class="empty">${empty}</div>`;
      return;
    }

    els.rows.innerHTML = `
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
          ${filtered
            .map((request) => {
              const isNew = !seen.has(request.id);
              if (isNew) fresh.add(request.id);
              return row(request, isNew);
            })
            .join('')}
        </tbody>
      </table>`;

    for (const id of fresh) seen.add(id);
  }

  function openFromRow(event) {
    const row = event.target.closest('tr[data-request-id]');
    if (!row) return;
    const request = store.requests.find((entry) => entry.id === row.dataset.requestId);
    if (request) openRequest(request);
  }

  els.query.addEventListener('input', () => {
    query = els.query.value.trim().toLowerCase();
    render();
  });

  els.status.addEventListener('change', () => {
    status = els.status.value;
    render();
  });

  els.upstream.addEventListener('change', () => {
    upstream = els.upstream.value;
    render();
  });

  els.stream.addEventListener('change', () => {
    transport = els.stream.value;
    render();
  });

  els.rows.addEventListener('click', (event) => {
    if (event.target.closest('[data-clear]')) {
      query = '';
      status = 'all';
      upstream = 'all';
      transport = 'all';
      els.query.value = '';
      els.status.value = 'all';
      els.upstream.value = 'all';
      els.stream.value = 'all';
      render();
      els.query.focus();
      return;
    }
    openFromRow(event);
  });

  els.rows.addEventListener('keydown', (event) => {
    if (event.key !== 'Enter' && event.key !== ' ') return;
    if (!event.target.closest('tr[data-request-id]')) return;
    event.preventDefault();
    openFromRow(event);
  });

  render();

  const unsubscribe = subscribe(render);
  const timer = setInterval(render, 5000);

  return () => {
    unsubscribe();
    clearInterval(timer);
  };
}

function row(request, isNew) {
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
