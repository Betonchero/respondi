import { icon } from '../icons.js';
import { compact, copyText, escapeHtml, number } from '../format.js';
import { store, subscribe } from '../store.js';
import { pageHead } from '../components/shell.js';
import { openDrawer } from '../components/drawer.js';
import { openModal } from '../components/modal.js';
import { toast } from '../components/toast.js';

export function renderModels(container) {
  container.innerHTML = `
    ${pageHead({
      title: 'Models',
      actions: `<span class="chip chip--copper" id="model-count">—</span>`,
    })}
    <div class="toolbar">
      <div class="search">
        ${icon('search')}
        <input class="input" id="q" type="search" placeholder="Search model, vendor, capability" autocomplete="off" spellcheck="false" aria-label="Search models" />
      </div>
      <div class="field">
        <label for="upstream">Port</label>
        <select class="select" id="upstream"><option value="all">all</option></select>
      </div>
    </div>
    <section class="panel">
      <div class="panel__head">
        <h2 class="panel__title">Catalog</h2>
        <span class="panel__meta" id="count">—</span>
      </div>
      <div class="table-wrap" id="rows"></div>
    </section>
  `;

  const els = {
    query: container.querySelector('#q'),
    upstream: container.querySelector('#upstream'),
    count: container.querySelector('#count'),
    modelCount: container.querySelector('#model-count'),
    rows: container.querySelector('#rows'),
  };

  let query = '';
  let upstream = 'all';

  function render() {
    const models = store.models?.catalog?.data || [];
    const names = new Set((store.providers || []).map((provider) => provider.name));
    const enabled = store.overview?.catalog_enabled !== false;

    syncUpstreams(models, names);
    els.modelCount.textContent = `${number(models.length)} models`;

    const filtered = models.filter((model) => {
      const port = upstreamOf(model.id, names);
      if (upstream !== 'all' && port !== upstream) return false;
      if (!query) return true;
      const haystack = [
        model.id,
        model.display_name || '',
        model.producer || '',
        model.owned_by || '',
        capabilityWords(model),
      ]
        .join(' ')
        .toLowerCase();
      return haystack.includes(query);
    });

    els.count.textContent = `${number(filtered.length)} of ${number(models.length)}`;

    if (models.length === 0) {
      els.rows.innerHTML = enabled
        ? `<div class="empty">
             <p class="empty__title">No models discovered</p>
             <p class="empty__copy">The gateway refreshes discovery on startup and on its interval. Check an upstream's <code>catalog</code> settings or add static models.</p>
           </div>`
        : `<div class="empty">
             <p class="empty__title">The catalog is off</p>
             <p class="empty__copy">Set <code>catalog.enabled = true</code> and configure discovery, or add static models, to list them here. The rest of the dashboard still works.</p>
           </div>`;
      return;
    }

    if (filtered.length === 0) {
      els.rows.innerHTML = `<div class="empty">
        <p class="empty__title">No models match</p>
        <p class="empty__copy">Clear the search or pick another port.</p>
        <p><button class="btn" type="button" data-clear>Clear filters</button></p>
      </div>`;
      return;
    }

    els.rows.innerHTML = `
      <table>
        <thead>
          <tr>
            <th>Model</th>
            <th>Port</th>
            <th class="num">Scripts</th>
            <th class="num hide-sm">Headers</th>
            <th class="num hide-sm">Context</th>
            <th class="num hide-sm">Max out</th>
            <th class="hide-sm">Capabilities</th>
            <th class="hide-sm">Modalities</th>
            <th class="hide-sm">Reasoning</th>
            <th class="num">Input</th>
            <th class="num">Output</th>
            <th class="num hide-sm">Cache</th>
          </tr>
        </thead>
        <tbody>
          ${filtered
            .map((model) => {
              const port = upstreamOf(model.id, names);
              return modelRow(model, port, names);
            })
            .join('')}
        </tbody>
      </table>`;
  }

  function syncUpstreams(models, names) {
    const ports = new Set(names);
    for (const model of models) {
      const port = upstreamOf(model.id, names);
      if (port) ports.add(port);
    }
    const sorted = [...ports].sort((left, right) => left.localeCompare(right));
    const signature = sorted.join('\u0000');
    if (els.upstream.dataset.signature === signature) return;
    els.upstream.dataset.signature = signature;
    els.upstream.innerHTML = ['all', ...sorted]
      .map((name) => `<option value="${escapeHtml(name)}">${escapeHtml(name)}</option>`)
      .join('');
    if (!sorted.includes(upstream)) upstream = 'all';
    els.upstream.value = upstream;
  }

  function openFromRow(event) {
    const row = event.target.closest('tr[data-model-id]');
    if (!row) return;
    const models = store.models?.catalog?.data || [];
    const model = models.find((entry) => entry.id === row.dataset.modelId);
    if (model) openModel(model);
  }

  els.query.addEventListener('input', () => {
    query = els.query.value.trim().toLowerCase();
    render();
  });

  els.upstream.addEventListener('change', () => {
    upstream = els.upstream.value;
    render();
  });

  els.rows.addEventListener('click', (event) => {
    if (event.target.closest('[data-clear]')) {
      query = '';
      upstream = 'all';
      els.query.value = '';
      els.upstream.value = 'all';
      render();
      els.query.focus();
      return;
    }
    openFromRow(event);
  });

  els.rows.addEventListener('keydown', (event) => {
    if (event.key !== 'Enter' && event.key !== ' ') return;
    if (!event.target.closest('tr[data-model-id]')) return;
    event.preventDefault();
    openFromRow(event);
  });

  render();

  const unsubscribe = subscribe(render);
  return () => unsubscribe();
}

function modelRow(model, port, names) {
  const name = model.display_name || nameOf(model.id, names);
  const capabilities = capabilityMarkup(model);
  return `
    <tr class="row" tabindex="0" data-model-id="${escapeHtml(model.id)}">
      <td>
        <div class="truncate">${escapeHtml(name)}</div>
        <div class="cell-sub mono">${escapeHtml(model.id)}</div>
      </td>
      <td>${port ? `<span class="chip chip--quiet">${escapeHtml(port)}</span>` : '<span class="muted">—</span>'}</td>
      <td class="num">${scriptsCell(model)}</td>
      <td class="num hide-sm">${headersCell(model)}</td>
      <td class="num hide-sm">${model.context_window ? compact(model.context_window) : '—'}</td>
      <td class="num hide-sm">${model.max_output_tokens ? compact(model.max_output_tokens) : '—'}</td>
      <td class="hide-sm">${capabilities}</td>
      <td class="hide-sm">${modalityMarkup(model.input_modalities)}</td>
      <td class="hide-sm">${reasoningMarkup(model)}</td>
      <td class="num">${priceCell(model.pricing?.input)}</td>
      <td class="num">${priceCell(model.pricing?.output)}</td>
      <td class="num hide-sm">${priceCell(model.pricing?.cache_hit)}</td>
    </tr>`;
}

function openModel(model) {
  const scripts = [...(model.scripts || [])].sort((left, right) =>
    left.id.localeCompare(right.id),
  );
  const headers = [...(model.headers || [])].sort((left, right) =>
    left.name.localeCompare(right.name),
  );

  openDrawer({
    title: model.display_name || model.id,
    subtitle: model.id,
    actions: `<button class="btn" type="button" data-copy-model>${icon('copy')} Copy id</button>`,
    body: `
      <dl class="detail">
        <dt>Vendor</dt><dd>${escapeHtml(model.producer || model.owned_by || '—')}</dd>
        <dt>Owned by</dt><dd>${escapeHtml(model.owned_by || '—')}</dd>
        <dt>Context</dt><dd>${model.context_window ? `${number(model.context_window)} tokens` : '—'}</dd>
        <dt>Max output</dt><dd>${model.max_output_tokens ? `${number(model.max_output_tokens)} tokens` : '—'}</dd>
        <dt>Capabilities</dt><dd>${capabilityMarkup(model)}</dd>
        <dt>Input modalities</dt><dd>${modalityMarkup(model.input_modalities)}</dd>
        <dt>Output modalities</dt><dd>${modalityMarkup(model.output_modalities)}</dd>
        <dt>Attachments</dt><dd>${attachmentMarkup(model)}</dd>
        <dt>Reasoning</dt><dd>${reasoningMarkup(model)}</dd>
      </dl>
      ${scriptsSection(scripts)}
      ${headersSection(headers)}
      <dl class="detail">
        <dt>Input</dt><dd>${priceDetail(model.pricing?.input)}</dd>
        <dt>Output</dt><dd>${priceDetail(model.pricing?.output)}</dd>
        <dt>Cache write</dt><dd>${priceDetail(model.pricing?.cache_create)}</dd>
        <dt>Cache read</dt><dd>${priceDetail(model.pricing?.cache_hit)}</dd>
      </dl>
      <p class="store__hint">Prices come from the catalog and are per million tokens. Unknown prices are left unknown.</p>
    `,
    onMount: (root) => {
      root.querySelector('[data-copy-model]')?.addEventListener('click', async () => {
        try {
          await copyText(model.id);
          toast('Model id copied');
        } catch {
          toast('Could not copy');
        }
      });
      root.querySelectorAll('[data-script-index]').forEach((button) => {
        button.addEventListener('click', () => {
          const script = scripts[Number(button.dataset.scriptIndex)];
          if (script) openScript(model, script);
        });
      });
    },
  });
}

function scriptsCell(model) {
  const count = model.scripts?.length || 0;
  if (count === 0) return '<span class="muted">—</span>';
  const label = count === 1 ? '1 resolved request script' : `${count} resolved request scripts`;
  return `<span class="chip chip--quiet" title="${label}">${count}</span>`;
}

function headersCell(model) {
  const count = model.headers?.length || 0;
  if (count === 0) return '<span class="muted">—</span>';
  const label =
    count === 1 ? '1 effective request header' : `${count} effective request headers`;
  return `<span class="chip chip--quiet" title="${label}">${count}</span>`;
}

function headersSection(headers) {
  const meta = headers.length === 0 ? 'none resolved' : `${headers.length} effective`;
  if (headers.length === 0) {
    return `<div class="drawer-section">
      <h3 class="drawer-section__title">Headers <span class="muted">${meta}</span></h3>
      <p class="muted drawer-section__empty">No extra request headers resolve for this model.</p>
    </div>`;
  }
  return `<div class="drawer-section">
    <h3 class="drawer-section__title">Headers <span class="muted">${meta}</span></h3>
    <ul class="script-list">
      ${headers
        .map(
          (header) => `<li>
            <div class="script-item">
              <span class="script-item__id">${escapeHtml(header.name)}</span>
              <span class="script-item__source">${headerDetail(header)}</span>
            </div>
          </li>`,
        )
        .join('')}
    </ul>
  </div>`;
}

function headerDetail(header) {
  const parts = [];
  if (header.scope) parts.push(header.scope);
  if (header.secret) {
    parts.push(header.source || 'env');
    parts.push('redacted');
  } else {
    parts.push(header.value ?? '—');
  }
  return parts.map(escapeHtml).join(' · ');
}

function scriptsSection(scripts) {
  const meta = scripts.length === 0 ? 'none resolved' : `${scripts.length} resolved`;
  if (scripts.length === 0) {
    return `<div class="drawer-section">
      <h3 class="drawer-section__title">Scripts <span class="muted">${meta}</span></h3>
      <p class="muted drawer-section__empty">No request scripts resolve for this model.</p>
    </div>`;
  }
  return `<div class="drawer-section">
    <h3 class="drawer-section__title">Scripts <span class="muted">${meta}</span></h3>
    <ul class="script-list">
      ${scripts
        .map(
          (script, index) => `<li>
            <button class="script-item" type="button" data-script-index="${index}">
              <span class="script-item__id">${escapeHtml(script.id)}</span>
              <span class="script-item__source">${escapeHtml(script.source || 'inline')}</span>
            </button>
          </li>`,
        )
        .join('')}
    </ul>
  </div>`;
}

function openScript(model, script) {
  openModal({
    title: script.id,
    subtitle: `${model.id} · ${script.source || 'inline'}`,
    actions: `<button class="btn" type="button" data-copy-script>${icon('copy')} Copy script</button>`,
    body: `<pre class="script-code">${escapeHtml(script.script)}</pre>`,
    onMount: (root) => {
      root.querySelector('[data-copy-script]')?.addEventListener('click', async () => {
        try {
          await copyText(script.script);
          toast('Script copied');
        } catch {
          toast('Could not copy');
        }
      });
    },
  });
}

function upstreamOf(modelId, names) {
  const slash = modelId.indexOf('/');
  if (slash === -1) return '';
  const prefix = modelId.slice(0, slash);
  return names.has(prefix) ? prefix : '';
}

function nameOf(modelId, names) {
  const port = upstreamOf(modelId, names);
  return port ? modelId.slice(port.length + 1) : modelId;
}

function capabilityWords(model) {
  const capabilities = model.capabilities || {};
  return [
    capabilities.vision ? 'vision image' : '',
    capabilities.tools ? 'tools function' : '',
    capabilities.structured_output ? 'structured output json' : '',
    ...(model.input_modalities || []),
    ...(model.output_modalities || []),
    model.attachment ? 'attachment file' : '',
  ]
    .filter(Boolean)
    .join(' ');
}

function modalityMarkup(modalities) {
  if (!Array.isArray(modalities) || modalities.length === 0) {
    return '<span class="muted">—</span>';
  }
  return `<span class="cap">${modalities
    .map((modality) => `<span class="cap__item">${escapeHtml(modality)}</span>`)
    .join('')}</span>`;
}

function attachmentMarkup(model) {
  if (model.attachment == null) return '<span class="muted">—</span>';
  return model.attachment ? 'accepted' : 'not accepted';
}

function capabilityMarkup(model) {
  const capabilities = model.capabilities || {};
  const items = [];
  if (capabilities.vision) items.push(['vision', 'Accepts image input']);
  if (capabilities.tools) items.push(['tools', 'Supports tool calling']);
  if (capabilities.structured_output) items.push(['json', 'Supports structured output']);
  if (items.length === 0) return '<span class="muted">—</span>';
  return `<span class="cap">${items
    .map(([label, title]) => `<span class="cap__item" title="${title}">${label}</span>`)
    .join('')}</span>`;
}

function reasoningMarkup(model) {
  const levels = model.reasoning?.effort_levels || [];
  if (levels.length === 0) return '<span class="muted">—</span>';
  const fallback = model.reasoning?.default_effort_level;
  const prefix = fallback ? `default ${escapeHtml(fallback)} · ` : '';
  return `<span class="reasoning">${prefix}${levels.map((level) => escapeHtml(level.value)).join(' ')}</span>`;
}

function priceCell(value) {
  if (value == null) return '<span class="price price__unknown">—</span>';
  return `<span class="price">$${value.toFixed(3)}</span>`;
}

function priceDetail(value) {
  if (value == null) return 'unknown';
  return `$${value.toFixed(3)} per million tokens`;
}
