# Renderers: tools, subagents, usage and limits, remote

Structure from Orbit Deck (`agytui/src/ui/inspector.rs`, `stream.rs`), look from Orbit mobile
(`android-egui/src/chat.rs`, `composer.rs`, `drawer.rs`, `fx.rs`, `fonts.rs`), fonts per
`agy-pocket/AESTHETIC.md`. The pseudocode below is the spec; `src/ui/inspector/` and
`src/ui/stream.rs` implement it. No new backend: everything reads the tab's `AppState`
snapshot and sends the commands Deck already had (`Cmd::ToggleTool`, `Cmd::ToggleRemote`).

## Where things live (Deck's structure)

```
.window  { display: row }
  .sidebar    (left, 300, mobile drawer surface)          ← done
  .body       (the stream: messages + inline tool cards + usage notice)
  .inspector  (right, 300, the same surface mirrored; Ctrl+I hides it; gone under 1100 px)
    header      "Inspector"                          (Deck: header)
    .card#steps      Plan / TodoWrite checklist      (Deck: ▤ Steps)
    .card#tools      every tool call of the turn     (Deck: ◈ Tools, j/k + Enter)
    .card#subagents  Task / agent spawns             (Deck: ◇ Subagents)
    .card#skills     skills used, with counts       (Acrux)
    .card#usage      context window, tokens, cost    (Deck: ◉ Usage)
    .card#limits     5 h / 7 d windows per agent     (Deck: ◎ Limits)
    .card#remote     phone bridge                    (Deck: ◌ Remote, Ctrl+Y)
```

## Type (AESTHETIC.md, mobile `fonts.rs`)

```css
:root {
  --font-sans:    Inter;          /* 400, 600: body, controls, meta                    */
  --font-display: Space Grotesk;  /* 500, 700: titles, section labels, big numbers     */
  --font-mono:    JetBrains Mono; /* 400, 700: tool titles, paths, code, URLs          */
  --text-xs: 12px; --text-sm: 14px; --text-md: 16px; --text-lg: 20px;
}
.label    { font: 700 11px var(--font-display); letter-spacing: .06em; text-transform: uppercase; }
.meta     { font: 400 12px var(--font-sans); color: var(--text-muted); }
.number   { font: 700 20px var(--font-display); font-variant-numeric: tabular-nums; }
.code     { font: 400 12px/1.5 var(--font-mono); }
```

## Inspector shell

```css
.inspector {
  width: 300px; background: drawer-surface mirrored;      /* glass.rs: glass, ribbons, sheen, edge */
  display: flex; flex-direction: column;
}
.inspector > header {
  height: 56px; padding: 0 14px; display: flex; align-items: center; gap: 8px;
  font: 700 16px var(--font-display);                     /* "Inspector" */
  border-bottom: 1px solid var(--border);
}
.inspector > header .hint { margin-left: auto; font: 400 11px var(--font-sans); color: var(--text-muted); }  /* "Ctrl+I" */
.inspector > .scroll { overflow-y: auto; padding: 12px 14px; display: flex; flex-direction: column; gap: 10px; }
```

### The card (every section; mobile `.steps-card`)

```css
.card {
  background: var(--glass-grad);                          /* 150deg, fx::Tokens.glass_grad */
  border: 1px solid var(--border); border-radius: 14px;
  /* Effect: backdrop-filter: blur(12px) saturate(140%). egui can't sample the sky behind a
     panel, so the glass is a touch more opaque instead (mobile's Fast mode does the same). */
}
.card > header {                                          /* click or Enter: collapse */
  height: 44px; padding: 0 12px; display: flex; align-items: center; gap: 8px;
}
.card .badge {                                            /* 24x24, radius 7 */
  background: var(--fill-grad); color: var(--on-fill);    /* icon 13px: Bolt, Wrench, Spark, Chart, Clock, Phone */
}
.card .title  { font: 700 14px var(--font-display); }
.card .meta   { margin-left: auto; }                      /* "3/5 done", "6", "$0.18", "1 phone" */
.card .chev   { width: 15px; color: var(--text-muted); }
.card > .body { padding: 0 12px 12px; display: flex; flex-direction: column; gap: 6px; }
.card .empty  { font: 400 12px var(--font-sans); color: var(--text-muted); }  /* Deck's empty texts */
.card.focused > header { box-shadow: inset 0 0 0 1.5px var(--agent-line); } /* keyboard focus */
```

### Steps (mobile `step_checklist`, Deck's ▤ Steps)

```css
#steps header .progress { flex: 1; height: 6px; border-radius: 3px; background: var(--surface-raised); }
#steps header .progress > i { width: calc(done/total); min-width: 6px; background: var(--agent-grad); }
.step { display: grid; grid-template-columns: 22px 1fr auto; gap: 12px; min-height: 28px; }
.step .dot { 22px circle; font: 700 11px var(--font-sans); }
.step.done  .dot { background: var(--agent-soft); border: 1px solid var(--agent-line); content: ✓; }
.step.now   .dot { background: var(--fill-grad); color: var(--on-fill); content: n;
                   animation: step-glow 1.8s;  /* fx::step_glow: soft ring + agent-2 glow */ }
.step.next  .dot { background: var(--surface-raised); border: 1px solid var(--border-strong); }
.step .text { font: 400 12px/1.45 var(--font-sans); color: var(--text-secondary); }
.step.done .text { color: var(--text-muted); text-decoration: line-through var(--border-strong); }
.step.now  .text { font-weight: 600; color: var(--text); }
.step.now::after { content: "Now"; pill; background: var(--agent-soft); font: 700 11px var(--font-sans); }
.step:not(:last-child) .dot::after { /* timeline */ width: 2px; to next dot; background: done ? var(--agent-line) : var(--border-strong); }
```

### Tools (Deck's ◈ Tools list, mobile tool look in compact rows)

```css
.tool-row { height: 32px; display: flex; align-items: center; gap: 8px; padding: 0 6px; border-radius: 8px; }
.tool-row .icon   { 22x22; border-radius: 6px; background: tone 18%; icon 12px tone; }
.tool-row .title  { font: 400 12px var(--font-mono); flex: 1; text-overflow: ellipsis; }
.tool-row .dur    { font: 400 11px var(--font-sans); color: var(--text-muted); }
.tool-row .status { 8px dot: running = fx::dot_pulse (info), done = success, failed = danger, queued = ring }
.tool-row:hover   { background: var(--surface); }
.tool-row.selected {
  /* fx::selected_line: agent aura band + accent rail on the left; in Full effects a slow
     shimmer sweeps across (5.5 s) and a halo sits at the row's centre. */
}
.tool-row.open + .preview {                               /* Enter / click: Deck's 4-line preview */
  margin: 0 0 4px 30px; padding: 6px 8px; background: var(--code-bg); border: 1px solid var(--border);
  border-radius: 8px; font: 400 11px/1.45 var(--font-mono);
  /* diff: + lines success, - lines danger; else 2 lines of output in --text-secondary */
}
/* tones: read info · edit warning · exec success · search purple · web blue · agent ramp · other muted */
```

### Subagents (Deck's ◇ Subagents, mobile sub-agent tone)

```css
.agent-row { display: grid; grid-template-columns: 22px 1fr auto; gap: 8px; padding: 6px; }
.agent-row .icon  { 22x22 radius 6; background: agent-2 18%; Spark 12px agent-2; }
.agent-row .name  { font: 600 12px var(--font-sans); }
.agent-row .role  { font: 400 11px var(--font-sans); color: var(--text-muted); }
.agent-row .right { display: flex; gap: 6px; }
.agent-row .elapsed { font: 400 11px var(--font-sans); color: var(--text-muted); }
.chip { height: 20px; padding: 0 8px; border-radius: 10px; border: 1px solid tone 30%;
        background: tone-tint; font: 600 11px var(--font-sans); }
.chip.running::before { fx::dot_pulse (1.2 s) }  .chip.done::before { Check 10px }  .chip.failed::before { Alert 10px }
/* labels: Running · Done · Failed · Queued (mobile `status_label`) */
/* a running subagent row carries a 2px agent-2 45% rail on its left (mobile .subagent-body) */
```

### Usage (Deck's ◉ Usage)

```css
#usage header .meta { content: "$0.18" or "~$0.04"; font: 600 12px var(--font-sans); }
.context .numbers { display: flex; align-items: baseline; gap: 6px; }
.context .pct     { font: 700 20px var(--font-display); }           /* "37%" */
.context .of      { font: 400 12px var(--font-sans); color: muted; }  /* "74.8k of 200k context" */
.meter { height: 6px; border-radius: 3px; background: var(--surface-raised); }
.meter > i { background: var(--agent-grad); }
.meter.warn > i   { background: linear-gradient(90deg, var(--warning) 70%, mix(warning, danger)); }  /* ≥ 65 % */
.meter.danger > i { background: var(--danger); animation: glow-warn 2s;  /* fx::glow_warn halo */ } /* ≥ 85 % */
.stats { display: grid; grid-template-columns: repeat(3, 1fr); gap: 6px; }
.stat  { padding: 6px 8px; border-radius: 8px; background: var(--surface); border: 1px solid var(--border); }
.stat .label { .label; color: muted; }                             /* IN · OUT · CACHE */
.stat .value { font: 600 13px var(--font-sans); }                   /* "12.4k" */
.usage .foot { .meta; }                                            /* "8 turns · 6 tools" */
```

### Limits (Deck's ◎ Limits 5h / 7d)

```css
.limit { display: grid; grid-template-columns: auto 1fr; row-gap: 4px; }
.limit .who { font: 600 12px var(--font-sans); color: agent colour (readable); }  /* Antigravity, Claude */
.limit .who::before { 6px dot, agent gradient }
.window { display: grid; grid-template-columns: 22px 1fr 36px; gap: 8px; align-items: center; }
.window .span { .label; }                                          /* 5H · 7D */
.window .meter { as above; warn ≥ 70 %, danger ≥ 90 % (Deck) }
.window .pct  { font: 600 11px var(--font-sans); text-align: right; }
.window .reset { grid-column: 2 / 4; .meta; font-size: 11px; }     /* "resets 19:30" when known */
```

### Remote (Deck's ◌ Remote; mobile connection chip + segmented look)

```css
#remote header .meta { "1 phone" / "Off" }
.remote .status { display: flex; gap: 8px; align-items: center; }
.remote .chip.live::before { fx::dot_pulse success }               /* "Listening" */
.remote .chip.off  { neutral: surface-raised, border, muted text }  /* "Off" */
.remote .url { font: 400 12px var(--font-mono); background: var(--code-bg); border: 1px solid var(--border);
               border-radius: 8px; padding: 6px 8px; text-overflow: ellipsis; }
.remote .url .copy { ghost icon button 22px, Copy icon }           /* copies the URL */
.remote .actions .btn { secondary button: "Stop sharing" / "Share to phone", Phone icon; hint "Ctrl+Y" }
```

## Stream (the body)

### Tool card (mobile `show_tool`, Deck's inline row)

```css
.tool-item {
  background: var(--glass); border: 1px solid var(--border); border-radius: 8px;
  background-image: linear-gradient(90deg, tone 12%, transparent 60%);   /* the wash */
  box-shadow: inset 3px 0 0 tone;                                         /* left strip */
}
.tool-header { min-height: 44px; display: flex; align-items: center; gap: 8px; padding: 0 8px; }
.tool-header:hover { background: var(--surface); }                        /* only when it has details */
.tool-icon  { 28x28; border-radius: 8px; background: tone 18%; icon 14px tone; }
.tool-title { font: 400 12px var(--font-mono); color: var(--text); flex: 1; ellipsis; }
.tool-title .loc { color: var(--text-muted); }                            /* " · src/ui/mod.rs:48" (Deck) */
.tool-dur   { .meta; font-size: 11px; }                                   /* Deck's duration */
.status-chip { height: 22px; border-radius: 11px; padding: 0 8px; font: 600 12px var(--font-sans); }
.tool-body  { border-top: 1px solid var(--border); padding: 8px 12px 12px; display: grid; gap: 8px; }
.tool-body .label { font: 700 11px var(--font-sans); letter-spacing: .06em; color: tone; }  /* DIFF · INPUT · OUTPUT */
.tool-pre   { background: var(--code-bg); border: 1px solid var(--border); border-radius: 8px;
              padding: 8px 12px; font: 400 12px/1.5 var(--font-mono); color: var(--text-secondary); }
.tool-pre .add { color: var(--success); }  .tool-pre .del { color: var(--danger); }
.tool-item + .tool-item { margin-top: 6px; }
```

### Usage notice (mobile `usage_notice`, Deck's out-of-tokens banner)

```css
.usage-notice {
  max-width: 720px; border-radius: 14px; padding: 10px 12px; display: flex; gap: 10px;
  fx::floating(UsageNotice { limit }): glass-strong + tone tint, 1px warning (danger at the limit) border,
  float-in on entry (fx::presence, 260 ms, slight overshoot).
}
.usage-notice .icon  { Alert 15px, tone }
.usage-notice .title { font: 700 12px var(--font-sans); }            /* "Claude 5-hour limit reached" */
.usage-notice .body  { font: 400 12px/1.45 var(--font-sans); color: var(--text-secondary); }
```

## Motion budget

Everything is still unless an agent works or the pointer moves: dot pulses and step glow run
only while something is running (they request frames), the selected-row shimmer only on the
selected tool row, ribbons/edge only while busy. Fast effects (not exposed yet) park them all.
