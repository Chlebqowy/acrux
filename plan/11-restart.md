# 11 Restart in place

Read: the startup restore code in `src/ui/mod.rs` (around 500-620), `SavedTab` in `src/ui/prefs.rs`, the exit path in
`src/orbit/core.rs` (around 495). Needs part 01, which adds restoring background conversations and Autoresume.

1. Restart the app with all tabs kept and nothing paused, including running turns and terminals. The agents are
   child processes of the app, so decide first what can really keep running, and tell the user. [claude c2c4300d]
2. Make updates use it.
