//! Exercise the real Look controls, with a tall test viewport so every row is clickable.
use super::*;
use crate::ui::font_sets::FontMode;
use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};

struct Page {
    ctx: Context,
    app: Acrux,
    form: Form,
}

impl Page {
    fn frame(&mut self, events: Vec<Event>) -> Vec<(String, Pos2)> {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(552.0, 6000.0))),
            events,
            ..Default::default()
        };
        let mut output = self.ctx.run_ui(input, |ui| {
            let t = Tokens::build_with_look(&self.app.theme, None, 0.0, 1.0, &self.app.prefs.look);
            show(ui, &mut self.app, &mut self.form, &t);
        });
        output.textures_delta.clear();
        output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => {
                    Some((t.galley.text().to_owned(), t.visual_bounding_rect().center()))
                }
                _ => None,
            })
            .collect()
    }

    fn click(&mut self, group: &str, label: &str) {
        let rows = self.frame(vec![]);
        let pos = rows
            .iter()
            .skip_while(|(s, _)| s != group)
            .skip(1)
            .find(|(s, _)| s == label)
            .unwrap_or_else(|| panic!("missing {group} / {label}"))
            .1;
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos), button(true), button(false)]);
    }
}

#[test]
fn look_options_apply_and_reset() {
    let ctx = Context::default();
    crate::ui::style::install_fonts(&ctx, None);
    let mut app = Acrux::new(&ctx, Some("empty".into()));
    let form = super::super::actions::draft(&mut app, None);
    let mut page = Page { ctx, app, form };
    for mode in ThemeMode::ALL {
        page.click("Theme", mode.label());
        assert_eq!(page.app.theme.mode, mode);
        assert!(page.app.prefs.active_custom_theme.is_none());
    }
    page.app.set_theme(ThemeMode::Custom);
    for (i, (kind, _)) in SCHEME_AGENTS.into_iter().enumerate() {
        page.click("Agent colour schemes", kind.label());
        assert_eq!(page.form.scheme_agent, i);
    }
    let follow = page.app.prefs.per_agent_colors;
    page.click("Agent colours", "Colours follow the active agent");
    assert_ne!(page.app.prefs.per_agent_colors, follow);
    for icon in AppIcon::ALL {
        page.click("App icon", icon.label());
        assert_eq!(page.app.prefs.app_icon, icon);
    }
    for (mode, name) in [(Effects::Fast, "Fast"), (Effects::None, "None"), (Effects::Full, "Full")]
    {
        page.click("Effects", name);
        assert_eq!(page.app.prefs.effects(), mode);
    }
    macro_rules! choose {
        ($group:literal, $choices:ident, $($field:ident).+) => {
            for choice in $choices::ALL {
                page.click($group, choice.label());
                assert_eq!(page.app.prefs.look.$($field).+, choice, $group);
            }
        };
    }
    choose!("Quick accent override", AccentPreset, accent);
    choose!("Corners", CornerStyle, corners);
    choose!("Surface finish", SurfaceFinish, surface);
    choose!("Borders", BorderWeight, border);
    choose!("Sky backdrop", SkyStyle, sky);
    page.click("Interface scale", "+");
    assert_eq!(page.app.prefs.look.ui_scale, UiScale(105));
    page.click("Interface scale", "-");
    page.click("Interface scale", "-");
    assert_eq!(page.app.prefs.look.ui_scale, UiScale(95));
    page.click("Interface scale", "Reset");
    assert_eq!(page.app.prefs.look.ui_scale, UiScale::default());
    page.click("Interface scale", "Reset shape & backdrop overrides");
    assert!(!page.app.prefs.look.has_overrides());
    choose!("Bubble shape", BubbleShape, bubble.shape);
    choose!("Bubble style", BubbleStyle, bubble.style);
    choose!("Alignment", BubbleAlign, bubble.align);
    for (label, hex) in BUBBLE_SWATCHES {
        page.click("Bubble colour", label);
        assert_eq!(page.app.prefs.look.bubble.color, hex);
    }
    page.click("Bubble colour", "Reset speech bubble");
    assert!(page.app.prefs.look.bubble.is_default());
    for mode in FontMode::PORTABLE {
        page.click("Built-in font sets", mode.label());
        assert_eq!(page.app.prefs.font_mode(), mode);
    }
    if crate::ui::font_sets::SUPPORTED {
        for mode in FontMode::PC_CURATED {
            page.click("PC font sets (PC only)", mode.label());
            assert_eq!(page.app.prefs.font_mode(), mode);
        }
        page.click("PC font sets (PC only)", "New custom set");
        assert_eq!(page.app.prefs.font_mode(), FontMode::Custom);
        page.click("Custom font set name (PC only)", "Delete");
        assert!(page.app.prefs.font_sets.is_empty());
    }
}

#[test]
fn closing_and_immediately_reopening_discards_custom_edits() {
    use crate::ui::{Overlay, Shell, menus::SettingsTab};
    let shell = Shell::with_demo(Some("empty".into()));
    let mut app = crate::setup::build_with(crate::setup::config(), shell.clone());
    let ctx = Context::default();
    let mut frame = |events| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960.0, 640.0))),
            events,
            predicted_dt: 0.016,
            ..Default::default()
        };
        ctx.run_ui(input, |ui| app.frame_ui(ui)).textures_delta.clear();
        assert!(app.shown_errors().is_empty());
    };
    frame(vec![]);
    shell.with(&ctx, |a| {
        a.set_theme(ThemeMode::Custom);
        a.overlay = Overlay::Settings;
        a.menus.tab = SettingsTab::Look;
    });
    for _ in 0..8 {
        frame(vec![]);
    }
    let original = shell.with(&ctx, |a| {
        let form = a.menus.form.draft.as_mut().unwrap();
        let original = form.palette.clone();
        form.palette[3] = "invalid".into();
        assert_eq!(form.problem().unwrap().0, SettingsTab::Look);
        original
    });
    frame(vec![Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    shell.with(&ctx, |a| {
        assert_eq!(a.overlay, Overlay::None);
        a.overlay = Overlay::Settings;
    });
    frame(vec![]);
    shell.with(&ctx, |a| assert_eq!(a.menus.form.draft.as_ref().unwrap().palette, original));
}

#[test]
fn editing_stock_forks_and_themes_do_not_overwrite() {
    let ctx = Context::default();
    crate::ui::style::install_fonts(&ctx, None);
    let mut app = Acrux::new(&ctx, Some("empty".into()));
    let form = super::super::actions::draft(&mut app, None);
    let mut page = Page { ctx, app, form };
    page.click("Theme", ThemeMode::Dark.label());
    page.click("Corners", CornerStyle::Sharp.label());
    assert_eq!(page.app.prefs.custom_themes.len(), 1);
    assert!(page.app.prefs.active_custom_theme.is_some());
    assert_eq!(page.app.prefs.look.corners, CornerStyle::Sharp);
    page.click("Theme", ThemeMode::Dark.label());
    assert_eq!(page.app.prefs.look.corners, CornerStyle::Theme);
    assert_eq!(page.app.prefs.custom_themes.len(), 1);
    page.click("Corners", CornerStyle::Crisp.label());
    assert_eq!(page.app.prefs.custom_themes.len(), 2);
    let first_id = page.app.prefs.custom_themes[0].id.clone();
    let second_id = page.app.prefs.custom_themes[1].id.clone();
    assert_ne!(first_id, second_id);
    assert_ne!(page.app.prefs.custom_themes[0].name, page.app.prefs.custom_themes[1].name);
}
