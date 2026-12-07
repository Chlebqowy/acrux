# 05 Local coder

Read: `LocalClient` in `src/orbit/backend.rs` (from about line 2020 to 2560). `coder-verify` mode runs
`coder ask "<prompt>" --raw` once per message; `chat` mode talks to Ollama. The `coder` tool itself is in
`~/zimage` and is also used by other agents, so keep its existing options working.

Start from `coder agent --json-stream` (`~/zimage/coder_agent.py`, about 260 lines; started in `localllm.py:455`). It
already reads and writes files and runs commands in the workspace, and sends tool events and approvals as JSON lines.
Acrux doesn't use it yet. Switching to it covers most of item 4 and gives items 2, 3 and 5 a place to go. Its context
is small (8192 tokens by default), so the conversation has to be shortened for it.

1. "Make the local coder crash less". Find out what fails first: `[Local LLM` lines in
   `~/AppData/Roaming/acrux-ai/events.log` (267 MB, only grep it).
2. "Make it so that the app distinguishes between local coder starting and thinking."
3. "Make the local coder see the rest of the conversation". `coder ask` only gets the last prompt.
4. "Make the local coder be able to read and write files". Use the same approvals and file display as the other agents.
5. "make the local coders actually think about the prompt and how to implement the feature and look at the code
   whether it's good and fix any flaws instead of just doing it directly". The user wants this automatically for
   every local coder run through the app.
