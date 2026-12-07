# 06 Chat

Read: `src/ui/stream.rs` (grep for the item first), `src/ui/chat_fold.rs`. Mobile's version is
`agy-pocket/android-egui/src/chat.rs`. Needs part 01 first.

1. Queued message Edit button: make it consistent and placed correctly, "use an existing UI type for it". [agy b0d60fa2]
2. Mobile's thinking pill and tinted box. The edit exists: `git -C /d/tmp/acrux-verify diff` (one small change in
   `stream.rs`). Apply it by hand on top of the new thinking blocks. [claude 39ad0e52]
3. agy's steps on mobile. Orbit can already draw them (`step_checklist` in `chat.rs`), but the bridge only sends
   Claude's `TodoWrite` (`agy-pocket/bridge/server.mjs:3564`). Send agy's `update_steps` in the same way. Acrux's
   parser to copy from: `parse_plan_from_tool_value` in `src/orbit/acp/protocol.rs`. [agy f1f3c97c]
