---
name: connections
description: Installing and signing in to agents, Direct APIs, linking to other computers, sharing this one with Orbit on a phone, Claude Remote Control, cloud and config sync, usage, updates, logs and troubleshooting in Acrux.
---

# Acrux connections, sync and troubleshooting

Acrux runs the agent CLIs (agy, claude, codex, kimi, local models) on this computer. A tab can also drive another computer's agents over a link.

Acrux is desktop only (Windows, Linux, macOS). For phones, point the user to **Orbit**.

## Installing and signing in to agents

Settings > Accounts > "Agent accounts". Each agent has a card.
- **Install:**
  - "Install" / "Update" runs the official installer (npm for Claude, Codex and Kimi, Antigravity's install script, Ollama's installer) and shows a log.
  - A terms-of-service prompt comes first.
  - On macOS, local models show "Open downloads" instead.
- **Sign in:** "Sign in" runs the agent's own login (`agy acp --login`, `claude auth login`, `codex login`). The box offers "Copy code", "Open sign-in page", "Copy link", "Use a code instead" and a "Sign-in code" field.
  - `/login` does the same for the current agent.
- **Kimi:** no sign-in button. It counts as signed in with `KIMI_API_KEY` or `~/.kimi-code/config.toml`. Otherwise sign in from Kimi's own TUI (a terminal tab) or use a Direct API key.
- **Local models:**
  - These need Ollama answering on `127.0.0.1:11434`, or `ollama` / `coder` on PATH.
  - The server address is in Settings > Agents > "Local LLM".
  - The Ollama installer runs in a terminal tab.
- **Limits:**
  - Only one install and one sign-in run at a time.
  - A tab linked to another computer must sign in on that computer.
- **An empty tab saying "<Agent> needs setup"** means it isn't installed or signed in. Install or sign in, then "Check again" (or `/check-agents`).

## Direct APIs (no CLI)

Settings > Accounts > "Direct APIs (no CLI or bridge)":
1. Pick a provider (Gemini, Anthropic, OpenAI, Kimi, or Custom OpenAI-compatible).
2. Fill in "API key", "Model ID" and "Base URL".
3. Click "Enable direct API", then "Test & fetch models".

What to know:
- The chats are text only, with no tools, files or shell.
- Keys stay in `direct_api_keys.toml` on this computer. They are never synced or sent to a paired device.

## Driving another computer (bridge peers)

Settings > Bridges > "Bridge peers & pairing". "This computer" is built in.

**Pairing:**
1. Click "+ Peer".
2. Paste an `orbit://pair?…` link into "Quick pair" and click "Apply".
3. Compare the six-digit code on both machines.
4. "Confirm".

You can also fill in "Bridge URL" and "Auth token" by hand.

**Using a peer:**
- **"Use"** turns the focused tab into a **peer tab**. Its agents, models, modes, folder, files, shells and `/run` are all the other computer's.
- **"Disconnect"** returns the tab to this computer.

**If it fails:** "Check the bridge URL and token, or use USB forwarding on port 8787". Plain http is only allowed for loopback (USB forwarding); otherwise the link is https with a pinned certificate.

## Letting Orbit on a phone drive this computer

Settings > Bridges > "Pair another device", or `Ctrl+Shift+L` / `/remote`:
1. "Start sharing" serves this tab on `https://<LAN IP>:8787`.
2. "Copy pairing link" or the QR code. Each link pairs one device.
3. When "A device wants to pair. Code: NNNNNN" appears, check that the phone shows the same code, then click "Codes match" (or `/remote accept`).

Things to know:
- **A paired device gets full control** (commands, files, signed-in agents), so only pair your own devices.
- "Forget phones" (`/remote forget`) revokes every paired device.
- "Stop sharing" drops their connections.

## Claude Remote Control

- **Host a session:** Settings > Bridges > "Claude Remote Control" > "Start claude rc". It runs `claude remote-control` in the tab's folder. Then use "Copy URL" or "Join session".
- **Join a session:** `/rc <https://claude.ai/code/… link>`, or paste the link in Bridges and click "Join session". This opens it in the browser.

## Cloud conversations

Conversations are saved to private Git repos, the same format Orbit uses.

**Setting up** (Settings > Sync > "Cloud conversations"):
1. Click "+ Location".
2. Enter the "Private Git repository URL" and the "Branch".
3. Click "Initialize repo" once.
4. Optionally turn on "Auto-sync in the background (startup, after turns, every 5 min)".

**Using it:**
- The sidebar's "CLOUD (n)" list has "Save" and "Sync". It shows "Set up" when no repo is linked.
- Commands: `/cloud save|sync|status|init|next`.
- Git must already authenticate without prompts, e.g. with SSH keys or a credential helper.

## Config sync

**Agent setup folders** (Settings > Sync > "Config sync") keeps the Claude, Gemini and Codex setup folders in one Git repo.
- One agent is the base, and the others live on their own branches.
- Buttons: "Pull & apply", "Commit & push", "Sync configs now" and "Config status".
- `/sync on|off|status` controls background sync.

**Acrux's own settings** (Settings > General > "Acrux config in Git"):
- "Upload" and "Download and apply" sync settings, themes and the dotfiles folder to a branch (default `acrux-config`).
- Tokens and secrets are never uploaded. A download keeps this machine's own tokens and tabs.

## Usage limits

- **The usage view** (`F3`, `/usage`) and the inspector's limits card show 5-hour and 7-day limits for Antigravity, Claude and Codex, plus Kimi's monthly quota.
  - A `~` marks an estimate.
  - Unknown limits show N/A.
- **A banner above the composer** warns at 90% and stays while a limit is reached.
- **Budgets** are set in Settings > Agents > "Usage budgets".

## Notifications

Configured in Settings > General > "Notifications".
- **Cards:** when another tab's agent finishes, asks a question or needs an approval, a card appears in the conversation's corner.
  - `Alt+Shift+G` goes to it, `Alt+Shift+D` dismisses it.
  - `Alt+Shift+Y` / `Alt+Shift+N` allow or deny.
- **Desktop notifications** appear while Acrux isn't focused.

## Updates and restarts

**Installing a new version:**
- Installers come from the GitHub release: Windows setup, macOS `.pkg`, Linux `.deb`, `.rpm` or AppImage.
- From a source checkout, run `install.sh` (Linux and macOS) or `install.ps1` (Windows). They build with cargo and finish with `acrux-ai --restart`.

**Restarting** after an update:
- Running copies restart once they're idle.
- `/restart` waits for turns, approvals and questions.
- `/restart now` restarts at once and continues the interrupted turns.
- Unsaved editor changes always block a restart.

**Versions:** Settings > About.

## Where things live

| What | Linux and macOS | Windows |
|---|---|---|
| Settings (`config.toml`, `prefs.toml`, themes, API keys, `events.log`) | `~/.config/acrux-ai` | `%APPDATA%\acrux-ai` |
| State (sessions, `crash.log`, `terminal.log`, these skills in `acrux-skills/`) | `~/.local/state/acrux-ai` | `%LOCALAPPDATA%\acrux-ai` |
| Cloud checkouts (shared with Orbit's bridge) | `~/.local/share/orbit` | `%LOCALAPPDATA%\orbit` |

## Troubleshooting

1. **An agent won't start, or says "needs setup":** go to Settings > Accounts, install or sign in, then "Check again".
2. **A link fails:**
   - Is sharing on at the other end, and are both machines on the same network?
   - Is the URL https on the right port (8787 by default)?
   - Is a firewall in the way?
   - Is the token stale? If so, re-pair.
3. **The agent misbehaves:**
   - `/reconnect` restarts the agent process.
   - `/resend` resends messages it never got.
4. **Logs:** Settings > About > "Open event log" (agent traffic and connection errors), "Crash log", and "Terminal log" (after "Record terminal tabs to a separate log" is turned on).
