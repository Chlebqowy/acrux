# 08 Menus and sidebar

Read what each item names. Needs part 01 first.

1. `/hex <path>` typed in the composer isn't recognised: add `hex_arg` to `has_argument` (`src/ui/commands.rs:477`). [claude 14aef54a]
2. Hover box shouldn't expand when it doesn't need to: `src/ui/tip.rs`. [agy 838860fc]
3. Show the sessions in the sidebar on terminal, editor, files and app tabs too. Clicking one goes to its tab or
   opens a new one. The list comes from the focused agent tab's state, so it's empty elsewhere
   (`src/ui/sidebar/lists.rs:66`, `sidebar/mod.rs:245-310` and `777-790`). `open_session_at` (`ui/mod.rs:1037`)
   already finds an existing tab. [agy 9de534dc]
4. App tabs: the sidebar should show the same agent that New starts (`last_agent` in `ui/mod.rs`, `new_session`
   at line 990). Ask the user first: only highlight the agent, or also show its chat next to the app? [codex 01a24b9e]
5. `/pwd` and `/open <path>`, as in Orbit. Suggested by an agent's comparison, not by the user, so ask first. [agy 776af6bf]
