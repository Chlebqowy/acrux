# 07 Usage limits

Read: `src/ui/inspector/usage.rs` (168 lines), `src/orbit/usage/mod.rs`; grep in `src/orbit/usage/{fetch,parse}.rs`.

1. "Make the 5h reset the 7d one if 7d is hit": when the 7d limit is reached, the 5h reset time should show the 7d one.
2. "Make sure if no 5h limit is there (for example claude max) it shows that".
3. Limits bar for agy's extra tokens. [codex 01a242a2]
