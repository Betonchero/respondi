---
version: 1
slug: "ui"
primary_target: "ui"
related_targets: []
---

# Surface: /ui

## Scope

The embedded operator dashboard served at `/ui/`: Overview, Requests, Models,
and Settings/Health. Read-only. It is an Operate surface: the visitor completes
a task (inspect traffic, routing, models, and config), not a marketing surface.

## Audience and job

A developer or operator running the gateway locally or on a small host. They
open the dashboard to answer: is traffic flowing, which upstream served it, why
did a turn fail, what models are available, and is the store/auth configured as
intended? They are mid-task and already know HTTP and model ids.

## Action and proof

The primary action is scanning and filtering live activity, then opening one
request's detail. Proof is the gateway's own data: the in-memory activity ring,
the catalog, the config summary, and store state. No invented metrics or
charts.

## Constraints

- Vanilla ES modules, esbuild, embedded via build.rs.
- No request/response bodies, headers, or secrets in the log or API.
- Admin APIs behind `server.api_key`; static assets public.
- No purple gradients. No framework runtime. No hosted assets.

## Direction contract

THESIS: The gateway is a telephone exchange: requests are calls, upstreams are
ports, and the live tape is the switchboard. Refuse the generic sidebar-plus-
metric-cards dashboard.

OWN-WORLD: Chalk-enamel paper (#e8e4da), raised panel (#f3f0e8), ink (#17191a),
oxidized copper (#a3562f) for action and selection, signal green/amber/red for
state. Hairline rules, squared panels, small round lamps, mono for data, one
sans for the interface. No gradients, no glass, no soft-shadow cards.

STORY: The operator sees traffic land, follows a call to its upstream and model,
and can confirm store and auth state without reading a config file.

FIRST VIEWPORT: A 56px spine with the wordmark and a live lamp; a 208px patch-
rail nav; the main column opens on a full-width live tape of recent calls, with
the exchange ports and ledger below. The tape is the thesis, not a hero metric.

FORM: Operate dashboard, code-led. The signature interaction is the live tape:
new calls slide in and the upstream port lamp pulses for that call. Motion is
state, not choreography.

FINISH: unreviewed and undocumented is unfinished; this build ends with the
finish review, the verdict, DESIGN.md, and every shipping raster carrying its
provenance.
