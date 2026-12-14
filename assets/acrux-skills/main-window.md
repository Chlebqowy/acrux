---
name: main-window
description: Acrux's main window - sidebar (agents, workspace/model/mode/effort pills, sessions, cloud, commands), tab strip and Tab mode, the conversation, approval/question cards, composer and queueing, notices, usage banner, inspector, keyboard modes.
---

# Acrux main window

## Layout

The window has three columns: the left **sidebar**, the **tab strip** above the **body** (the focused tab), and the right **inspector**.
- **The inspector:**
  - It shows only when the window is at least 1100 px wide.
  - `Ctrl+Shift+I` hides it.
  - Without it, the plan shows above the conversation instead.
- **The sidebar:** `Ctrl+Shift+B` folds it to a narrow rail. The rail holds agent icons, the theme button and Settings.

## Keyboard modes

The keyboard is always in one **mode**, shown by a floating mode guide with that mode's keys:

| Mode | Key | Moves the keyboard to |
|---|---|---|
| Composer | `Ctrl+Shift+Space` or `Ctrl+L` | the message box |
| Conversation | `Ctrl+Shift+M` | the messages |
| Tab | `Ctrl+Space` | the tab strip |
| Sidebar | `Ctrl+B` | the left sidebar |
| Inspector | `Ctrl+I` | the right inspector |
| Files / Terminal / Editor | `Ctrl+Shift+F` / `Ctrl+Shift+J` / `Ctrl+Shift+E` | the nearest tab of that kind (repeat to cycle) |
| Settings | `Ctrl+,` | the Settings window |

How keys behave:
- Keys only work in their mode, but slash commands work anywhere.
- `F1` or `/keys` lists every key in the sidebar.
- Settings > Keys rebinds them.
- In a terminal, only the mode switches, notices, zoom and guide-fit keys reach Acrux. Every other key goes to the shell.

## Sidebar

From top to bottom:

**1. Agent tiles:** agy, Claude, Codex, Kimi and Local.
- Each tile shows the model, a "Setup" badge (needs sign-in), or is dimmed (not installed).
- Clicking switches the focused agent tab's agent, or opens a tab for that agent.

**2. Selector pills:**
- **Workspace** (folder path): opens the folder picker, like `/workspace`.
- **Model:** opens a list of models, with a custom model ID field.
- **Mode:** a click cycles to the next mode. `Ctrl+O` opens the list.
- **Effort:** a click cycles. `Ctrl+E` opens the list. Hidden when the model has no effort levels.

**3. "SESSIONS (n)":** this agent's sessions in the current folder, with "New".
- Each row shows the title, folder, agent and age.
- Hovering a row shows a pencil (rename) and a trash can. The trash turns into a red "Delete"; click it again to delete.
- Right-click gives "Open in new tab".

**4. "CLOUD (n)":** conversations saved to Git, with "Save" and "Sync" ("Set up" when no repo is linked). Click a row to open it.

**5. "COMMANDS (n)":** the agent's slash commands. The "Keys" button (or `B` in Sidebar mode) flips it to the key table, where a click runs the key's command.

**6. Footer:**
- The theme button: click for the next theme, right-click for the previous one.
- "Link phone" (shows "Phone · N" while sharing, "Orbit peer" on a peer tab).
- The Settings gear.

Two drag handles resize the lists.

**Sidebar mode keys:**
- `1`–`8` jump to: Agents, Workspace, Model, Mode, Effort, Sessions, Cloud, Commands.
- `N` new session, `F2` rename, `Delete` twice to delete.
- `S` sync, `C` save to cloud.
- `Ctrl+Enter` opens a session in a new tab.

## Tab strip

**What a tab chip shows:**
- **Label:** the session title, or `<agent> · <folder>`.
- **The dot:**
  - pulses while the agent works
  - rings when it waits on an approval
  - shows an alert when out of usage
  - marks unread replies
- **A dirty editor tab** shows ● in its label.

**Tab kinds:** Agent, Editor, Hex, Terminal, Files, App and Usage.

**Mouse:**
- Click selects, double-click renames, middle-click closes, drag reorders.
- The right-click menu has Rename, Pin, Duplicate, Move, Close, Close others and Close to the right.
- "+" opens the **New tab** picker: the agents, "Current agent", "Editor", one row per shell, "Files" and "App".

**Keys:**
- `Ctrl+Tab` / `Ctrl+Shift+Tab` step through tabs. `Ctrl+1`…`Ctrl+8` go to a tab, `Ctrl+9` to the last one.
- `Ctrl+F4` closes the tab, `Ctrl+Shift+N` opens the New tab picker.
- `F7`/`F8`/`F9`/`F10` open a new agy, Claude, Codex or Local tab.
- `F4` editor, `F5` terminal, `Alt+F` files, `F3` usage.

**Tab mode** (`Ctrl+Space`):
- Arrows choose, Enter goes.
- `Shift+arrows` move the tab.
- `P` pin, `R` rename, `D` duplicate, `X` close, `O` close others, `E` close those to the right.
- `N` opens the picker. `A` opens an agent tab, `B` a terminal, `F` a files tab.
- Typing is impossible while it's active.

## Conversation (agent tab)

**Empty session:** a planet with four starters: "Map this repo", "Run the tests", "Review my diff" and "Plan a feature".
- If the agent's CLI is missing, an "<Agent> needs setup" card appears instead, with "Check again".

**Messages:** user prompts are bubbles on the right.
- A prompt the agent never got says "(not seen by the agent; Alt+Enter resends)".

**An agent turn shows, in order:**
1. **"Thinking"** (or "Thought for Xs"): folded by default.
2. **"N tools used":** badges for running and failed tools.
   - Each card has an icon, a title, a duration and a status (Queued, Running, Done, Failed).
   - Click a card to see DIFF, INPUT and OUTPUT.
3. **The reply:** rendered Markdown with highlighted code blocks.
4. **Sub-agents:** active ones are always shown, finished ones fold.
5. **The file list:** "N files (M modified)" with +/- line counts and a "Changed only" filter.
   - Each row has a badge (Written, Edited, Changed, Read, File).
   - A click opens the file in the default app. "Edit" opens it in Acrux's editor.

**Which files appear in the file list:**
- Files the agent read, wrote or edited.
- Files mentioned as `file://` URLs.
- Files its shell commands changed in the workspace (up to 30 per turn).
- Give full paths so the user can open them.

**The Plan:** published steps appear as a "Plan" card ("N/M done", with "Now" on the current step), in the inspector or above the conversation.

**Changes view:** `/changes` (or `F` in Conversation mode) lists the skills used and files changed, for this tool, this turn or the whole conversation.

**Conversation mode** (`Ctrl+Shift+M`, or Esc from an idle composer):
- Arrows move between parts. Enter or Space folds a part.
- `C` copies a part, `Shift+C` copies the last reply.
- `V` selects text, `T` toggles thinking.
- `Y`/`A`/`N` allow once, always allow, or deny.
- `I` or Esc returns to the composer.

How each fold starts is set in Settings > Look > "Chat messages".

## Approval and question cards

One card floats above the composer, oldest request first. "+N queued" shows how many more are waiting.
- **"APPROVAL REQUIRED":** shows the tool and its input.
  - Buttons: the agent's own options, or "Approve" (`Alt+Y`) and "Disapprove" (`Alt+N`).
  - "Always allow" is `Alt+A`.
  - Cards appear in `manual` mode, and for non-edits in `accept-edits`.
- **"QUESTION":** an agent's question (Claude's AskUserQuestion, agy's ask_question).
  - Pick options, then "Send answers" (it needs an answer for every question) or "Skip".

## Composer

**Placeholder:** "Message <agent>", or "Connect to send a prompt…" when the agent isn't connected.

**Keys:**
- Enter sends, Shift+Enter adds a newline.
- Up/Down walk earlier prompts.
- `Ctrl+M` model, `Ctrl+O` mode, `Ctrl+E` effort, `Ctrl+G` agent.
- `Alt+1` agy, `Alt+2` Claude, `Alt+3` Codex, `Alt+4` Local, `Alt+9` Kimi.
- `Ctrl+Shift+S` skills, `Ctrl+N` new session, `Ctrl+S` resume.
- `Ctrl+D` workspace, `Alt+Z` pause.

**While a turn runs:**
- "Stop generation" (or Esc / `Alt+X`) cancels it. Queued messages return to the draft.
- With text typed, "Queue message" sends it when the agent can take it. Queued prompts show with "Edit".

**Usage banner** (above the composer):
- "<Agent> … usage at ~N%" warns and can be dismissed.
- "<Agent> usage limit reached" stays.

**Toasts:** short messages just above the composer that fade on their own.

**Error popup:** a modal ("Warning", "Error"…) with "Copy", "Dismiss" and "Dismiss all (N)".

## Notices (other tabs)

When an agent in a tab you aren't looking at finishes, asks a question or needs an approval:
- **A card** appears in the conversation's bottom-right corner.
  - The newest card has "Allow", "Deny", "Open" and "Dismiss".
  - Keys, which work everywhere: `Alt+Shift+G` open, `Alt+Shift+D` dismiss, `Alt+Shift+Y` allow, `Alt+Shift+N` deny.
- **A desktop notification** appears while Acrux isn't focused.

## Inspector (right, at least 1100 px wide)

The header has "Collapse all" / "Expand all". Its cards, in order:
1. **Plan:** the current plan's steps.
2. **Active sessions:** every open agent tab with its state (Approval, Question, Out of usage, Working, Unread, Error, Idle). Click a row to go to that tab.
3. **Limits:** 5-hour and 7-day usage for Antigravity, Claude and Codex, plus Kimi's monthly quota. Shows reset times and has a "Refresh" button.
4. **Remote:** phone sharing. "Share to phone" / "Stop sharing", "Copy URL", and the pairing code with "Codes match" / "Reject".

**Inspector mode** (`Ctrl+I`): `1`–`4` pick a card.

## Usage tab

`F3` or `/usage` opens it. It's a token analyser over the local Claude Code, Antigravity, Gemini CLI and Codex transcripts.
- **Screens:** Overview, Chats, Categories, Subagents and Over time.
- **Filters:** the period (All time, Last 7 days, Last 30 days, Custom), the provider and the project.
- **Buttons:** "Refresh transcripts", "Copy resume command" (on a chat) and "Copy subagent CSV".
