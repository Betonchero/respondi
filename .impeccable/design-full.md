---
name: respondi exchange
description: Operator dashboard for the respondi gateway, drawn as a mid-century telephone exchange.
colors:
  primary: "#a3562f"
  primary-deep: "#7d3f22"
  primary-soft: "#ecd9cb"
  paper: "#e8e4da"
  panel: "#f3f0e8"
  panel-recessed: "#ded9cd"
  panel-well: "#d2ccbd"
  ink: "#17191a"
  ink-secondary: "#3b3d3a"
  muted: "#5f5e57"
  rule: "#c9c3b5"
  rule-strong: "#a9a294"
  signal-green: "#2f6b4f"
  signal-amber: "#8a6218"
  signal-red: "#9c3527"
typography:
  display:
    fontFamily: "Plex Sans, ui-sans-serif, system-ui, sans-serif"
    fontSize: "26px"
    fontWeight: 600
    lineHeight: 1.15
    letterSpacing: "-0.03em"
  title:
    fontFamily: "Plex Sans, ui-sans-serif, system-ui, sans-serif"
    fontSize: "13px"
    fontWeight: 600
    lineHeight: 1.5
    letterSpacing: "0em"
  body:
    fontFamily: "Plex Sans, ui-sans-serif, system-ui, sans-serif"
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.5
    letterSpacing: "0em"
  control:
    fontFamily: "Plex Sans, ui-sans-serif, system-ui, sans-serif"
    fontSize: "12px"
    fontWeight: 500
    lineHeight: 1.5
    letterSpacing: "0em"
  field:
    fontFamily: "Plex Sans, ui-sans-serif, system-ui, sans-serif"
    fontSize: "13px"
    fontWeight: 400
    lineHeight: 1.5
    letterSpacing: "0em"
  label:
    fontFamily: "Plex Sans, ui-sans-serif, system-ui, sans-serif"
    fontSize: "10px"
    fontWeight: 600
    lineHeight: 1.4
    letterSpacing: "0.1em"
  data:
    fontFamily: "Plex Mono, ui-monospace, SFMono-Regular, Menlo, monospace"
    fontSize: "12px"
    fontWeight: 400
    lineHeight: 1.5
    letterSpacing: "0em"
    fontFeature: "tnum"
  data-micro:
    fontFamily: "Plex Mono, ui-monospace, SFMono-Regular, Menlo, monospace"
    fontSize: "10px"
    fontWeight: 400
    lineHeight: 1.4
    letterSpacing: "0em"
rounded:
  sm: "2px"
spacing:
  "2": "2px"
  "8": "8px"
  "10": "10px"
  "12": "12px"
  "14": "14px"
  "16": "16px"
  "32": "32px"
components:
  button-primary:
    backgroundColor: "{colors.primary}"
    textColor: "#ffffff"
    typography: "{typography.control}"
    rounded: "{rounded.sm}"
    height: "30px"
    padding: "0 10px"
  button-primary-hover:
    backgroundColor: "{colors.primary-deep}"
  button-default:
    backgroundColor: "{colors.panel}"
    textColor: "{colors.ink}"
    typography: "{typography.control}"
    rounded: "{rounded.sm}"
    height: "30px"
    padding: "0 10px"
  button-default-hover:
    backgroundColor: "{colors.panel-recessed}"
  button-ghost:
    backgroundColor: "transparent"
    textColor: "{colors.ink-secondary}"
    typography: "{typography.control}"
    rounded: "{rounded.sm}"
    height: "30px"
    padding: "0 10px"
  input-field:
    backgroundColor: "{colors.paper}"
    textColor: "{colors.ink}"
    typography: "{typography.field}"
    rounded: "{rounded.sm}"
    height: "32px"
    padding: "0 9px"
  select-field:
    backgroundColor: "{colors.paper}"
    textColor: "{colors.ink}"
    typography: "{typography.field}"
    rounded: "{rounded.sm}"
    height: "32px"
    padding: "0 28px 0 9px"
  nav-jack-item:
    backgroundColor: "transparent"
    textColor: "{colors.ink-secondary}"
    typography: "{typography.field}"
    rounded: "{rounded.sm}"
    height: "38px"
    padding: "0 10px 0 8px"
  nav-jack-item-active:
    backgroundColor: "{colors.panel}"
    textColor: "{colors.ink}"
  chip:
    backgroundColor: "{colors.panel-recessed}"
    textColor: "{colors.ink-secondary}"
    typography: "{typography.data-micro}"
    rounded: "{rounded.sm}"
    height: "21px"
    padding: "0 7px"
  chip-selected:
    backgroundColor: "{colors.primary-soft}"
    textColor: "{colors.primary-deep}"
  panel:
    backgroundColor: "{colors.panel}"
    textColor: "{colors.ink}"
    rounded: "{rounded.sm}"
  status-lamp:
    backgroundColor: "{colors.signal-green}"
    size: "7px"
  status-lamp-idle:
    backgroundColor: "{colors.rule-strong}"
  status-lamp-warn:
    backgroundColor: "{colors.signal-amber}"
  status-lamp-error:
    backgroundColor: "{colors.signal-red}"
  live-tape-row:
    backgroundColor: "transparent"
    textColor: "{colors.ink}"
    typography: "{typography.field}"
    padding: "9px 12px"
  live-tape-row-hover:
    backgroundColor: "{colors.panel-recessed}"
---

# Design System: respondi exchange

## Overview

**Creative North Star: "The Exchange Floor"**

respondi's dashboard is a staffed telephone exchange, not a control panel. Requests are calls, upstreams are ports, and the live tape is the switchboard. The operator walks in mid-shift: the room is quiet, the equipment is warm, and the only thing that moves is the board telling you a call just landed. Every surface is chalk-enamel paper or a sheet of raised panel stock; every separation is a hairline; every number is set in monospace like a stamped record. Nothing is decorative, because in a working exchange decoration is a fault.

The density is operator-grade. Rows sit at 38px in the rail, 30px for keys, 32px for fields, 21px for chips, and tabular data runs at 10–13px. The page never exceeds a 26px title, so the eye stays on the tape instead of on a hero. Depth is physical but shallow: surfaces are flat, and the only shadows in the system are two inset shadows that make the round jacks and port sockets read as holes punched in the panel.

The world's one luxury is copper. Oxidized copper marks the live circuit: the primary key, the selected jack, the focus ring, the caret, the text selection, the meter fill, the tape's blinking mark. It is never a background wash or a heading accent. Motion is state, not choreography: a new call slides in, the port lamp for that call flashes once, the live lamp breathes.

**Key Characteristics:**
- Chalk-enamel ground (`#e8e4da`) and one raised panel tone (`#f3f0e8`); the rail and wells step down through two darker stock tones.
- Oxidized copper (`#a3562f`) only on action, selection, focus, and the tape mark.
- 1px hairlines at two weights carry all separation; no card shadows, no gradients, no glass.
- One interface sans, Plex Sans (400–600), plus Plex Mono (400/500) for every machine-emitted value.
- 2px corners on rectangles; circles are reserved for jacks, sockets, and status lamps.
- Status is a 7px lamp plus a word; never color alone.
- The live tape leads the Overview; totals live in a ledger below it, never in KPI cards.

## Colors

A warm chalk-and-ink neutral field with a single copper conductor and a three-lamp signal family.

### Primary
- **Oxidized Copper** (`#a3562f`): the primary key, the selected jack pin, the focus ring, the caret, text selection, the store meter fill, and the tape's blinking mark. It is the only saturated copper on the floor.
- **Burnt Copper** (`#7d3f22`): hover and pressed state for the primary key, the selected nav code, and the link color — copper's working shade.
- **Pale Copper Wash** (`#ecd9cb`): the fill of a selected-status chip, always paired with Burnt Copper text.

### Secondary
- **Signal Green** (`#2f6b4f`): healthy state — the live lamp, an OK call status, a keyed admin API.
- **Signal Amber** (`#8a6218`): transitional or open state — connecting, reconnecting, an unkeyed admin API.
- **Signal Red** (`#9c3527`): failure — an error lamp, error text, an errored ledger value.

The three signal colors appear only as 7px lamps, dots, or short text runs. They never fill a panel, a row, or a button.

### Neutral
- **Chalk Enamel** (`#e8e4da`): the page ground and the well behind every input; the color of the room.
- **Raised Panel** (`#f3f0e8`): panel stock, the spine, the nav item at rest, button faces, the drawer. The one raised plane.
- **Recessed Rail** (`#ded9cd`): the patch rail, table-row hover, chip fill, ghost-button hover — a step down from the panel.
- **Socket Well** (`#d2ccbd`): jack wells, the store meter track, the skeleton fill. The deepest stock tone.
- **Ink** (`#17191a`): body text, headings, values, and the toast ground.
- **Secondary Ink** (`#3b3d3a`): nav labels, panel titles, chip text — present but quieter than ink.
- **Muted Ink** (`#5f5e57`): labels, timestamps, placeholders, secondary metadata. Meets 4.5:1 on paper.
- **Hairline** (`#c9c3b5`): every 1px rule between rows, panels, and sections.
- **Strong Hairline** (`#a9a294`): a border that must hold — control outlines, the selected nav item, the drawer edge, the socket rim.

### Named Rules
**The Copper Is a Lever Rule.** Copper appears only where the operator can act or where the system has selected something: keys, focus, selection, the selected jack, the meter, the tape mark. If a copper element cannot be clicked, chosen, or focused, it is decoration and does not belong on the floor.

**The Lamp Never Speaks Alone Rule.** Every lamp is followed by a word, and every status string carries a lamp. State is never encoded in color alone; a colorblind operator reads the same answer.

**The Two Planes Rule.** There is a ground (paper) and one raised sheet (panel). The two darker stocks are recesses for rails, wells, hover, and tracks, not a third plane. No gradients, no translucent glass, no tinted hero bands.

### Dark Theme
The same exchange at night: the ground drops to `#141513`, the raised panel to `#1c1e1b`, and the two recesses go darker than the ground (`#121311`, `#0e0f0d`). Ink becomes `#ece8de`; the rules soften to `#353730` / `#54564c`. Copper lifts slightly (`#ad5d34`) while link and selected text use the brighter `#d9986f` / `#e6b08c`; signal green/amber/red brighten to `#6cc79a` / `#e0b45a` / `#ef8274` so lamps and short text stay legible. The two-plane/hairline system, the copper lever, and the recess-only shadow vocabulary are unchanged; only the token values move.

The theme follows `prefers-color-scheme` until the operator presses the spine's sun/moon key, which stores an explicit light or dark choice in `localStorage` (`respondi.theme`) and updates `color-scheme` and `theme-color`. A tiny same-origin script in `<head>` applies the stored or system choice before the stylesheet paints, so there is no flash; the CSP still permits no inline script.

## Typography

**Display Font:** Plex Sans (variable 400–600, with system sans fallback)
**Body Font:** Plex Sans (same family)
**Label/Mono Font:** Plex Mono (400/500, with system mono fallback)

**Character:** IBM Plex's engineering grotesque carries the interface — slightly mechanical, unmistakably made for systems work, quiet at 12–14px. The mono is the same design DNA in its evidence mode: ids, paths, models, durations, token counts, and money. One family speaks; one family records.

### Hierarchy
- **Display** (600, 26px, 1.15, −0.03em tracking): page titles only; drops to 22px at 640px. The unlock screen uses a 22px cut of the same voice.
- **Title** (600, 13–16px, 1.5): the 16px wordmark (−0.03em), port names, upstream names, drawer titles (0.02em), and panel row names.
- **Body** (400, 14px, 1.5): interface copy, empty-state prose, and hints. Long copy is capped at 52ch.
- **Control** (500, 12px, 1.5): button labels. Sentence case, never uppercase.
- **Field** (400, 13px, 1.5): nav items, table cells, input and select values.
- **Data** (400/500, 10–13px, tabular numerals): ids, paths, models, methods, timestamps, durations, TTFB, token counts, costs, versions. Weight 500 is reserved for a value that must outrank its label, such as the spine statistics.
- **Label** (600, 10–11px, uppercase, 0.1–0.14em tracking): the plate labels on panel heads, table headers, field labels, the rail's "Patch bay," and the live-connection word.

### Named Rules
**The Data Wears Mono Rule.** Every value the machine emits is Plex Mono with tabular numerals; prose, labels, and actions are Plex Sans. A model id in a sans face or a duration in a proportional figure is off-system.

**The Plate Label Rule.** Uppercase tracked labels are plates fastened to a panel, table, field, or rail. They never float above a page heading as an eyebrow or kicker; a heading that needs context gets a panel header or a subtitle line.

**The One Family Rule.** No display face, no second sans, no downloaded icon font. Hierarchy comes from size, weight, and the sans/mono contrast — nothing else.

## Layout

The frame is a service spine over a patch rail. A sticky 56px spine holds the wordmark, the live lamp, three statistics, the theme key, and the lock key. Below it, a 208px sticky rail carries the nav jacks and the connection footer; the main column sits beside it, capped at 1500px with 28px top, 32px side, and 64px bottom padding. Both the spine and the rail are framed by single hairlines, never by shadow.

Overview opens with the live tape as a full-width panel, then a three-column grid of 1.35fr / 0.9fr / 0.75fr at a 16px gap: exchange ports, ledger, store. Settings runs two equal columns. Panels use a 44px-minimum head with 10px/14px padding and a 1px divider, then a 14px body or a flush body when the content is a row list. Vertical rhythm is carried by panel gaps (16px), row padding (8–14px), and hairlines; there is no large decorative whitespace and no card grid.

The tight scale: 2px between nav jacks, 8px between toolbar controls and button icons, 10px between toolbar items, 12px table cell padding, 14px panel padding, 16px panel grid gap, 32px main gutter. The type range stays 10–26px.

Responsive behavior is structural, not cosmetic:
- **1100px:** the Overview grid drops to two equal columns.
- **900px:** the rail becomes a horizontal strip above the main column (footer hidden, nav label hidden, 32px items), the main padding tightens to 20px/16px/48px, and Settings becomes one column.
- **800px:** the Overview grid becomes a single column.
- **640px:** the spine loses its divider and statistics; the page head stacks with full-width actions; the toolbar becomes a six-column grid with the search spanning all six and each field spanning two; the table drops its header and restacks each row into a two-column grid (time/status, call/latency, model/latency); the drawer becomes a bottom sheet (`min(72vh, 560px)`); nav codes disappear.

### Named Rules
**The Tape Leads Rule.** Overview begins with the full-width live tape. No hero number, no KPI card row, no sparkline above it. Totals belong in the ledger below, where they read as a record rather than a headline.

**The Hairline Frame Rule.** Separation is a 1px rule at `rule` weight, strengthened to `rule-strong` only where a boundary must hold (controls, the selected nav item, the drawer edge). Gaps do not substitute for rules, and shadows never do.

## Elevation & Depth

This system is flat. Surfaces do not lift, cards do not float, and nothing casts an outer shadow. Depth is conveyed by two devices only: 1px hairlines that draw the frame, and two inset shadows that sink the round jacks and port sockets into the panel so they read as physical holes. The rail is a darker stock tone rather than a shadowed column; the drawer is separated by a strong hairline rather than a cast shadow.

### Shadow Vocabulary
- **Jack Well** (`box-shadow: inset 0 1px 2px rgb(23 25 26 / 22%)`): the 18px nav jack, sunk into the rail.
- **Port Socket** (`box-shadow: inset 0 1px 3px rgb(23 25 26 / 24%)`): the 20px exchange-port socket that holds a status lamp.

No other shadow values are sanctioned. Toasts are solid ink blocks, not lifted cards.

### Named Rules
**The Recess Only Rule.** The only shadow is an inset at a round jack or socket. It describes a hole in the panel, not lift. Any outer shadow, glow, or drop shadow is a different world.

**The Drawer Is a Wall Rule.** The detail drawer and the mobile sheet attach to the frame with a `rule-strong` hairline and a 180ms slide; they do not float over a scrim with a shadow. Occlusion is handled by the fixed edge and focus trap, not by depth.

## Shapes

Rectangles take a 2px radius — the smallest radius that keeps a key from looking sharp without looking soft. Everything with a border is a square-cornered plate: panels, keys, fields, chips, table rows, the drawer, the toast. Circles are hardware: an 18px jack with a 6px pin in the rail, a 20px socket in the ports panel, a 7px lamp. The store meter is a 4px strip with a 1px border and a copper fill; the tape mark is a 2×12px copper bar. There are no pills, no border-left accent bars, no clipped or notched corners, and no rounded icon tiles.

### Named Rules
**The Two-Pixel Rule.** No rectangle exceeds a 2px radius. A pill is a different establishment.

**The Circle Means Connection Rule.** A circle is a jack, a socket, or a lamp. If a round element is not making a connection or showing state, it is a mistake.

## Components

### Buttons
Keys, not pills: a 30px plate with a 1px `rule-strong` outline, 10px side padding, a 6px icon gap, and 12px/500 labels. A 15px stroked SVG may lead the label; icon-only keys are 30×30.

- **Shape:** 2px radius, 1px border.
- **Primary:** copper fill, white text, copper border. Hover deepens fill and border to `primary-deep`.
- **Default:** panel fill, ink text, strong hairline border. Hover steps the fill to `panel-recessed`.
- **Ghost:** transparent fill and border, `ink-secondary` text; hover gains the recessed fill. Used for the theme, lock, and drawer-close keys.
- **Hover / Focus / Active:** background shifts on hover; `:active` nudges the key down 1px; focus is a 2px copper outline at 2px offset. Disabled drops to 50% opacity and `not-allowed`.

### Chips
Small monospace tags, 21px tall, 2px radius, 10px/400 Plex Mono.

- **Style:** `panel-recessed` fill with a `rule` border and `ink-secondary` text for inline data (upstream names, kinds).
- **Quiet variant:** transparent fill for a port name inside a table cell.
- **Selected/emphasis variant (`chip--copper`):** `primary-soft` fill, copper border, `primary-deep` text for page-level facts such as the ring capacity, version, or model count.

### Panels
The raised sheet, and the only one in the system.

- **Corner Style:** 2px radius.
- **Background:** `panel`.
- **Shadow Strategy:** none; see Elevation.
- **Border:** 1px `rule`.
- **Head:** 44px minimum, 10px/14px padding, 1px bottom rule, an 11px/600 uppercase plate title in `ink-secondary`, and a 12px meta slot.
- **Internal Padding:** 14px body; a flush body when the panel contains port, ledger, or upstream rows that draw their own 1px separators.

### Inputs / Fields
Fields are recessed wells in the panel: 32px tall, paper fill, strong hairline border, 2px radius, 13px value text, and a 10px/600 uppercase plate label sitting 5px above.

- **Focus:** border turns copper and a 2px copper outline sits at 0 offset — a doubled line, not a glow.
- **Placeholder:** `muted`.
- **Search:** the magnifier is an inline 15px stroked SVG inset at 9px; the input takes 30px left padding.
- **Select:** native appearance removed; a 12px inline SVG chevron sits 8px from the right edge, with 28px right padding.

### Navigation
A patch bay of four jacks in a 208px `panel-recessed` rail.

- **Item:** 38px tall, 2px radius, transparent by default, `ink-secondary` text at 13px. Left to right: an 18px round jack with a 6px pin, the section name, and a monospace `01`–`04` code pushed to the right.
- **Hover:** `rule` border and panel fill.
- **Active (`aria-current="page"`):** `rule-strong` border, panel fill, ink text, copper-dark code, copper jack pin. The current circuit is plugged in.
- **Mobile (≤900px):** the rail turns into a horizontal, scrollable strip of 32px items; the label and footer disappear. At ≤640px the codes disappear and items shrink to 34px.

### Status Lamps
A 7px circle with no border, live inside a status string or a port socket.

- **States:** green (`ok`, `live`), amber (`warn`), red (`error`), neutral hairline (`idle`).
- **Live pulse:** a 2.4s ease-in-out opacity breath, used only for the live-connection lamp.
- **Call flash:** a 500ms scale-from-1.9 settle on the upstream port lamp when a new call arrives.
- **Accessibility:** lamps are `aria-hidden`; the word beside them carries the meaning.

### Live Tape Rows
The signature component. A 13px table row, 9px/12px padding, hairline bottom border, hover fill `panel-recessed`, and an inset 2px copper focus outline. Clickable and Enter/Space operable; opening one raises the detail drawer.

- **Time:** mono, muted.
- **Call:** mono path, truncated, with a 10px mono subline of method and age.
- **Model:** sans, truncated.
- **Port:** quiet chip, or a muted dash.
- **Status:** lamp plus word.
- **Numbers:** latency, input/output tokens, and cost are right-aligned mono with tabular numerals; the hidden-on-small columns carry `hide-sm`.
- **Entry:** a new row slides down 6px over 220ms on `cubic-bezier(0.16, 1, 0.3, 1)`; no row re-animates once seen.
- **Empty state:** centered 13px muted copy with the `POST /v1/responses` instruction in a bordered mono code chip.

### Exchange Ports
The upstream inventory as hardware rows: a 20px socket holding a lamp, a 13px/600 port name, a 10px uppercase mono kind and model count, the default model as a mono subline, and a right-aligned mono last-call stamp. Rows divide by hairlines and never by gaps.

## Do's and Don'ts

### Do:
- **Do** reserve copper for action, selection, focus, the meter fill, and the tape mark; keep it off backgrounds and headings.
- **Do** build all structure from 1px `rule` / `rule-strong` hairlines and the 2px radius.
- **Do** set every machine value in Plex Mono with `tabular-nums`, including ids, paths, durations, tokens, and money.
- **Do** pair every lamp with a word and every status word with a lamp.
- **Do** use `panel-recessed` and `panel-well` only as recesses: rail, wells, hover, tracks.
- **Do** keep the live tape full width at the top of Overview and put totals in the ledger below.
- **Do** use inline stroked SVG for icons at 1.6px stroke, 15–18px size; the exchange mark and search magnifier are already inline.
- **Do** honor `prefers-reduced-motion`; the global override collapses animation to 0.01ms and one iteration.

### Don't:
- **Don't** add outer shadows, glows, or floating cards; the only shadow is an inset jack or socket well.
- **Don't** introduce a display face, a second sans, a glyph icon font, or a hosted icon set.
- **Don't** use uppercase tracked text as an eyebrow or kicker above a heading; it exists only as a plate on a panel, table, field, or rail.
- **Don't** exceed a 2px radius on rectangles or turn a key or chip into a pill.
- **Don't** use hard offset shadows, gradients, glass, or purple anything.
- **Don't** fill an ordinary panel, row, or button with a signal color; green, amber, and red are lamp and text weights, except the dedicated warning field that uses the amber family on its own tokens.
- **Don't** add decorative charts, sparklines, or invented metrics; real data and honest unknowns only.
- **Don't** make a round element that is not a jack, socket, or lamp.
