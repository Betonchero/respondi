import { api } from '../api.js';
import { escapeHtml } from '../format.js';
import { openModal } from './modal.js';

export function openInspector(request, log) {
  const transforms = Array.isArray(log.transforms) ? log.transforms : [];
  const headers = Array.isArray(log.headers) ? log.headers : [];
  const enabled = new Set(transforms.map((transform) => transform.id));

  openModal({
    title: 'Inspect exchange',
    subtitle: request.id,
    body: inspectorMarkup(log, transforms, headers),
    onMount: (root) => {
      const native = root.querySelector('[data-native]');
      const error = root.querySelector('[data-error]');
      const toggles = [...root.querySelectorAll('[data-transform]')];

      const update = async () => {
        const selected = toggles
          .filter((toggle) => toggle.checked)
          .map((toggle) => toggle.dataset.transform);
        if (selected.length === transforms.length) {
          native.textContent = pretty(log.upstream_request_before);
          error.hidden = true;
          return;
        }
        try {
          const payload = await api(
            `/ui/api/requests/${encodeURIComponent(request.id)}/preview`,
            {
              method: 'POST',
              headers: { 'Content-Type': 'application/json' },
              body: JSON.stringify({ transforms: selected }),
            },
          );
          native.textContent = pretty(payload.body);
          if (payload.error) {
            error.textContent = payload.error;
            error.hidden = false;
          } else {
            error.hidden = true;
          }
        } catch (failure) {
          error.textContent = failure.message || 'Could not preview the transform';
          error.hidden = false;
        }
      };

      for (const toggle of toggles) {
        toggle.checked = enabled.has(toggle.dataset.transform);
        toggle.addEventListener('change', update);
      }
      update();
    },
  });
}

function inspectorMarkup(log, transforms, headers) {
  return `
    <div class="inspect">
      <div class="inspect__grid">
        <section class="inspect__pane" aria-labelledby="inspect-request-title">
          <div class="inspect__head"><h3 class="inspect__title" id="inspect-request-title">OpenResponses request</h3><span class="muted">client body</span></div>
          ${bodyMarkup(log.request_body, 'Request body logging is off for this record.')}
        </section>
        <section class="inspect__pane" aria-labelledby="inspect-native-title">
          <div class="inspect__head"><h3 class="inspect__title" id="inspect-native-title">Native request</h3><span class="muted">as sent upstream</span></div>
          ${headerMarkup(headers)}
          ${transformMarkup(transforms)}
          <pre class="script-code inspect__code" data-native tabindex="0">${escapeHtml(pretty(log.upstream_request_before))}</pre>
          <p class="inspect__error error-text" data-error hidden></p>
        </section>
      </div>
      <section class="inspect__pane inspect__pane--wide" aria-labelledby="inspect-response-title">
        <div class="inspect__head"><h3 class="inspect__title" id="inspect-response-title">Response</h3><span class="muted">terminal resource</span></div>
        ${bodyMarkup(log.response_body, 'Response body logging is off for this record.')}
      </section>
    </div>`;
}

function bodyMarkup(body, empty) {
  if (body == null) {
    return `<p class="drawer-section__empty muted">${escapeHtml(empty)}</p>`;
  }
  return `<pre class="script-code inspect__code" tabindex="0">${escapeHtml(pretty(body))}</pre>`;
}

function headerMarkup(headers) {
  if (headers.length === 0) {
    return '';
  }
  const rows = headers
    .map((header) => {
      const value = header.secret
        ? `<span class="chip chip--quiet">secret</span> ${escapeHtml(header.source)}`
        : escapeHtml(header.value ?? '—');
      return `<li><span class="mono">${escapeHtml(header.name)}</span><span class="inspect__value">${value}</span></li>`;
    })
    .join('');
  return `
    <div class="inspect__section">
      <div class="inspect__label">Headers</div>
      <ul class="inspect__headers">${rows}</ul>
    </div>`;
}

function transformMarkup(transforms) {
  if (transforms.length === 0) {
    return `<div class="inspect__section"><div class="inspect__label">Transforms</div><p class="drawer-section__empty muted">No request transforms.</p></div>`;
  }
  const rows = transforms
    .map(
      (transform) => `
        <label class="transform-toggle">
          <input type="checkbox" data-transform="${escapeHtml(transform.id)}" />
          <span class="mono">${escapeHtml(transform.id)}</span>
          <span class="muted">${escapeHtml(transform.source)}</span>
        </label>`,
    )
    .join('');
  return `
    <div class="inspect__section">
      <div class="inspect__label">Transforms</div>
      <div class="transform-list">${rows}</div>
    </div>`;
}

function pretty(value) {
  if (value == null) return '';
  return JSON.stringify(value, null, 2);
}
