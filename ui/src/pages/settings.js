import {
  bytes as formatBytes,
  escapeHtml,
  humanDuration,
  number,
  uptime,
} from '../format.js';
import { store } from '../store.js';
import { pageHead } from '../components/shell.js';

export function renderSettings(container) {
  const config = store.config;
  if (!config) {
    container.innerHTML = `${pageHead({
      title: 'Settings',
    })}<div class="empty"><p class="empty__title">Configuration unavailable</p></div>`;
    return () => {};
  }

  const storeInfo = config.store;
  const requestLog = config.request_log || {};
  const disk = store.overview?.store;
  const hasBudget = storeInfo.max_bytes > 0 && disk?.bytes != null;
  const pct = hasBudget ? Math.min(100, Math.round((disk.bytes / storeInfo.max_bytes) * 100)) : 0;

  container.innerHTML = `
    ${pageHead({
      title: 'Settings',
      actions: `<span class="chip chip--copper">v${escapeHtml(config.version)}</span>`,
    })}
    <div class="settings-grid">
      <section class="panel">
        <div class="panel__head"><h2 class="panel__title">Health</h2></div>
        <div class="panel__body panel__body--flush">
          <div class="port">
            <span class="port__socket"><span class="lamp lamp--ok" aria-hidden="true"></span></span>
            <div><div class="port__name">Gateway</div><div class="port__kind">OpenResponses front door</div></div>
            <div class="port__meta">serving</div>
          </div>
          <div class="port">
            <span class="port__socket"><span class="lamp lamp--${config.catalog.enabled ? 'ok' : 'idle'}" aria-hidden="true"></span></span>
            <div><div class="port__name">Catalog</div><div class="port__kind">GET /v1/models</div></div>
            <div class="port__meta">${config.catalog.enabled ? `every ${humanDuration(config.catalog.refresh_secs)}` : 'off'}</div>
          </div>
          <div class="port">
            <span class="port__socket"><span class="lamp lamp--${storeInfo.enabled ? 'ok' : 'idle'}" aria-hidden="true"></span></span>
            <div><div class="port__name">Store</div><div class="port__kind">${escapeHtml(storeInfo.backend)}</div></div>
            <div class="port__meta">${storeInfo.enabled ? 'on' : 'off'}</div>
          </div>
          <div class="port">
            <span class="port__socket"><span class="lamp lamp--${config.api_key_configured ? 'ok' : 'warn'}" aria-hidden="true"></span></span>
            <div><div class="port__name">Admin API</div><div class="port__kind">/ui/api</div></div>
            <div class="port__meta">${config.api_key_configured ? 'keyed' : 'open'}</div>
          </div>
        </div>
      </section>

      <section class="panel">
        <div class="panel__head"><h2 class="panel__title">Gateway</h2></div>
        <div class="panel__body">
          <dl class="kv">
            <dt>Version</dt><dd>${escapeHtml(config.version)}</dd>
            <dt>Bind</dt><dd>${escapeHtml(config.bind)}</dd>
            <dt>Uptime</dt><dd>${uptime(store.overview?.uptime_secs ?? 0)}</dd>
            <dt>Default model</dt><dd>${escapeHtml(config.default_model || '—')}</dd>
            <dt>Max body</dt><dd>${formatBytes(config.max_body_bytes)}</dd>
            <dt>Concurrency</dt><dd>${number(config.max_concurrent_requests)}</dd>
            <dt>WebSocket life</dt><dd>${humanDuration(config.websocket_connection_limit_secs)}</dd>
            <dt>Client key</dt><dd>${config.api_key_configured ? 'configured' : 'not set'}</dd>
          </dl>
          ${
            config.api_key_configured
              ? ''
              : `<div class="warn stack-sm">The client and admin APIs are open. This is only safe on a loopback bind; a non-loopback bind without <code>server.api_key</code> is refused at startup.</div>`
          }
        </div>
      </section>

      <section class="panel">
        <div class="panel__head"><h2 class="panel__title">Logging</h2></div>
        <div class="panel__body">
          <dl class="kv">
            <dt>Filter</dt><dd>${escapeHtml(config.logging.level)}</dd>
            <dt>Format</dt><dd>${escapeHtml(config.logging.format)}</dd>
          </dl>
        </div>
      </section>

      <section class="panel">
        <div class="panel__head"><h2 class="panel__title">Catalog</h2></div>
        <div class="panel__body">
          <dl class="kv">
            <dt>Enabled</dt><dd>${config.catalog.enabled ? 'yes' : 'no'}</dd>
            <dt>Refresh</dt><dd>${config.catalog.refresh_secs ? humanDuration(config.catalog.refresh_secs) : '—'}</dd>
            <dt>Discovery path</dt><dd>${escapeHtml(config.catalog.upstream_path || '—')}</dd>
            <dt>models.dev</dt><dd>${config.catalog.models_dev_enabled ? 'on' : 'off'}</dd>
            <dt>Source</dt><dd>${escapeHtml(config.catalog.models_dev_source || '—')}</dd>
            <dt>Merge mode</dt><dd>${escapeHtml(config.catalog.models_dev_mode || '—')}</dd>
          </dl>
        </div>
      </section>

      <section class="panel panel--wide">
        <div class="panel__head">
          <h2 class="panel__title">Store</h2>
          <span class="panel__meta">${storeInfo.enabled ? 'persistence on' : 'persistence off'}</span>
        </div>
        <div class="panel__body">
          <dl class="kv">
            <dt>Backend</dt><dd>${escapeHtml(storeInfo.backend || '—')}</dd>
            <dt>Path</dt><dd>${escapeHtml(storeInfo.path || '—')}</dd>
            <dt>Retention</dt><dd>${humanDuration(storeInfo.retention_secs)}</dd>
            <dt>Budget</dt><dd>${storeInfo.max_bytes ? formatBytes(storeInfo.max_bytes) : 'none'}</dd>
            <dt>On disk</dt><dd>${disk?.bytes == null ? '—' : formatBytes(disk.bytes)}</dd>
          </dl>
          ${hasBudget ? `<div class="meter stack-sm" aria-hidden="true"><div class="meter__fill" style="--pct: ${pct}%"></div></div>` : ''}
        </div>
      </section>

      <section class="panel panel--wide">
        <div class="panel__head">
          <h2 class="panel__title">Request log</h2>
          <span class="panel__meta">${requestLog.enabled ? 'body capture on' : 'off'}</span>
        </div>
        <div class="panel__body">
          <dl class="kv">
            <dt>Enabled</dt><dd>${requestLog.enabled ? 'yes' : 'no'}</dd>
            <dt>Request body</dt><dd>${requestLog.request_body ? 'stored' : 'not stored'}</dd>
            <dt>Response body</dt><dd>${requestLog.response_body ? 'stored' : 'not stored'}</dd>
            <dt>Path</dt><dd>${escapeHtml(requestLog.path || '—')}</dd>
            <dt>Retention</dt><dd>${humanDuration(requestLog.retention_secs)}</dd>
            <dt>Cleanup</dt><dd>${requestLog.cleanup_interval_secs ? humanDuration(requestLog.cleanup_interval_secs) : 'disabled'}</dd>
            <dt>Budget</dt><dd>${requestLog.max_bytes ? formatBytes(requestLog.max_bytes) : 'none'}</dd>
            <dt>Body cap</dt><dd>${requestLog.max_body_bytes ? formatBytes(requestLog.max_body_bytes) : 'none'}</dd>
          </dl>
          ${
            requestLog.enabled
              ? ''
              : `<div class="warn stack-sm">Request logging is off. Turn on <code>[request_log]</code> to inspect bodies after the fact.</div>`
          }
        </div>
      </section>

      <section class="panel panel--wide">
        <div class="panel__head">
          <h2 class="panel__title">Upstreams</h2>
          <span class="panel__meta">${number(config.upstreams.length)} configured</span>
        </div>
        <div class="panel__body panel__body--flush">
          ${upstreamsMarkup(config.upstreams)}
        </div>
      </section>
    </div>
  `;

  return () => {};
}

function upstreamsMarkup(upstreams) {
  if (upstreams.length === 0) {
    return `<div class="empty">
      <p class="empty__title">No upstreams configured</p>
      <p class="empty__copy">Add an <code>[upstreams.*]</code> entry and restart the gateway.</p>
    </div>`;
  }

  return upstreams
    .map((upstream) => {
      const extras = [];
      if (upstream.kind === 'anthropic-messages') {
        if (upstream.anthropic_version) extras.push(`anthropic ${escapeHtml(upstream.anthropic_version)}`);
        if (upstream.anthropic_cache_control) {
          extras.push(`cache ${escapeHtml(upstream.anthropic_cache_control)}`);
        }
      }
      return `
        <div class="upstream-row">
          <div>
            <div class="upstream-row__name">
              ${escapeHtml(upstream.name)}
              <span class="chip chip--quiet">${escapeHtml(upstream.kind)}</span>
            </div>
            <div class="upstream-row__meta">${escapeHtml(upstream.base_url || '—')}</div>
            <div class="upstream-row__meta">
              default ${escapeHtml(upstream.default_model || '—')} · timeout ${upstream.timeout_secs}s · connect ${upstream.connect_timeout_secs}s · retries ${upstream.retry_attempts} × ${upstream.retry_backoff_ms}ms
            </div>
            ${extras.length ? `<div class="upstream-row__meta">${extras.join(' · ')}</div>` : ''}
            ${headerLine(upstream.headers)}
            <div class="upstream-row__meta upstream-row__filters">
              catalog include ${globMarkup(upstream.include, 'all')} · exclude ${globMarkup(upstream.exclude, 'none')}
            </div>
          </div>
          <div class="upstream-row__right">
            <div>${upstream.api_key_configured ? 'key set' : 'no key'}</div>
            <div>${escapeHtml(upstream.scripts_dir || 'no scripts')}</div>
          </div>
        </div>`;
    })
    .join('');
}

function headerLine(headers) {
  if (!Array.isArray(headers) || headers.length === 0) return '';
  const names = headers.map((header) => header.name).join(', ');
  return `<div class="upstream-row__meta">headers ${escapeHtml(names)}</div>`;
}

function globMarkup(globs, emptyLabel) {
  if (!Array.isArray(globs) || globs.length === 0) {
    return `<span class="muted">${emptyLabel}</span>`;
  }
  return `<span class="glob-list">${globs
    .map((glob) => `<code>${escapeHtml(glob)}</code>`)
    .join('')}</span>`;
}
