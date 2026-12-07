# 15 Accounts and direct APIs

Read: `src/ui/menus/settings/actions.rs` (around 190-250), `src/ui/tos.rs`, `run_interactive_install` in
`src/orbit/agents.rs:289`. Orbit's versions: `settings_ui.rs`, `direct_api.rs`, `direct_chat.rs`, `direct_api_ui.rs` in
`agy-pocket`. Must follow the agents' terms of service. [agy 3e8ab213]

1. Install and sign in to the agents inside the app instead of in an external terminal window.
2. Direct HTTPS APIs: Anthropic, OpenAI, Gemini and custom OpenAI-compatible ones. Only stubs exist
   (`ApiProvider`, `TosAction::EnableApi`). Until it works, remove the claim from the text in
   `src/orbit/runtime_env.rs:26`, which tells agents that Acrux already has it.
