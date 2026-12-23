//! Search over the settings: a field in the header; while it has text, the page lists the
//! matching settings and picking one opens its tab. `/` or Ctrl+F focuses it, Enter takes the
//! first result.

use egui::{Id, Key, Modifiers, Rect, Ui, UiBuilder};

use super::SettingsTab;
use super::kit::{Input, hint, input, pill};
use crate::ui::style::Tokens;

/// (tab, setting, other words it is found by). Add a row with every new setting.
const INDEX: &[(SettingsTab, &str, &str)] = &[
    (SettingsTab::General, "Show the sidebar", "window panel"),
    (SettingsTab::General, "Show the inspector", "window panel"),
    (SettingsTab::General, "Around mode guide", "window morph shrink notch wrap terminal editor guide"),
    (SettingsTab::General, "Keep mode tips visible", "mode switch keyboard shortcuts guide always"),
    (SettingsTab::General, "Reopen last time's tabs and sessions", "startup restore"),
    (SettingsTab::General, "Autoresume interrupted conversations", "startup continue restart background sessions"),
    (SettingsTab::General, "Copy on select", "selection clipboard"),
    (SettingsTab::General, "Cards for other tabs", "notifications notify alert finished approval question toast timeout fade dismiss seconds"),
    (SettingsTab::General, "Desktop notifications", "notify toast libnotify windows system alert"),
    (SettingsTab::General, "Dotfiles folder", "bashrc zshrc profile micro terminal editor"),
    (SettingsTab::General, "Acrux config in Git", "cloud host backup upload download branch sync repository"),
    (SettingsTab::Look, "Theme", "colour color dark light paper appearance shape"),
    (SettingsTab::Look, "Your themes", "custom new add rename theme fork"),
    (SettingsTab::Look, "Custom colours", "color background surface accent text"),
    (SettingsTab::Look, "Agent colours", "color gold per agent"),
    (SettingsTab::Look, "App icon", "launcher window logo claude antigravity agy codex kimi local"),
    (SettingsTab::Look, "Quick accent override", "color accent rust cobalt gold cyan ember violet emerald"),
    (SettingsTab::Look, "Shapes, surfaces & backdrop", "corners sharp crisp rounded pill border weight glass solid framed sky flat zoom scale"),
    (SettingsTab::Look, "Speech bubble", "message prompt chat user bubble shape style alignment color colour"),
    (SettingsTab::Look, "Typography & font sets", "font orbit system custom pc only iosevka ttf otf typography"),
    (SettingsTab::Look, "Effects", "fast full none flat gradient animation blur performance"),
    (SettingsTab::Look, "Snow", "snow snowfall winter christmas"),
    (SettingsTab::ConversationUi, "Skills & tools used", "conversation chat tools collapsed expanded"),
    (SettingsTab::ConversationUi, "Sub-agents", "conversation chat subagent idle active finished collapsed"),
    (SettingsTab::ConversationUi, "File list", "conversation chat files changed only fold collapsed expanded"),
    (SettingsTab::Agents, "Agent defaults", "model budget mode effort local ollama"),
    (SettingsTab::Agents, "Conversation titles", "auto generate title prompt name chat rename model"),
    (SettingsTab::Accounts, "Accounts", "sign in login install claude codex antigravity"),
    (SettingsTab::Bridges, "Bridges", "phone link remote peer machine token url"),
    (SettingsTab::Editor, "Editor", "micro open files external"),
    (SettingsTab::Sync, "Sync", "cloud git repository location"),
    (SettingsTab::Sync, "Config sync", "agent base claude gemini codex pull apply push commit merge branch"),
    (SettingsTab::Keys, "Keyboard shortcuts", "keys bindings commands guide"),
    (SettingsTab::About, "About", "version crash log folder data report issue github email naron mobile android"),
];

fn matches(query: &str) -> Vec<(SettingsTab, &'static str)> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    INDEX
        .iter()
        .filter(|(tab, name, more)| {
            let text = format!("{} {name} {more}", tab.label()).to_lowercase();
            words.iter().all(|w| text.contains(w))
        })
        .map(|(tab, name, _)| (*tab, *name))
        .collect()
}

/// The field, in `rect`. Enter opens the first result.
pub fn field(ui: &mut Ui, rect: Rect, query: &mut String, tab: &mut SettingsTab, t: &Tokens) {
    let typing = ui.memory(|m| m.focused()).is_some_and(|id| egui::TextEdit::load_state(ui.ctx(), id).is_some());
    let asked = ui.input_mut(|i| {
        i.consume_key(Modifiers::COMMAND, Key::F) || (!typing && i.consume_key(Modifiers::NONE, Key::Slash))
    });
    if asked {
        // The `/` itself must not land in the field.
        ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(_))));
    }
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(Id::unique("acrux-settings-search")));
    let response = input(&mut child, "Search settings", query, "Search settings ( / )", Input::Text, t);
    if asked {
        response.request_focus();
    }
    if response.lost_focus()
        && ui.input(|i| i.key_pressed(Key::Enter))
        && let Some((first, _)) = matches(query).first()
    {
        *tab = *first;
        query.clear();
    }
}

/// The result list, in place of the tab's page.
pub fn results(ui: &mut Ui, query: &mut String, tab: &mut SettingsTab, t: &Tokens) {
    let found = matches(query);
    if found.is_empty() {
        hint(ui, "No setting matches.", t);
    }
    for (target, name) in found {
        if pill(ui, None, &format!("{} › {name}", target.label()), false, t) {
            *tab = target;
            query.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_finds_settings_by_any_word() {
        assert_eq!(matches("agent colours")[0].0, SettingsTab::Look);
        assert!(matches("DOTFILES").iter().any(|(tab, _)| *tab == SettingsTab::General));
        assert!(matches("zzzz").is_empty());
    }
}
