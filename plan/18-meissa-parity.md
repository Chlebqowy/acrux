# 18 Acrux's settings, modes and keybinds in Meissa

Read: `meissa/ARCHITECTURE.md`, `meissa/src/` (`keys.rs`, `settings.rs`, `ui/`). Acrux's side: `src/ui/menus/settings/`,
`src/ui/mode.rs`, `src/ui/commands.rs`, `src/ui/shortcuts.rs`.

Don't add separate tab types (no editor, files, terminal, usage or app tabs): Meissa has just the sidebar,
conversation, composer and inspector, so only what applies to those four comes over.

1. Settings: bring Acrux's settings to Meissa's Settings sheet.
2. Modes: Acrux's mode system, with modes for the sidebar, conversation, composer and inspector.
3. Keybinds: Acrux's keys for the above, also shown in the keys sheet.

- [ ] Future Meissa file manager/file lists: honour LS_COLORS for file/type colouring.
