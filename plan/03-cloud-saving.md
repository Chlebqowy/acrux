# 03 Cloud saving

Read: `src/orbit/cloud.rs`, `src/orbit/config.rs` (lines 120-290), and the places below.

1. "Fix it autosaving stuff to cloud without the save button being used or the save to cloud shortcut in
   sidebar mode". Likely cause: `auto_sync_cloud` is on by default (`config.rs:226`), so
   `save_current_conversation` runs after every turn (`core.rs:827`), on exit (`core.rs:508`) and on sync
   (`engine.rs:919` and around 1783). Existing configs already have it saved as on.
2. "Save queued messages in the format (both android and pc)". Probably means the cloud conversation format:
   `cloud.rs` doesn't save the queue. (Queues already survive closing the app on both sides, but only
   locally.) The format is shared with Orbit, so change `agy-pocket` in the same way and keep old files readable.
