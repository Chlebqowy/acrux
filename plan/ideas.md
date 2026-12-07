# Ideas, not decided

- Maybe add a manual-centric mode where the app is oriented around actual coding and the agent is secondary

Found by two agent comparisons of Acrux and Orbit, not asked for by the user: [agy b90af822, agy 776af6bf]

Acrux:
- Split tabs: the state code exists (`toggle_split`, `split_pane`), but no command or view uses it.
- Config sync: split long Claude rules into files under agy's 24 KB limit, as Orbit does (`src/orbit/sync.rs`).

Orbit:
- Notifications when a turn finishes or needs approval.
- `/skills` picker, prompt history, resend, `/pause`.
- None effects mode, Paper theme, settings search.
- Agent defaults in settings (model, mode, effort, Ollama address).
- Open a folder from Files in the terminal.

Custom tiny UI framework with docs and guides that uses the app's egui elements. Accessible to agents and end users. Used mainly for custom modules but also other things. Also target using it to explain stuff visually. Give common examples to promote consistency between the app and modules.
