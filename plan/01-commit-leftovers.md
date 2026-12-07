# 01 Commit the finished work in the working tree

Several interrupted conversations left their edits mixed together on `main`. The app compiles with all of
it. Split it into one commit per feature. Don't rewrite or extend the features.

Cheapest way: go through `git diff HEAD -- <file>` file by file, build one patch per feature and stage it
with `git apply --cached`. `ARCHITECTURE.md` and `src/ui/menus/list.rs` are already staged, so take care
that they don't end up in the wrong commit. The shared files are `src/orbit/state.rs`, `src/ui/stream.rs`,
`src/ui/mod.rs`, `src/ui/prefs.rs` and `ARCHITECTURE.md`. If two features can't be separated there, commit
them together and say so in the message.

1. Instant message sending, `PersistWorker`: `src/orbit/{session_journal,session_store,core,engine}.rs`. [agy 7f05912e]
2. Reopening restores background conversations, and Autoresume in Settings > General > Startup:
   `src/ui/{mod,prefs}.rs`, `settings/{general,search}.rs`, parts of `src/orbit/{core,state,backend}.rs`. [codex 01a24d2f-f5e5]
3. Thinking blocks shown between the texts where they happened, not combined when there is text between
   them, times not added up: `state.rs`, `stream.rs`, `conversation/mod.rs`, `tests/thoughts.rs`. [agy 203f21b7]
4. agy's live steps checklist: `src/orbit/acp/*`, `checkpoint.rs`, `state.rs`, `inspector/{steps,mod}.rs`,
   `stream.rs`, `setup.rs`, `meissa/src/ui/inspector.rs`. [agy f1f3c97c]
5. Fixed-size `tok`/`ctx` dots in Active sessions: `inspector/sessions.rs`, `session_usage.rs`,
   `tests/conversation.rs`. [codex 01a24d2e-f843, claude 14aef54a]
6. New-tab menu, `/backend` and `/` with the sidebar model selector's rows: `menus/list.rs`. [codex 01a24d1f-3c70]
7. Themes with shapes and effects, font sets, speech bubble: `src/ui/{look,font_sets,fonts,style,glass,tool,composer}.rs`,
   `style/work.rs`, `fx/mod.rs`, `settings/{look,fonts_ui,kit,mod,search}.rs`, `sidebar/{pill,top}.rs`,
   `tabs/strip.rs`, `inspector/card.rs`, parts of `stream.rs`, `mod.rs`, `prefs.rs`. [agy 34403210]
8. `AGENTS.md`: the rule about keeping `-b` in versions.

Leave `src/orbit/remote.rs` and `src/orbit/remote/` uncommitted: that is part 02. `.local-verify-restore/`
is a leftover cargo build folder, not source.
