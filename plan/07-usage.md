# 07 Usage limits

Read: `src/ui/inspector/usage.rs`, `src/orbit/usage/{mod,fetch}.rs`.

3. Limits bar for agy's extra tokens. [codex 01a242a2]
   Blocked on a data source: `agy usage --json` reports no credit balance, and `/credits` only works in
   agy's interactive TUI (print mode sends it to the model as a prompt). The binary does carry
   `GetUserStatus` / `availableCredits`, an internal API that hasn't been tried.
