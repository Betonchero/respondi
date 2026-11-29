let keyProvider = () => '';

export function setKeyProvider(provider) {
  keyProvider = provider;
}

export class ApiError extends Error {
  constructor(status, code, message) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.code = code;
  }
}

function headers(extra = {}) {
  const result = { Accept: 'application/json', ...extra };
  const key = keyProvider();
  if (key) result.Authorization = `Bearer ${key}`;
  return result;
}

export async function api(path, options = {}) {
  const response = await fetch(path, {
    ...options,
    headers: headers(options.headers),
    cache: 'no-store',
  });

  const type = response.headers.get('content-type') || '';
  const payload = type.includes('application/json')
    ? await response.json().catch(() => null)
    : await response.text();

  if (!response.ok) {
    const error = payload && typeof payload === 'object' ? payload.error : null;
    throw new ApiError(
      response.status,
      error?.code || 'http_error',
      error?.message || response.statusText || 'request failed',
    );
  }

  return payload;
}

export async function openEventStream({ signal, onEvent, onOpen }) {
  const response = await fetch('/ui/api/events', {
    headers: headers({ Accept: 'text/event-stream' }),
    cache: 'no-store',
    signal,
  });

  if (!response.ok) {
    throw new ApiError(response.status, 'stream_error', 'event stream refused');
  }
  if (!response.body) {
    throw new ApiError(0, 'stream_error', 'event stream unavailable');
  }

  onOpen?.();

  const reader = response.body.getReader();
  const decoder = new TextDecoder();
  let buffer = '';

  for (;;) {
    const { value, done } = await reader.read();
    if (done) break;
    buffer += decoder.decode(value, { stream: true }).replaceAll('\r\n', '\n');

    let boundary = buffer.indexOf('\n\n');
    while (boundary !== -1) {
      const frame = buffer.slice(0, boundary);
      buffer = buffer.slice(boundary + 2);
      dispatch(frame, onEvent);
      boundary = buffer.indexOf('\n\n');
    }
  }
}

function dispatch(frame, onEvent) {
  let name = 'message';
  const data = [];

  for (const line of frame.split('\n')) {
    if (!line || line.startsWith(':')) continue;
    const split = line.indexOf(':');
    const field = split === -1 ? line : line.slice(0, split);
    const value = split === -1 ? '' : line.slice(split + 1).replace(/^ /, '');
    if (field === 'event') name = value;
    else if (field === 'data') data.push(value);
  }

  if (data.length === 0) return;
  try {
    onEvent?.(name, JSON.parse(data.join('\n')));
  } catch {
    // A malformed frame is dropped; the stream stays open.
  }
}
