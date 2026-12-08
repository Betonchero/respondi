import { api } from '../api.js';
import { icon } from '../icons.js';
import {
  clock,
  copyText,
  cost,
  duration,
  escapeHtml,
  number,
  statusKind,
  statusLabel,
  timeAgo,
} from '../format.js';
import { currentRoute } from '../router.js';
import { openDrawer } from './drawer.js';
import { openInspector } from './inspect.js';
import { toast } from './toast.js';

export async function openRequest(activity) {
  const route = currentRoute();
  let request = activity;
  let log = null;
  try {
    const payload = await api(`/ui/api/requests/${encodeURIComponent(activity.id)}`);
    if (payload?.request) request = payload.request;
    if (payload?.log) log = payload.log;
  } catch {
    // The ring may have dropped the entry; show the copy the list already has.
  }

  // The fetch may outlive the tab that started it; never open a stale detail
  // on the page the operator navigated to.
  if (currentRoute() !== route) return;

  const inspectable =
    log &&
    (log.request_body != null ||
      log.response_body != null ||
      log.upstream_request_before != null);
  const inspectAction = inspectable
    ? `<button class="btn" type="button" data-inspect>${icon('exchange')} Inspect</button>`
    : '';

  openDrawer({
    title: 'Call detail',
    subtitle: request.id,
    actions: `${inspectAction}<button class="btn" type="button" data-copy>${icon('copy')} Copy id</button>`,
    body: detailMarkup(request),
    onMount: (root) => {
      root.querySelector('[data-copy]')?.addEventListener('click', async () => {
        try {
          await copyText(request.id);
          toast('Request id copied');
        } catch {
          toast('Could not copy');
        }
      });
      root.querySelector('[data-inspect]')?.addEventListener('click', () => {
        openInspector(request, log);
      });
    },
  });
}

function detailMarkup(request) {
  const kind = statusKind(request);
  const usage = request.input_tokens != null || request.output_tokens != null;

  return `
    <dl class="detail">
      <dt>Status</dt>
      <dd><span class="status"><span class="lamp lamp--${kind}" aria-hidden="true"></span>${escapeHtml(statusLabel(request))}</span></dd>
      <dt>Time</dt>
      <dd>${clock(request.time)} <span class="muted">· ${timeAgo(request.time)}</span></dd>
      <dt>Method</dt>
      <dd>${escapeHtml(request.method)}</dd>
      <dt>Path</dt>
      <dd>${escapeHtml(request.path)}</dd>
      <dt>Model</dt>
      <dd>${escapeHtml(request.model || '—')}</dd>
      <dt>Upstream</dt>
      <dd>${escapeHtml(request.upstream || '—')}</dd>
      <dt>Stream</dt>
      <dd>${request.stream ? 'yes' : 'no'}</dd>
      <dt>Duration</dt>
      <dd>${duration(request.duration_ms)}</dd>
      <dt>TTFB</dt>
      <dd>${request.ttfb_ms == null ? '—' : duration(request.ttfb_ms)}</dd>
      <dt>Response</dt>
      <dd>${escapeHtml(request.response_id || '—')}</dd>
    </dl>
    <dl class="detail">
      <dt>Input</dt>
      <dd>${usage ? number(request.input_tokens) : '—'}</dd>
      <dt>Output</dt>
      <dd>${usage ? number(request.output_tokens) : '—'}</dd>
      <dt>Cached</dt>
      <dd>${number(request.cached_tokens)}</dd>
      <dt>Cost</dt>
      <dd>${cost(request.cost_usd)}</dd>
    </dl>
    ${
      request.error
        ? `<dl class="detail"><dt>Error</dt><dd class="error-text">${escapeHtml(request.error)}</dd></dl>`
        : ''
    }
  `;
}
