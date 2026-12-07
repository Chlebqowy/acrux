# 13 Pairing

Read: `src/ui/menus/settings/bridges.rs`, pairing and tokens in `src/orbit/remote.rs` (grep `pair`, `token`),
`src/orbit/tls/`. Orbit's side: `pair.rs` and `/pair` in `agy-pocket`. Do part 02 first. [codex 01a24bdf, agy 776af6bf]

Already done, don't redo: TLS with a pinned fingerprint, strict WebSocket checks, secure token generation, safe
creation of the TLS identity, cutting off phones when sharing stops.

1. Warn what a pairing link gives access to, in Acrux and in Orbit.
2. Pairing with approval: one-time invitations, a matching code confirmed on both sides, a separate token per device,
   "Forget phones". An older version is on the unmerged branch `origin/phone-link` (one commit, 2e6fcd4, 22 files),
   from before the current TLS and bridge code: take the ideas and pieces, don't merge it.
3. Harden phone-to-phone and phone-to-Termux links in Orbit.
4. Raise `PEER_COMPAT` in both apps if the link changed (see `AGENTS.md`).
