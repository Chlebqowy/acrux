# Plan

Split by part of the code. Give one agent one part at a time, in this order, by sending it e.g.
`Do plan/04-terminal.md`. Use a new conversation for each part, so it only reads what it needs.

| Part | What | Size |
|---|---|---|
| [01](plan/01-commit-leftovers.md) | Commit the finished work sitting in the working tree. **Do this first** | medium |
| [02](plan/02-bridge-hosting.md) | Hosting the Orbit bridge from Acrux (half written, uncommitted) | large |
| [03](plan/03-cloud-saving.md) | Unwanted cloud saves, queued messages in the saved format | small |
| [04](plan/04-terminal.md) | Freeze on close, terminal modes, `acrux-edit` | medium |
| [05](plan/05-local-coder.md) | Local coder | large |
| [06](plan/06-chat.md) | Queued message button, thinking pill, agy steps on mobile | medium |
| [07](plan/07-usage.md) | 5h / 7d limits, agy extra tokens | small |
| [08](plan/08-menus-sidebar.md) | Hover box, sessions on every tab, slash commands | medium |
| [09](plan/09-editor-files.md) | Focused line, Term mode, open file in Files | small |
| [10](plan/10-build-size.md) | Build size and old worktrees | medium |
| [11](plan/11-restart.md) | Restart in place, used by updates | medium |
| [12](plan/12-look.md) | Finish themes, font sets and bubbles | small |
| [13](plan/13-pairing.md) | Pairing warnings and approval | large |
| [14](plan/14-remote-client.md) | Meissa connecting like Acrux, full remote control | large |
| [15](plan/15-accounts-apis.md) | In-app sign-in, direct APIs | large |
| [16](plan/16-app-tabs.md) | App tab capture and fullscreen on Linux and macOS | medium |
| [17](plan/17-release-sites.md) | Version tags, last beta, websites, packages | small |
| [18](plan/18-warp-and-byte.md) | Warp & Byte web page (separate project) | medium |

[plan/ideas.md](plan/ideas.md) has things that aren't decided yet. Don't start those without being asked.

## For the agent doing a part

- Read only your part's file and the code it names. In big files, grep first and read ranges. In
  `ARCHITECTURE.md`, grep for your modules instead of reading all of it.
- Line numbers are from 2026-12-07 and will move. Names in [brackets] are the old conversation
  (tool + start of its id). Its transcript is long, so only search it if the item isn't clear.
- Items are in order. Commit and push each one when it's done, and delete it from the part's file in the
  same commit. When the file is empty, delete it and its row above.
- Until parts 01 and 02 are done, other work is uncommitted in the tree: don't reset, stash or
  `git add -A`, and check `git diff --cached --stat` before each commit.
- If you find something that belongs to another part, add a line to that part instead of doing it.

## New, not sorted yet
