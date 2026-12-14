---
name: settings
description: Every tab of Acrux's Settings window (Accounts, Agents, Bridges, Editor, General, Keys, Look, Sync, About) with exact control labels, search, and what applies at once versus on Save. Use when the user asks where a setting is.
---

# Acrux Settings

## Opening and closing

**Open it** with `Ctrl+,` (press again to close), `/settings`, or the sidebar's gear.
- `/settings <tab>` opens a tab by name; case doesn't matter (`/settings look`).
- `/setup` and `/auth` open Accounts.
- "Set up cloud" opens Sync. Claude Remote Control opens Bridges.

**Close it** with Esc, the header's "Close settings" icon, a click outside, or "Cancel".

**Tab rail:** Accounts, Agents, Bridges, Editor, General, Keys, Look, Sync, About.
- General opens first.
- `Ctrl+Tab` / `Ctrl+Shift+Tab` walk the rail.

**Search:** the header field "Search settings ( / )". `/` or `Ctrl+F` focuses it; Enter jumps to the first hit. Results show as "Tab › Setting" pills. The index is hand-made, so not every control is searchable.

**Footer:** "Cancel" and "Save settings".

## What applies when

**At once, without Save:**
- everything on General
- almost everything on Look
- the About log checkbox
- the Direct API buttons
- action buttons (Install, Sign in, Sync, Upload…)

**Only on "Save settings":**
- Agents, Editor, Bridges, Sync and Keys
- Look's custom hex colours

Save checks the values first (hex colours, bridge URLs, usage budgets, key conflicts) and jumps to the tab with the problem. On success it shows "Settings saved" and closes the window.

**"Cancel"** drops the unsaved draft. Changes that already applied stay.

## Accounts

**Agent accounts** ("Install, update, and sign in to your agents"). One box per agent.
- **Status:** "Ready", "Needs sign-in", "Not installed", "Installing…", "Signing in…" or "Not checked (open an agent tab)".
- **Buttons:** "Install" / "Update" (or "Open downloads"), "Sign in" and "Terms".
- **Install log:** shown below as "Installing / updating…" or "Last install / update".
- **Sign-in box:** "Copy code", "Open sign-in page", "Copy link", "Use a code instead", a "Sign-in code" field, "Send" and "Stop".
- **"Check again"** re-reads the statuses.

**Direct APIs (no CLI or bridge):**
- Pick Gemini, Anthropic, OpenAI, Kimi or Custom (OpenAI-compatible).
- Fill in "API key", "Model ID" and "Base URL" (required for Custom).
- Buttons:
  - "Enable direct API" (later "Save API settings")
  - "Test & fetch models", after which model pills appear
  - "Disable"
  - "Terms"
- These act at once, outside the Save draft.
- Direct chats are text only, with no tools or files. Keys stay on this computer and are never synced.

## Agents

- **New sessions:**
  - "Default agent"
  - "Default effort" (Low, Medium, High, XHigh, Max)
  - "Effort for <model>", shown when the focused session has a model
- **Default modes:** per agent, "Use usual mode" or a fixed mode.
- **Default models:** per agent, a field (placeholder "Agent default") plus quick-pick pills.
- **Local LLM:** "Server address" (Ollama, default `127.0.0.1:11434`).
- **Usage budgets:** "Antigravity, 5 hours", "Antigravity, 7 days", "Claude, 5 hours" and "Claude, 7 days". Values look like `25M` or `500k`.

## Bridges

**Bridge peers & pairing** ("Other machines running Orbit"):
- **Peers:** a pill per saved peer, plus "+ Peer".
- **"Link type":** "Orbit bridge" or "Claude Remote Control".
  - **Orbit bridge:** "Quick pair" takes a "Pairing link" and "Apply".
  - **Claude Remote Control:** paste the "Remote Control link" and tap "Join session".
- **Peer fields:**
  - "Peer name"
  - "Bridge URL"
  - "Auth token"
  - "Default workspace path (optional)"
  - "Hide this address in the sidebar"
- **Peer buttons:** "Use", "Disconnect" and "Remove peer".
- **While pairing:** "Confirm" or "Cancel pairing".

**Claude Remote Control:** "Start claude rc" / "Stop claude rc", "Join session" and "Copy URL".

**Pair another device** (lets Orbit on a phone drive this computer):
- "Start sharing" / "Stop sharing".
- "Copy pairing link", or the QR code.
- "Forget phones".
- When a device asks to pair: "Codes match" or "Reject".

## Editor

**Terminal editor**, used by the editor's Term mode:
- Pills: Auto, micro, nano, nvim, vim.
- "Custom command"; Auto follows `$VISUAL` / `$EDITOR`.

## General (applies at once)

- **Window:**
  - "Show the sidebar (Ctrl+Shift+B)"
  - "Show the inspector (Ctrl+Shift+I)"
  - "Around mode guide" (Morph or Shrink)
- **Startup:**
  - "Reopen last time's tabs and sessions"
  - "Autoresume interrupted conversations", which needs Reopen
  - "Remember the last agent mode"
- **Selection:** "Copy on select, like a terminal".
- **Notifications:**
  - "Cards for other tabs in the conversation's corner"
  - "Cards fade out after" (Never, 5 s to 1 min)
  - "Desktop notifications while Acrux isn't focused"
- **App tabs:** "Run on X11 (XWayland)", Linux only, needs a restart.
- **Dotfiles:** "Dotfiles folder".
- **Acrux config in Git:**
  - "Config repository" and "Config branch".
  - Buttons: "Upload" and "Download and apply".
  - Tokens and secrets are never uploaded.

## Keys

Every shortcut, one section per group: Mode switching, Globals, Notifications, and one per mode.
- **To rebind:** type a new key spec in the row's field. Clearing it restores the default (shown as the placeholder).
- **"Reset shortcuts"** drops every override.
- Conflicts are caught on Save.

## Look (applies at once, except custom hex colours)

**Theme & colours:**
- **"Theme":** Orbit, Black Hole, Starlight, Aurora Light, Paper, Slate or Custom.
  - Custom adds "Custom colours" and "Agent colour schemes".
- **"Colours follow the active agent".**
- **"Quick accent override".**
- **"Effects":** Full, Fast or None. None means solid fills and no decorative rendering.

**Shapes, surfaces & backdrop:**
- "Corners", "Surface finish", "Borders" and "Sky backdrop"
- "Interface scale" (90–120%)
- "Reset shape & backdrop overrides"

**Speech bubble** (with a live preview):
- "Bubble shape", "Bubble style" and "Alignment"
- "Bubble colour", which also takes a custom hex
- "Reset speech bubble"

**Typography & font sets:**
- **Built-in sets:** Orbit, Geometric, Mono and System.
- **"PC font sets":**
  - "Laptop (Iosevka)", "Editorial", "Classic Code"
  - "New custom set": "Body", "Headings" and "Code" slots, each with "Browse…"
  - "Pick from installed PC fonts…"
  - "Apply font set"

**Chat messages** (how items start out):
- "Skills & tools used" (Collapsed or Expanded)
- "Finished sub-agents" (Collapsed or Expanded)
- "File list" (Collapsed, Changed or Expanded)

## Sync

**Cloud conversations** (private Git repos):
- Locations are pills, plus "+ Location".
- **Fields:**
  - "Location name"
  - "Branch"
  - "Private Git repository URL"
  - "Local folder override (optional)"
- **Checkboxes:** "Location enabled" and "Auto-sync in the background (startup, after turns, every 5 min)".
- **Buttons:** "Sync now", "Initialize repo", "Status" and "Remove".

**Config sync** (the agents' setup folders in one Git repo):
- "Git repository URL".
- "Base config agent" (Claude, Gemini or Codex).
- Per agent: a checkbox and a "Branch" field.
- "Auto-sync agent setup folders".
- **Buttons:** "Pull & apply", "Commit & push", "Sync configs now" and "Config status".
- **"Sync the base branch with another branch":** "Merge into base", "Sync to branch" and "Two-way sync".
- "Publish lite branches for laptops and phones".
- "Last result" shows the output.

## About

- **Diagnostics:**
  - "Record terminal tabs to a separate log"
  - "Open event log", "Terminal log" and "Crash log", each with a Copy button
- **System & versions:**
  - the Acrux version (`v<version> · P<link compat>`)
  - the linked computer
  - the agents' CLI versions
  - "Renderer", "Platform" and "Settings folder"
  - Buttons: "Refresh" and "Copy folder path"
- **On a phone or tablet?:** "Get Orbit" (Acrux is desktop only).
