---
name: tool-tabs
description: Acrux's Editor (Vis/View/Hex/Term, splits, command bar), Hex, Files, Terminal (shells, agent TUIs, acrux-edit) and App tabs - their buttons, keys, commands, limits and gotchas. Use when the user asks how to edit, browse, run a shell or host an app.
---

# Acrux tool tabs: Editor, Hex, Files, Terminal, App

**How to open them:**
- **Editor:** `F4`, `/editor [path[:line]]`.
- **Hex:** `/hex [path]`.
- **Terminal:** `F5`, `/terminal`.
- **Files:** `Alt+F`, `/files [path]`.
- **App:** New tab > App, or `/new-tab app [command]`.
- The "+" picker also opens all of them.

**Which computer:** they open on the focused tab's computer. On a peer tab, that's the linked computer.

## Editor

The editor is modelled on **micro**: its keys, its `settings.json` and its `bindings.json` all work.

**Toolbar:**
- Open, Close, and the `Vis | View | Hex | Term` switch.
- Cmd, Find, Undo, Redo, Indent, Dedent, Dup.
- Split, Wrap, Highlight, `A−` / `A+` zoom, Reload, Keys.
- "Save" on the right ("Saved" when clean).

**Modes:**
- **Vis:** the text editor.
  - Line numbers, live syntax highlighting (the first 4000 lines), a git diff gutter, bracket matching.
  - Undo goes back 100 steps.
- **View:** rendered Markdown. Only for `.md`, `.markdown`, `.mdx` and `.mkd` files. Switching between Vis and View keeps the draft.
- **Hex:** opens the file in a separate Hex tab.
- **Term:** runs the terminal editor from Settings > Editor (micro, nano, nvim or vim; Auto follows `$VISUAL`/`$EDITOR`) inside the pane.
  - Quitting it reloads the file.
  - Save in that editor itself.

**Keys:**

| Area | Keys |
|---|---|
| File | `Ctrl+S` save, `Ctrl+O` open, `Ctrl+Q` close, `Ctrl+R` reload |
| Edit | `Ctrl+Z`/`Ctrl+Y` undo/redo, `Ctrl+K` cut line, `Alt+Up`/`Alt+Down` move a line, `Ctrl+/` comment |
| Find | `Ctrl+F` find ("Find or :line"), `Ctrl+L` go to line, `Ctrl+N`/`Ctrl+P` next/previous match |
| Bars | `Ctrl+E` command bar, `Alt+E` shell bar, `Ctrl+G` key list |
| View | `Alt+Z` wrap, `Ctrl+=`/`Ctrl+-`/`Ctrl+0` zoom |
| Splits | `Ctrl+A`/`Ctrl+D` switch splits; `Ctrl+D` is **not** duplicate, use the Dup button |
| Cursors | `Alt+S`/`Alt+W` add a cursor on the line below/above, `Alt+C` or Esc clears them |

Custom keys come from micro's `bindings.json`. The Keys panel marks them with ★.

**Command bar** (`Ctrl+E`, prompt `>`): Tab completes, Up/Down browse history. Any micro action name also works.

| Command | Does |
|---|---|
| `save`, `w [path]` | save (`save <path>` sets the path) |
| `quit`, `q`, `qa` | close the pane or tab |
| `wq` | save, then close |
| `open`, `e [file]` | open a file; with no file, a file dialog |
| `vsplit`, `hsplit [file]` | split the pane |
| `goto line[:col]` | jump to a line |
| `find`, `findnext`, `findprevious` | search |
| `replace`, `replaceall <old> <new>` | replace (single words) |
| `set`, `setlocal <option> <value>` | set an option: tabsize, tabstospaces, autoindent, softwrap, ruler, diffgutter… |
| `toggle softwrap\|highlight` | toggle an option |
| `undo`, `redo`, `reload` | as named |
| `hex` | reopen the file in a Hex tab |
| `term [cmd]` | open the shell bar, or run a command in it |
| `help` | help |

**Shell bar** (`Alt+E`, prompt `$`):
- Runs one command in the file's folder (`sh -c`, or PowerShell on Windows).
- The UI waits while it runs.
- Output shows in a "Shell output" panel (the first 1200 characters).

**Splits:** the Split button, `vsplit` or `hsplit`. A split starts as a copy of the buffer.

**Unsaved changes and limits:**
- **Close, `Ctrl+Q`, `q` and `qa` discard unsaved changes without asking.** Tell users to Save first.
- A dirty tab shows ●. Unsaved changes block `/restart`, and switching to Term or Hex.
- Files must be UTF-8 without NUL bytes. Otherwise the editor shows "Not a text file (UTF-8). Open in Hex mode instead." and offers "Open in Hex".
- **CRLF line endings are saved as LF.**
- Opening a file that's already open focuses its tab.

## Hex tab

16 bytes per row, with hex and ASCII sides. Files up to 2 MB ("Too large for hex mode").

**Keys:**
- Typing `0-9 A-F` enters bytes. Tab switches sides.
- Arrows or `h/j/k/l` move; with Shift they select.
- Insert adds `00`. Del deletes.
- `Ctrl+C`/`Ctrl+X`/`Ctrl+V` copy, cut and paste.
- `Ctrl+F` finds, `Ctrl+L` goes to an offset.

**Commands** (`Ctrl+E`): `goto <offset>` (also `0xFF`, `+16`), `find <hex | "text">`, `insert <hex>`, `fill <byte> [count]`, `delete [n]`, `truncate <len>`, `text` (back to text).

## Files

Browses this computer, or the linked one on a peer tab.

**Toolbar:**
- "Home", "Up", "+ File", "+ Folder", "Terminal", "Refresh".
- Up to 3 recent-file pills.
- A path bar with "Go".

**The list:**
- Folders come first. Dotfiles are shown.
- **Clicking a file** opens it in the editor: Markdown in View, non-text in the default app.
- **File row buttons:** open in the default app, link to chat (adds the path to the agent's draft), edit, trash.
- **Folder row button:** a terminal there.

**Trash:**
- Del (or the trash button) arms it. Doing it again moves the file to `.orbit-trash/` in its folder.
- Files only, not folders. It isn't the OS trash.

**Keys:**
- Arrows move. Enter or Right opens; Left or Backspace goes up.
- `E` edit, `O` default app, `C` link to chat.
- `N` new file, `M` new folder.
- `T` terminal here, `Shift+T` terminal in the selected folder.
- `P` or `/` path bar, `R` refresh, Del trash.

## Terminal

A real terminal (VT100) with 1500 lines of scrollback.

**Shells:**
- On Windows: PowerShell, Command Prompt, Git Bash, WSL (`/terminal ps1|cmd|bash|wsl`).
- Elsewhere: `$SHELL`.

**Toolbar:**
- **The first key**, or `Alt+Shift+J`: cycles the shells and the current agent's own TUI (`Claude TUI`, `Codex TUI`, `agy TUI`, `Kimi TUI`). Sessions you leave keep running.
  - The agent TUI is the place for agent-native menus and logins that the chat doesn't show.
- **`A−` / `A+`:** zoom.
- **"Restart":** restarts the process.

**Copy and paste:**
- Drag selects (optional copy-on-select in Settings > General).
- `Ctrl+Shift+C` copies. `Ctrl+C` copies only when text is selected; otherwise it interrupts.
- `Ctrl+Shift+V` pastes.
- Right-click gives Copy, Paste, Clear, Restart.

**Scrolling:**
- Wheel or `Shift+PgUp`/`Shift+PgDn`.
- "↑ N lines" with "Jump to bottom" while scrolled up.
- Typing snaps back to the bottom.

**Opening a file in Acrux's editor from a shell tab:**
- Print `printf '\e]7777;acrux-edit;%s\a' <path>`. A relative path, or `path:line`, also works.
- Acrux doesn't install an `acrux-edit` command. Suggest this line, or a shell function wrapping it.
- It doesn't work in agent TUIs or on linked computers.

## App tab

Hosts another program's window inside Acrux (Windows, X11/XWayland, macOS).
- New tab > App starts a command, or takes over an open window.
- It hides in background tabs, and steps aside while a menu is open.

**Buttons:**
- "Fullscreen".
- "Give back": returns the window to the desktop.
- "Restart" / "Start again".

**When the app has the keyboard:** one chord releases it back to Acrux, and another toggles fullscreen:

| OS | Release input | Fullscreen |
|---|---|---|
| Windows | `Ctrl+Alt+F12` | `Ctrl+Alt+F11` |
| macOS | `Control+Option+F12` | `Control+Option+F11` |
| Linux | `Ctrl+Alt+Shift+F12` | `Ctrl+Alt+Shift+F11` |

On Linux, Settings > General > "Run on X11 (XWayland)" may be needed (restart after changing it).
