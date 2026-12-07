# 13 Pairing

Read: `src/ui/menus/settings/bridges.rs`, pairing and tokens in `src/orbit/remote.rs` (grep `pair`, `token`),
`src/orbit/tls/`. Orbit's side: `pair.rs` and `/pair` in `agy-pocket`. Do part 02 first. [codex 01a24bdf, agy 776af6bf]

Already done, don't redo: TLS with a pinned fingerprint, strict WebSocket checks, secure token generation, safe
creation of the TLS identity, cutting off phones when sharing stops.

4. Raise `PEER_COMPAT` in both apps if the link changed (see `AGENTS.md`).
