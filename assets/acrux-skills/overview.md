---
name: overview
description: What Acrux is, how its window and tabs fit together, the environment agents run in under Acrux, and which other Acrux skill covers what. Read first when the user asks anything about the Acrux app itself.
---

# Acrux overview

Acrux ("Acrux AI" outside the app) is a desktop app (Windows, Linux, macOS) for driving AI coding agents in tabs over an animated sky:
- Google Antigravity (`agy`)
- Claude Code (`claude`)
- OpenAI Codex (`codex`)
- Kimi Code (`kimi`)
- local models (Ollama, `coder`)

It runs the agents' own CLIs on this computer. It can also drive another computer's agents, or be driven from the **Orbit** phone app. Acrux is the desktop sibling of Orbit, and **Meissa** is its terminal (TUI) sibling.

## The window at a glance

- **Left sidebar:** agent tiles; Workspace, Model, Mode and Effort pills; sessions; cloud conversations; commands/keys; theme, phone link and Settings.
- **Tab strip:** agent tabs plus Editor, Hex, Terminal, Files, App and Usage tabs. "+" opens a new one.
- **Body:** the focused tab. For an agent, that's the conversation with approval cards and the composer.
- **Right inspector** (wide windows): Plan, Active sessions, Limits, Remote.
- **Settings** (`Ctrl+,`): Accounts, Agents, Bridges, Editor, General, Keys, Look, Sync, About.

Acrux is keyboard-first. The keyboard is in one **mode** at a time (Composer, Conversation, Tab, Sidebar, Inspector, Files, Terminal, Editor), shown by a floating guide. `F1` lists every key.

## Which skill to read

| Topic | Skill |
|---|---|
| Slash commands, `!cmd`, approval modes, effort levels | `commands` |
| Sidebar, tabs, Tab mode, conversation, approvals, composer, notices, inspector, keyboard modes, Usage tab | `main-window` |
| Editor, Hex, Files, Terminal and App tabs | `tool-tabs` |
| Every Settings tab and control | `settings` |
| Installing and signing in, Direct APIs, linking computers, phone pairing, Remote Control, cloud and config sync, usage, updates, logs, troubleshooting | `connections` |

## What this means for you, the agent

- **Files you touch become clickable rows under your reply.** That covers files you read, write or edit, and files your shell commands change inside the workspace. Mention files by full path or `file://` URL so the user can open them.
- **Acrux handles some commands itself, so you never see them.** `/cd`, `/new`, `/mode`, `/editor`, `!cmd` and the rest are in the `commands` skill. If the user asks how to do one of those, tell them the command, key or UI control. Don't try to do it yourself.
- **In `manual` mode, your tool calls wait for the user.** An approval card asks for each one, and your questions (AskUserQuestion / ask_question) appear as cards.
- **The user may be working in another tab.** A notice card or desktop notification tells them when you finish or need an answer.
- **The user can queue follow-up messages while you work.**
- **The user may be driving this computer from Orbit on a phone, or from another computer.** Keep replies well structured; Markdown, tables and code blocks render natively.
- **To show the user a file, suggest `/editor <path>`.**
- **When pointing the user at something in the app, name the exact on-screen labels in quotes**, e.g. Settings > Bridges > "Start sharing".
- **These skills are written for the Acrux version stamped at the top.** If what the user sees differs, trust the screen and say so.
