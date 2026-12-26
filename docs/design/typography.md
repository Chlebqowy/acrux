# Typography

How Acrux sets every piece of text: the faces, the roles, where each role is used, and the
colours text may have. The code is `src/ui/typography.rs` (roles + `Ink`), `src/ui/fonts.rs`
(the faces, copied from Orbit mobile) and `Tokens::ink` (colours). The rules come from
`agy-pocket/AESTHETIC.md` and Orbit mobile's egui code (`android-egui`: `fonts.rs`,
`drawer.rs`, `chat.rs`, `composer.rs`); where those say nothing, this file decides.

**The one rule:** text is drawn with a role from `ui::typography` and a colour from the `Ink`
table below (`t.ink(Ink::Muted)`, or the token field that row names, e.g. `t.muted`; new code
prefers `t.ink`). Don't build a `FontId`, call `FontId::monospace/proportional`, or colour text
with anything outside the table and its listed exceptions. If no role fits, add one to
`typography.rs` and to the table below; don't inline it.

```rust
use crate::ui::typography::{Ink, META};
let g = META.galley(ui, "2h ago", t.ink(Ink::Muted));          // painter code
ui.label(META.rich("2h ago").color(t.ink(Ink::Muted)));         // egui widgets
paint::one_line(ui, title, ITEM, t.ink(Ink::Primary), width);   // cut with …
paint::path_tail(ui, path, PATH, t.ink(Ink::Muted), width);     // keeps the path's end
```

## Faces

| Face | Family | Weights bundled | Used for |
|---|---|---|---|
| **Inter** | `Sans` | 400, 600 | Body text, controls, meta: anything you read as prose or press |
| **Space Grotesk** | `Display` | 500, 700 | Names of things you look for first: brand, panel/card titles, section labels, big figures |
| **JetBrains Mono** | `Mono` | 400, 700 | What a machine reads back: code, tool titles and I/O, paths, slash commands, URLs |

Fallbacks, in order: Noto Emoji, then Windows' Segoe UI Symbol (arrows, shapes, spinners), then the
font set's Extended characters face, then the bundled Noto Sans SC.
Weights resolve like CSS font matching: Inter 500 → 400 and 700 → 600; Space Grotesk 600 →
700. So `W700` on `Sans` renders as Inter SemiBold; ask for the weight the design means anyway.

Sizes follow mobile's scale (`TEXT_XS` 12, `TEXT_SM` 14, `TEXT_MD` 16, `TEXT_LG` 20,
`TEXT_XL` 26) with mobile's in-between sizes for dense rows (13, 11.5, 11, 10.5, 9.5).

## Roles

| Role | Face · weight · size | Extras | Where |
|---|---|---|---|
| `BRAND` | Display 700 · 20 | tracking −0.02, ramp gradient | Sidebar wordmark "Acrux" |
| `HERO` | Display 700 · 26 | tracking −0.02, ramp gradient | Engine name on an empty conversation |
| `HEADING` | Display 700 · 16 | | Panel headers ("Inspector") |
| `TITLE` | Display 700 · 14 | | Card titles (Plan, Tools, Subagents, Usage, Limits, Remote) |
| `LABEL` | Display 700 · 11.5 | tracking 0.06, UPPERCASE | Sidebar section labels (SESSIONS, COMMANDS) |
| `NUMBER` | Display 700 · 20 | | The figure a card is about ("37%") |
| `BODY_HEADING` | Display 700 · 16 | line 1.4 | Markdown `#`/`##` in the conversation |
| `INITIALS` | Display 700 · 12 | white | Session avatars |
| `BODY` | Sans 400 · 14 | line 1.5 | Messages, markdown paragraphs and lists |
| `BODY_STRONG` | Sans 600 · 14 | line 1.5 | Markdown bold, `###`, message authors ("You", the agent) |
| `ITEM` | Sans 500 · 13 | | List row titles: sessions, dropdown options |
| `CONTROL` | Sans 600 · 12 | | Buttons, chips, agent tiles, status chips, names in rows, limit agent names |
| `TEXT` | Sans 400 · 12 | line 1.45 | Short paragraphs in cards: plan steps, thoughts, notice detail, empty states |
| `TEXT_STRONG` | Sans 600 · 12 | line 1.45 | The current plan step |
| `TEXT_BOLD` | Sans 700 · 12 | line 1.45 | Notice titles (usage notice) |
| `META` | Sans 400 · 11 | | Timestamps, durations, counts, descriptions, hints ("Ctrl+I"), card meta |
| `CAPTION` | Sans 500 · 10.5 | | Second line of an agent tile ("Ready", the model) |
| `KICKER` | Sans 700 · 10.5 | tracking 0.06, UPPERCASE | Field labels in cards: DIFF, INPUT, OUTPUT, IN, OUT, CACHE, 5H, 7D, code-block language |
| `TAG` | Sans 600 · 10.5 | | Pill tags ("Claude"), the "Now" pill, small percentages |
| `BADGE` | Sans 600 · 9.5 | | The tiniest badge ("Alpha") |
| `CODE` | Mono 400 · 12 | line 1.5 | Code blocks, tool input/output/diff, previews |
| `CODE_LINE` | Mono 400 · 12 | one line | Tool titles, slash commands, the remote URL, permission tool title |
| `CODE_INLINE` | Mono 400 · 13 | line 1.5 | `inline code` inside `BODY` |
| `PATH` | Mono 400 · 10.5 | end kept (`path_tail`) | Paths in rows and dropdowns |
| `PATH_VALUE` | Mono 400 · 11.5 | end kept | The workspace path in its chip |

egui's own widgets (plain `ui.label`, tooltips, text fields, the error popup) get the same
faces through egui's text styles (`style::install_fonts`): Body = Inter 400 14, Button = Inter
600 12, Small = Inter 400 12, Heading = Space Grotesk 700 16, Monospace = JetBrains Mono 400
12.5. Prefer a role over these defaults in Acrux's own panels.

### Choosing

* A name you scan for → Display (`TITLE`, `HEADING`, `LABEL`). Everything you read → Sans.
  Anything copied into a terminal or editor, or that must line up as code → Mono.
* One step of emphasis per line: weight (`BODY` → `BODY_STRONG`, `TEXT` → `TEXT_STRONG`) or
  ink (`Primary` vs `Muted`), not both plus a size change.
* UPPERCASE only with the tracked roles (`LABEL`, `KICKER`); call `.to_uppercase()` on the text.
* Cut long single lines (`one_line`, `galley_ellipsized`); paths keep their end
  (`path_tail`). Paragraphs wrap (`galley_wrapped`, `job(.., width)`).

## Colours (`Ink`)

Every ink comes from the theme through `Tokens::ink`, so it follows the theme, the agent, the
phone-linked hue shift and the colour fade. Every role reads at 4.5:1 on the panels it sits on:
accent colours pass through `readable()` when the tokens are built, and the theme tests check
text, muted and accents on the background and text on fills.

| Ink | Token | Use for |
|---|---|---|
| `Primary` | `text` | Titles, names, message text, values, selected rows |
| `Secondary` | `text2` | Supporting text: code text, pending plan steps, path values in chips, unselected tool titles |
| `Muted` | `muted` | Meta, captions, descriptions, timestamps, done steps, empty states, hints, chevrons |
| `Accent` | `accent` | The agent's name in the stream |
| `AccentStrong` | `accent_strong` | Interactive accent text: slash commands, inline code, links, focused section labels, the "Now" pill |
| `OnFill` | `on_fill` | Text and icons on `fill_grad` (primary buttons, card badges, the current step) |
| `OnAccent` | `on_accent` | Text on a solid accent (the permission "Allow" button) |
| `Info` | `info` | Running, connecting, queued; meta counts while something runs |
| `Success` | `success` | Done, listening, phones connected, added diff lines |
| `Warning` | `warning` | Near a limit (meters ≥ 65–70 %), unsent message, permission prompt |
| `Danger` | `danger` | Failed, at a limit (≥ 85–90 %), errors, removed diff lines |

Colours that are deliberately not an `Ink`:

* **Ramp gradient** (`t.ramp_ink`, `paint::gradient_text`): `BRAND`, `HERO`. Also the list
  markers in markdown (`ramp_ink[1]`).
* **Each agent's own colour** (`acrux.agent_tokens(kind).accent`): agent tile names and the
  agent names in Limits keep their agent's colour whichever agent is active.
* **Tool tones** (`ui::tool::tone`): read `info`, edit `warning`, exec `success`, search
  `purple`, web `blue`, agent `ramp_ink[2]`, other `muted`. Only for tool icons, the card's
  left strip and wash, and the card's `KICKER` labels, never for body text.
* **White** on saturated avatar gradients (`INITIALS`).
* **Quotes and user messages** use `violet` for the bar and the author.
* **Disabled** text is its ink at `widgets::DISABLED` (0.42) opacity.

Between dark and light themes the colour fade dips text out and back in at the midpoint
(`Tokens::lerp`), so text never sits grey on grey. Nothing else should animate text colour.

## Checking

Screenshots (`cargo run --example screenshot`) in a dark and a light theme, e.g.
`ACRUX_DEMO=populated ACRUX_DEMO_LINKED=0 ACRUX_THEME=starlight`. Look for boxes
(missing glyphs), cut text and anything that is not one of the roles above.
`rg "FontId::|monospace\(|proportional\(" src/ui` should only find `fonts.rs` and `typography.rs`.
