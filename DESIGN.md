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

<!-- impeccable:design-map -->
Name: respondi exchange
Colors: primary: primary #a3562f; secondary: signal-green #2f6b4f; neutral: paper #e8e4da; primary: primary-deep #7d3f22; primary: primary-soft #ecd9cb; secondary: signal-amber #8a6218 (+9 more in the sidecar)
Fonts: Plex Sans (display, title, body, control, field, label); Plex Mono (data, data-micro)
Spacing: 2 2px, 8 8px, 10 10px, 12 12px, 14 14px, 16 16px, 32 32px
Radius: sm 2px
North Star: "The Exchange Floor"
Rules:
- The Copper Is a Lever Rule. Copper appears only where the operator can act or where the system has selected something: keys, focus, selection, the selected jack, the meter, the tape mark.
- The Lamp Never Speaks Alone Rule. Every lamp is followed by a word, and every status string carries a lamp.
- The Two Planes Rule. There is a ground (paper) and one raised sheet (panel).
- The Data Wears Mono Rule. Every value the machine emits is Plex Mono with tabular numerals; prose, labels, and actions are Plex Sans.
- The Plate Label Rule. Uppercase tracked labels are plates fastened to a panel, table, field, or rail.
- The One Family Rule. No display face, no second sans, no downloaded icon font.
- The Tape Leads Rule. Overview begins with the full-width live tape.
- (+5 more)
Elevation:
- Jack Well: inset 0 1px 2px rgb(23 25 26 / 22%)
- Port Socket: inset 0 1px 3px rgb(23 25 26 / 24%)
Don't:
- Don't add outer shadows, glows, or floating cards; the only shadow is an inset jack or socket well.
- Don't introduce a display face, a second sans, a glyph icon font, or a hosted icon set.
- Don't use uppercase tracked text as an eyebrow or kicker above a heading; it exists only as a plate on a panel, table, field, or rail.
- Don't exceed a 2px radius on rectangles or turn a key or chip into a pill.
- Don't use hard offset shadows, gradients, glass, or purple anything.
- Don't fill an ordinary panel, row, or button with a signal color; green, amber, and red are lamp and text weights, except the dedicated warning field that uses the amber family on its own tokens.
- Don't add decorative charts, sparklines, or invented metrics; real data and honest unknowns only.
- Don't make a round element that is not a jack, socket, or lamp.
Full: .impeccable/design-full.md (read a section when you need its detail)
