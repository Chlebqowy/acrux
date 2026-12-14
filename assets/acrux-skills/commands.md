---
name: commands
description: Every slash command Acrux handles itself (tabs, panels, sessions, cloud, restart, shell `!cmd`…), which ones pass through to the agent, and the approval modes and effort levels per agent. Use when the user asks about a command or a mode.
---

# Acrux slash commands

## How the composer handles a `/` line

Typing `/` opens the slash menu, filtered as you type.
- Picking a row fills in `/name ` in the draft.
- Menu commands (settings, model, mode, effort, backend, resume, workspace) open at once.

A sent line goes through three steps:
1. **Acrux runs it itself** if it's one of its own commands (below).
2. **The engine runs it** if it's an engine command: session, agent or sync commands, `!cmd`.
3. **Anything else goes to the agent** as a plain prompt. That's how the agent's own commands and skills arrive, e.g. `/plan`, `/goal`, `/compact` and Claude skills.

Slash commands work from any mode. Keys only work in their mode (see the `main-window` skill and the sidebar's keys pane, F1).

## Shell without the agent

`!<cmd>`, `/run <cmd>` and `/sh <cmd>` run a shell command in the session's folder.
- The output shows in the conversation. **The agent doesn't see it.**
- Limits: 60 s, about 32 KB of stdout and 16 KB of stderr (the end of the output is kept).
- On a tab linked to another computer, the command runs there.

## Sessions and agents

| Command | Effect |
|---|---|
| `/new` | New session for the current agent |
| `/resume`, `/resume <id>` | Session picker, or resume that session |
| `/continue` | Continue the latest session (Claude, agy) |
| `/rename [title]` | Rename the session; with no title, opens the rename form |
| `/workspace`, `/cd [path]` | Folder picker; with a path, change the session's folder |
| `/open-folder` | Open-folder picker |
| `/pwd` | Toast the focused tab's folder |
| `/clear` | Clear the conversation **on screen only**; the agent keeps its context |
| `/halt`, `/stop` | Stop the running turn |
| `/resend` | Resend messages the agent never received |
| `/rollover` | Hand the session over to a fresh one |
| `/pause`, `/unpause` | Pause or resume all work |
| `/backend [agy\|claude\|codex\|local\|kimi]` | Agent menu, or switch agent |
| `/claude`, `/codex`, `/local`, `/agy [args]` | Switch to that agent; `/claude <prompt>` etc. also sends the prompt. `/agy <args>` runs `agy <args>` when agy is already active |
| `/coder [prompt]` | Local agent in code mode with the coder model |
| `/models`, `/agents`, `/mcp`, `/plugins` | Run `agy models`, `agy agents`, `agy mcp list` or `agy plugins list` |
| `/model [id]`, `/mode [id]`, `/effort [level]` | Open the picker, or set it directly |
| `/set-default model\|mode…` | Make the current choice the default |
| `/skills` | The agent's skills menu (picking one inserts its invocation into the draft; nothing is sent) |
| `/check-agents` | Detect the installed agents again |
| `/login` | Sign in to the active agent (Settings > Accounts) |
| `/suggest-1` … `/suggest-4` | Send one of the empty session's starter suggestions |
| `/reconnect` | Restart the agent process |

## Tabs and panels

| Command | Effect |
|---|---|
| `/new-tab [claude\|agy\|codex\|kimi\|local\|editor\|terminal\|files\|app [cmd]]` | New tab; with no argument, the new-tab picker |
| `/close-tab`, `/close` | Close the tab |
| `/next-tab`, `/prev-tab`, `/last-tab`, `/tab <n>` | Switch tabs |
| `/pin-tab`, `/move-tab left\|right`, `/rename-tab [name]`, `/duplicate-tab` | Tab tools (also in Tab mode) |
| `/close-other-tabs`, `/close-tabs-right` | Close several tabs |
| `/editor [path[:line]]`, `/edit`, `/open` | Editor tab, optionally on a file and line |
| `/hex [path]` | Hex editor tab |
| `/terminal [cmd\|bash\|wsl\|ps1]`, `/shell`, `/term` | Terminal tab; the shell choices apply on Windows |
| `/files [dir]`, `/fm` | Files tab |
| `/usage` | The usage view |
| `/sidebar`, `/inspector` | Show or hide the left sidebar or the right inspector |
| `/keys`, `/help` | Show every key in the sidebar's lower pane |
| `/commands` | Browse the sidebar's quick-commands list |
| `/more-sessions`, `/more-commands` | Move the sidebar's split between sessions and commands |
| `/card steps\|sessions\|limits\|remote`, `/inspector-up`, `/inspector-down` | Inspector cards |
| `/fold` | Expand or collapse the current item |
| `/zoom-in`, `/zoom-out`, `/zoom-reset` | Terminal or editor text size |
| `/guide-fit` | Morph or shrink the view around the mode guide |
| `/composer-mode`, `/conversation-mode`, `/tab-mode`, `/sidebar-mode`, `/inspector-mode` | Move the keyboard to that part |
| `/files-mode`, `/terminal-mode`, `/editor-mode` | Go to the nearest tab of that kind, or open one; repeat to cycle |
| `/terminal-next` | The terminal tab's next shell or agent TUI |

## Reading the conversation

| Command | Effect |
|---|---|
| `/page-up`, `/page-down`, `/top`, `/bottom` | Scroll |
| `/thought` | Show or hide thinking |
| `/prev-tool`, `/next-tool`, `/tool` | Step through tool cards, open or close one |
| `/copy` | Copy the last reply |
| `/changes` | Skills used and files changed |
| `/allow`, `/always`, `/deny` | Answer the approval card |
| `/notice open\|dismiss\|allow\|deny` | Act on the newest notification card |

## App, sync and linking

| Command | Effect |
|---|---|
| `/settings [tab]`, `/config` | Settings, optionally on a tab (`/settings look`) |
| `/setup`, `/auth` | Settings > Accounts |
| `/theme`, `/theme prev`, `/theme <name>` | Next, previous or a named theme |
| `/cloud save\|sync\|status\|init\|next` | Cloud conversations (`next` switches location) |
| `/sync [now\|on\|off\|status]` | Sync now, or turn background auto-sync on or off |
| `/remote [on\|off]`, `/remote accept\|reject\|forget` | Start or stop sharing this tab with Orbit on a phone (`Ctrl+Shift+L`), answer a pairing, or forget every linked device |
| `/copy-url` | Copy the pairing link |
| `/connect <url> [token]` | Link this tab to another computer's bridge (Settings > Bridges is easier) |
| `/rc [link]` | Claude Remote Control (Settings > Bridges), or join that link |
| `/restart`, `/restart now`, `/restart cancel` | Restart Acrux when idle (waits for turns and approvals; unsaved editor changes block it), now, or cancel |
| `/exit`, `/quit` | Quit |

## Passed to the agent

These are in the menu only as shortcuts; each agent treats them its own way: `/plan`, `/goal`, `/compact`, `/boost`, `/grill-me`, `/teamwork`, and any other unknown `/text`.

## Approval modes

Set a mode with `Ctrl+O`, `/mode`, the sidebar's Mode section, or the mode pill.

| Agent | Modes (default first) |
|---|---|
| agy, Claude | `auto` (approve everything), `manual` (an approval card per tool call), `accept-edits` (edits allowed, the rest asked), `plan` (plan only) |
| Codex | `auto-edit` (writes in the workspace), `suggest` (read-only), `full-auto` (no sandbox) |
| Kimi | `chat` only |
| Local | `chat` (Ollama), `code` (the local coder agent with tools) |

The first switch to Claude's `auto` shows a confirmation first.

## Effort

Set effort with `Ctrl+E`, `/effort`, or the sidebar's Effort section. The levels depend on the model:
- **Most current models:** low, medium, high, xhigh, max.
- **Codex:** low, medium and high.
- **Local models and some small models:** none.

Settings > Agents has the defaults.
