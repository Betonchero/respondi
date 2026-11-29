import { icon } from '../icons.js';
import { escapeHtml } from '../format.js';

export function renderUnlock(root, { onSubmit, message = '' }) {
  root.innerHTML = `
    <main class="unlock">
      <div class="unlock__panel">
        <span class="wordmark">
          ${icon('exchange')}
          <span class="wordmark__name">respondi</span>
        </span>
        <h1 class="unlock__title">Unlock the exchange</h1>
        <p class="unlock__copy">
          The dashboard reads this gateway's admin API. Enter the
          <code>server.api_key</code> configured for this process. It stays in
          this browser and is sent only to this gateway.
        </p>
        <form class="unlock__form" novalidate>
          <div class="field">
            <label for="admin-key">Admin API key</label>
            <input
              class="input"
              id="admin-key"
              name="key"
              type="password"
              autocomplete="current-password"
              spellcheck="false"
              required
              autofocus
            />
          </div>
          <button class="btn btn--primary" type="submit">Connect</button>
        </form>
        <p class="unlock__error" role="alert" hidden></p>
      </div>
    </main>
  `;

  const form = root.querySelector('form');
  const input = root.querySelector('#admin-key');
  const button = form.querySelector('button');
  const error = root.querySelector('.unlock__error');

  if (message) {
    error.textContent = message;
    error.hidden = false;
  }

  form.addEventListener('submit', async (event) => {
    event.preventDefault();
    const key = input.value.trim();
    if (!key) {
      error.textContent = 'Enter the admin API key.';
      error.hidden = false;
      input.focus();
      return;
    }

    error.hidden = true;
    button.disabled = true;
    button.textContent = 'Connecting…';

    try {
      await onSubmit(key);
    } catch (failure) {
      error.textContent = failure?.message || 'Could not connect.';
      error.hidden = false;
      button.disabled = false;
      button.textContent = 'Connect';
      input.select();
    }
  });
}

export function renderFatal(root, { message, onRetry }) {
  root.innerHTML = `
    <main class="unlock">
      <div class="unlock__panel">
        <span class="wordmark">
          ${icon('exchange')}
          <span class="wordmark__name">respondi</span>
        </span>
        <h1 class="unlock__title">No answer</h1>
        <p class="unlock__copy">${escapeHtml(message)}</p>
        <button class="btn btn--primary" type="button">Retry</button>
      </div>
    </main>
  `;
  root.querySelector('button').addEventListener('click', onRetry);
}
