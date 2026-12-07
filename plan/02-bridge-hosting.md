# 02 Hosting the Orbit bridge from Acrux

Goal: a phone connected to Acrux can do everything it can do with `agy-pocket/bridge/server.mjs`. Files and
session/logs/usage/versions are committed (8cd8e8c, 5d84657). The rest is uncommitted. [agy ae5d2eb3]

Read: `src/orbit/remote.rs` (the message match is around line 670) and `src/orbit/remote/`. For each message
type, grep its handler in `server.mjs` and copy its behaviour; don't read that whole file.

1. `pty.rs` (`/ws/tui`, `cmd:exec`) is connected, but closing a PTY session hung when the agent stopped.
   It was changing `PtyInner`/`PtySession::kill()` to drop the writer and master so the reader thread ends;
   that edit was cancelled. Fix it and commit.
2. `examples/pentest_bridge_target.rs` doesn't compile against the current `RemoteServer::start` (one more
   argument) and `RemoteSnapshot` (`backend_id`, `effort`, `limits`).
3. Connect `auth.rs` (`auth:status/start/input/cancel`): written, but `remote.rs` has no `mod` line or handlers.
4. Connect `sync.rs` (`cloud:*`, `sync:*`): same state.
5. HTTP `/api/file` downloads (the phone uses it to open remote files in other apps).
6. `setup:*`, `local:status`, `bridge:pairing_info`, `bridge:enable_lan`.
7. `claude:rc_status/rc_start/rc_stop`: the code exists in `src/orbit/claude_rc.rs`, it only needs exposing.
