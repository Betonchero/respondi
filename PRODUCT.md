# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Stack

Vanilla ES modules bundled with esbuild. No UI framework runtime. The production
build is embedded in the `respondi` binary by `build.rs`; Node is a build-time
dependency only.

## Users

The primary user is the developer or operator running `respondi` on their own
machine or a small self-hosted box. They are usually mid-task: checking that a
request reached the right upstream, seeing why a turn failed, confirming which
models an upstream exposes, or verifying that the store and auth settings are
what they intended. They know HTTP, model ids, and token pricing; they do not
want a chat playground or a hosted control plane.

## Product Purpose

`respondi` is a small, local, single-purpose Rust proxy that exposes an
OpenResponses-compatible API and translates requests to upstream LLM providers.
The dashboard exists to operate that gateway: show live traffic, route and
model information, store state, and redacted configuration. Success means the
operator can answer "is it working, where did that request go, and what is it
costing?" without reading logs or a config file.

## Positioning

One protocol in, many providers out. The front door speaks only OpenResponses;
Chat Completions, Anthropic Messages, Gemini interactions, and the OpenAI
Responses API are upstream dialects. The dashboard is an operating surface for
that one contract, not a general-purpose API gateway console.

## Operating Context

- Runs locally, in Docker, or on a small self-hosted host; the UI is opened in a
  browser on the same machine or over a trusted LAN.
- Requests arrive from SDKs, curl, agents, and WebSocket clients.
- The gateway may be configured with one upstream or several; model ids use
  `<upstream>/<model-id>` and unprefixed ids use the default upstream.
- Persistence is opt-in. Only `store: true` writes a turn, and only input/output
  items plus routing metadata are stored. Request and response bodies are never
  retained by the dashboard.
- The catalog (`GET /v1/models`) is an optional extension; the UI must explain
  the empty state when it is disabled rather than inventing models.

## Capabilities and Constraints

- Pages: Overview, Requests, Models, and Settings/Health.
- Live activity arrives over an SSE stream; polling is the fallback.
- The in-memory request log is a bounded ring buffer. It carries id, time,
  method, path, model, upstream, status, duration, TTFB, stream flag, token
  usage, cost, and error. It never carries request/response bodies, headers, or
  secrets.
- Admin APIs require `server.api_key` when one is configured. Static assets are
  public. The key is supplied by the operator and kept in `localStorage`; it is
  never embedded in the build.
- A non-loopback bind without an API key is a configuration error.
- `/v1/*` and `/healthz` behavior is unchanged by the dashboard.
- The UI is read-only. It does not create responses, edit configuration, or
  replay requests.

## Brand Commitments

- Name: `respondi`, Esperanto for "to answer".
- Voice: precise, quiet, local, and technical. No hype, no growth language.
- The interface must stay small and auditable, matching the Rust proxy.
- No purple gradients and no generic AI-dashboard styling. The committed visual
  direction is **Exchange**: a mid-century telephone exchange / patch bay, with
  chalk-enamel ground, ink, oxidized copper, signal lamps, hairlines, and data
  set in monospace. See the surface brief for the full contract.

## Evidence on Hand

- The gateway's real config, catalog, metrics, store, and request log provide all
  dashboard data. No customer names, benchmarks, testimonials, or pricing claims
  are invented.
- Model pricing shown in the UI comes from the catalog when present; unknown
  prices are shown as unknown, never estimated.
- The dashboard may show illustrative empty states, but live values always come
  from the running process.

## Product Principles

1. Operate, don't impress. The tool disappears into the task.
2. Show the mechanism: routing, upstreams, and the live tape are the product.
3. Never expose a secret or a body. Redaction is a hard boundary.
4. Prefer real data and honest unknowns over decorative charts.
5. Stay small: no framework runtime, no hosted assets, no telemetry.

## Accessibility & Inclusion

- Full keyboard operation, visible focus, and semantic landmarks.
- Body and placeholder text meet 4.5:1 contrast; large text meets 3:1.
- Motion respects `prefers-reduced-motion`.
- Status is never carried by color alone: every lamp has a text label or shape.
