//! Collapsible chat message sections (Thinking, Skills/Tools used, Files modified).
//!
//! Copied 1:1 from Orbit mobile (`agy-pocket/android-egui/src/chat_fold.rs`).
//! Shares one Orbit-styled pill toggle and per-message fold state across all collapsible blocks in
//! an assistant turn. File lists additionally support a partially collapsed mode
//! ([`FilesFoldMode::ChangedOnly`]) that keeps only written, edited, or changed files visible.
//! Manual taps persist per message in `egui::Context` temporary data, and automatically reset to
//! follow a new global default whenever the user changes the setting.

use egui::{Color32, Id, Rect, Sense, Stroke, Ui, pos2, vec2};
use serde::{Deserialize, Deserializer, Serialize, de};

use super::chat_files::FileTouch;
use super::fonts::{Family, TextStyle, Weight};
use super::fx::{self, Fx};
use super::icons::{Icon, paint_icon};
use super::paint::fade;
use super::style::Tokens;
use super::tool::{self, Category};
use crate::orbit::acp::ToolCallStatus;
use crate::orbit::state::ToolCallRecord;

const TEXT_XS: f32 = 12.0;

/// Collapse mode for a chat message's file list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum FilesFoldMode {
    /// Hide all file rows until tapped.
    Collapsed,
    /// Hide all file rows until tapped, then open with the changed-only filter.
    #[default]
    CollapsedChangedOnly,
    /// Partially collapsed: show only written, edited, or changed files, hiding read-only ones.
    ChangedOnly,
    /// Show every touched file, including read-only and referenced files.
    Expanded,
}

impl FilesFoldMode {
    /// Whether any file row is visible for a list with the given `summary`.
    pub fn shows_any(self, summary: &FilesSummary) -> bool {
        match self {
            Self::Collapsed | Self::CollapsedChangedOnly => false,
            Self::ChangedOnly => summary.modified > 0,
            Self::Expanded => summary.total > 0,
        }
    }

    pub fn is_open(self, default_mode: Self, summary: &FilesSummary) -> bool {
        self.shows_any(summary)
            || (self == Self::ChangedOnly && default_mode == Self::CollapsedChangedOnly)
    }

    /// Whether a specific touched file should be displayed in this mode.
    pub fn shows_file(self, file: &FileTouch) -> bool {
        match self {
            Self::Collapsed | Self::CollapsedChangedOnly => false,
            Self::ChangedOnly => file.is_changed(),
            Self::Expanded => true,
        }
    }

    /// Next mode when the user taps the main file-list pill.
    ///
    /// - If any files are currently visible, collapses completely.
    /// - A list set to open with the changed-only filter can open to an empty result.
    /// - Other lists open with their preferred filter when it has results, or show all files.
    pub fn toggle_main(self, default_mode: Self, summary: &FilesSummary) -> Self {
        if self.is_open(default_mode, summary) {
            Self::Collapsed
        } else if default_mode == Self::CollapsedChangedOnly
            || default_mode == Self::ChangedOnly && summary.modified > 0
        {
            Self::ChangedOnly
        } else {
            Self::Expanded
        }
    }

    /// Next mode when the user taps the `"Changed only"` filter pill.
    pub fn toggle_changed_only(self) -> Self {
        match self {
            Self::ChangedOnly => Self::Expanded,
            Self::Collapsed | Self::CollapsedChangedOnly | Self::Expanded => Self::ChangedOnly,
        }
    }
}

impl<'de> Deserialize<'de> for FilesFoldMode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct Visitor;

        impl<'de> de::Visitor<'de> for Visitor {
            type Value = FilesFoldMode;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a file fold mode or legacy boolean")
            }

            fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E> {
                Ok(if v { FilesFoldMode::Expanded } else { FilesFoldMode::Collapsed })
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                if v.eq_ignore_ascii_case("collapsed") {
                    Ok(FilesFoldMode::Collapsed)
                } else if v.eq_ignore_ascii_case("collapsed-changed-only") {
                    Ok(FilesFoldMode::CollapsedChangedOnly)
                } else if v.eq_ignore_ascii_case("changed-only") || v.eq_ignore_ascii_case("changed") {
                    Ok(FilesFoldMode::ChangedOnly)
                } else if v.eq_ignore_ascii_case("expanded") {
                    Ok(FilesFoldMode::Expanded)
                } else {
                    Err(E::unknown_variant(v, &["collapsed", "collapsed-changed-only", "changed-only", "expanded"]))
                }
            }
        }

        deserializer.deserialize_any(Visitor)
    }
}

/// Default expansion state for collapsible chat message sections, sourced from [`crate::ui::prefs::Prefs`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FoldDefaults {
    pub tools_expanded: bool,
    pub subagents: super::chat_subagents::SubagentVisibility,
    pub files_mode: FilesFoldMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FoldOverride<T> {
    default_when_set: T,
    value: T,
}

/// Returns the active fold value for `id` under `default_value`.
///
/// If the user has manually changed the section under the current `default_value`, that override
/// wins. If the global default changed since the manual override, the section follows the new
/// default.
pub fn fold_value<T: Copy + PartialEq + Send + Sync + 'static>(
    ctx: &egui::Context,
    id: Id,
    default_value: T,
) -> T {
    ctx.data(|d| d.get_temp::<FoldOverride<T>>(id))
        .filter(|ov| ov.default_when_set == default_value)
        .map_or(default_value, |ov| ov.value)
}

/// Records an explicit user override for `id` under the active `default_value`.
pub fn set_fold_value<T: Copy + PartialEq + Send + Sync + 'static>(
    ctx: &egui::Context,
    id: Id,
    default_value: T,
    value: T,
) {
    ctx.data_mut(|d| d.insert_temp(id, FoldOverride { default_when_set: default_value, value }));
}

/// Returns whether a boolean collapsible section identified by `id` is currently expanded.
pub fn is_open(ctx: &egui::Context, id: Id, default_open: bool) -> bool {
    fold_value(ctx, id, default_open)
}

/// Records an explicit user toggle for a boolean section `id` under `default_open`.
pub fn set_open(ctx: &egui::Context, id: Id, default_open: bool, open: bool) {
    set_fold_value(ctx, id, default_open, open);
}

/// Returns the active [`FilesFoldMode`] for a file list section identified by `id`.
pub fn files_fold_mode(ctx: &egui::Context, id: Id, default_mode: FilesFoldMode) -> FilesFoldMode {
    fold_value(ctx, id, default_mode)
}

/// Records an explicit user mode selection for a file list section `id` under `default_mode`.
pub fn set_files_fold_mode(ctx: &egui::Context, id: Id, default_mode: FilesFoldMode, mode: FilesFoldMode) {
    set_fold_value(ctx, id, default_mode, mode);
}

/// Compact colored inline tag rendered inside a [`FoldPill`] before the chevron (e.g. `+12`, `-4`,
/// `1 running`, `1 failed`).
#[derive(Debug, Clone, Copy)]
pub struct FoldBadge<'a> {
    pub text: &'a str,
    pub color: Color32,
}

/// Renders an Orbit section pill with optional trailing chevron (`Some(expanded)` makes it
/// interactive and collapsible; `None` renders a non-collapsible status pill).
#[allow(clippy::too_many_arguments)]
fn show_section_pill(
    ui: &mut Ui,
    id: Option<Id>,
    chevron: Option<bool>,
    icon: Icon,
    tone: Color32,
    label: &str,
    badges: &[FoldBadge<'_>],
    pulse: Option<(Color32, Fx)>,
) -> bool {
    let label_g = TextStyle::new(Family::Sans, Weight::W600, TEXT_XS).galley(ui, label, tone);
    let badge_galleys: Vec<_> = badges
        .iter()
        .filter(|b| !b.text.is_empty())
        .map(|b| (TextStyle::new(Family::Mono, Weight::W600, 11.0).galley(ui, b.text, b.color), b.color))
        .collect();

    let pulse_w = if pulse.is_some() { 12.0 } else { 0.0 };
    let badges_w: f32 = badge_galleys.iter().map(|(g, _)| 6.0 + g.size().x).sum();
    let chev_w = if chevron.is_some() { 5.0 + 13.0 } else { 0.0 };
    let natural_w = 12.0 + 13.0 + 5.0 + pulse_w + label_g.size().x + badges_w + chev_w + 12.0;
    let pill_w = natural_w.min(ui.available_width().max(48.0));

    let sense = if chevron.is_some() { Sense::click() } else { Sense::hover() };
    let (rect, mut resp) = ui.allocate_exact_size(vec2(pill_w, 28.0), sense);
    if let Some(id) = id {
        resp = ui.interact(rect, id, sense);
    }
    if let Some(expanded) = chevron {
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, expanded, label));
    } else {
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, label));
    }

    let fill = fade(tone, if chevron.is_some() && resp.hovered() { 0.18 } else { 0.10 });
    let border = fade(tone, 0.50);
    let p = ui.painter();
    let cy = rect.center().y;
    p.rect(rect, crate::ui::fx::surface_style(p).pill_radius(rect.height()), fill, Stroke::new(1.0, border), egui::StrokeKind::Inside);

    let mut x = rect.left() + 12.0;
    paint_icon(p, icon, pos2(x + 6.5, cy), 13.0, tone);
    x += 18.0;

    let chev_cx = rect.right() - 12.0 - 6.5;
    let content_right = if chevron.is_some() {
        (chev_cx - 6.5 - 5.0).max(x)
    } else {
        (rect.right() - 12.0).max(x)
    };
    let clip = Rect::from_min_max(pos2(x, rect.top()), pos2(content_right, rect.bottom()));
    let cp = p.with_clip_rect(p.clip_rect().intersect(clip));

    if let Some((dot_col, clock)) = pulse {
        fx::dot_pulse(&cp, pos2(x + 3.5, cy), dot_col, clock);
        x += 12.0;
    }
    cp.galley(pos2(x, cy - label_g.size().y / 2.0), label_g.clone(), tone);
    x += label_g.size().x;

    for (bg, color) in badge_galleys {
        x += 6.0;
        cp.galley(pos2(x, cy - bg.size().y / 2.0), bg.clone(), color);
        x += bg.size().x;
    }

    if let Some(expanded) = chevron {
        paint_icon(p, if expanded { Icon::ChevronDown } else { Icon::ChevronRight }, pos2(chev_cx, cy), 13.0, tone);
        resp.clicked()
    } else {
        false
    }
}

/// Renders an Orbit collapsible pill with an explicit `expanded` state and returns whether it was
/// clicked.
#[allow(clippy::too_many_arguments)]
pub fn show_fold_pill(
    ui: &mut Ui,
    expanded: bool,
    icon: Icon,
    tone: Color32,
    label: &str,
    badges: &[FoldBadge<'_>],
    pulse: Option<(Color32, Fx)>,
) -> bool {
    show_section_pill(ui, None, Some(expanded), icon, tone, label, badges, pulse)
}

/// [`show_fold_pill`] with a caller-owned click `id`, so the target stays put while the
/// transcript around it redraws.
pub fn show_fold_pill_at(ui: &mut Ui, id: Id, expanded: bool, icon: Icon, tone: Color32, label: &str) -> bool {
    show_section_pill(ui, Some(id), Some(expanded), icon, tone, label, &[], None)
}

/// Renders a non-collapsible Orbit status pill sharing [`show_fold_pill`]'s geometry (used when a
/// section has only always-visible active items and nothing collapsible).
#[allow(clippy::too_many_arguments)]
pub fn show_status_pill(
    ui: &mut Ui,
    icon: Icon,
    tone: Color32,
    label: &str,
    badges: &[FoldBadge<'_>],
    pulse: Option<(Color32, Fx)>,
) {
    show_section_pill(ui, None, None, icon, tone, label, badges, pulse);
}

/// Renders a compact Orbit filter toggle pill (same 28pt height and pill radius as [`FoldPill`]).
pub fn show_filter_pill(ui: &mut Ui, t: &Tokens, active: bool, tone: Color32, label: &str) -> bool {
    let fg = if active { tone } else { t.text2 };
    let label_g = TextStyle::new(Family::Sans, Weight::W600, TEXT_XS).galley(ui, label, fg);
    let icon_w = if active { 16.0 } else { 0.0 };
    let natural_w = 10.0 + icon_w + label_g.size().x + 10.0;
    let pill_w = natural_w.min(ui.available_width().max(48.0));

    let (rect, resp) = ui.allocate_exact_size(vec2(pill_w, 28.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, label));

    let (fill, border, text_col) = if active {
        (
            fade(tone, if resp.hovered() { 0.22 } else { 0.14 }),
            fade(tone, 0.55),
            tone,
        )
    } else {
        (
            if resp.hovered() { t.fx.surface_raised } else { t.fx.surface },
            t.fx.border_strong,
            if resp.hovered() { t.text } else { t.text2 },
        )
    };
    let text_g = if text_col == fg {
        label_g
    } else {
        TextStyle::new(Family::Sans, Weight::W600, TEXT_XS).galley(ui, label, text_col)
    };

    let p = ui.painter();
    let cy = rect.center().y;
    p.rect(rect, t.surface.pill_radius(rect.height()), fill, Stroke::new(1.0, border), egui::StrokeKind::Inside);

    let mut x = rect.left() + 10.0;
    let content_right = (rect.right() - 10.0).max(x);
    let clip = Rect::from_min_max(pos2(x, rect.top()), pos2(content_right, rect.bottom()));
    let cp = p.with_clip_rect(p.clip_rect().intersect(clip));

    if active {
        paint_icon(&cp, Icon::Check, pos2(x + 6.0, cy), 12.0, text_col);
        x += 16.0;
    }
    cp.galley(pos2(x, cy - text_g.size().y / 2.0), text_g, text_col);
    resp.clicked()
}

/// Shared Orbit collapsible pill toggle (`height = 28`, full pill radius, tinted fill & border,
/// leading icon, title, optional inline badges / live pulse dot, trailing chevron).
pub struct FoldPill<'a> {
    pub id_salt: &'a str,
    pub default_open: bool,
    pub icon: Icon,
    pub tone: Color32,
    pub label: &'a str,
    pub badges: &'a [FoldBadge<'a>],
    pub pulse: Option<(Color32, Fx)>,
}

impl<'a> FoldPill<'a> {
    /// Renders the pill toggle, handles clicks, and returns whether the section is now expanded.
    pub fn show(&self, ui: &mut Ui) -> bool {
        let id = ui.make_persistent_id(self.id_salt);
        let mut open = is_open(ui.ctx(), id, self.default_open);
        if show_fold_pill(ui, open, self.icon, self.tone, self.label, self.badges, self.pulse) {
            open = !open;
            set_open(ui.ctx(), id, self.default_open, open);
        }
        open
    }
}

/// Renders the file-list fold header: the main summary pill plus, when open on a mixed list
/// (both changed and unchanged files), a compact `"Changed only"` toggle pill to partially
/// collapse the list to modified files only.
///
/// Returns the active [`FilesFoldMode`] after handling clicks.
pub fn show_files_fold_header(
    ui: &mut Ui,
    t: &Tokens,
    summary: &FilesSummary,
    default_mode: FilesFoldMode,
) -> FilesFoldMode {
    let id = ui.make_persistent_id("files-open");
    let mut mode = files_fold_mode(ui.ctx(), id, default_mode);

    let added_tag = (summary.added > 0).then(|| format!("+{}", summary.added));
    let removed_tag = (summary.removed > 0).then(|| format!("-{}", summary.removed));
    let mut badges = Vec::with_capacity(2);
    if let Some(tag) = &added_tag {
        badges.push(FoldBadge { text: tag, color: t.success });
    }
    if let Some(tag) = &removed_tag {
        badges.push(FoldBadge { text: tag, color: t.danger });
    }
    let (icon, tone) = if summary.has_modifications() {
        (Icon::Pencil, tool::tone(Category::Edit, t).0)
    } else {
        (Icon::File, tool::tone(Category::Read, t).0)
    };

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        let open = mode.is_open(default_mode, summary);
        if show_fold_pill(ui, open, icon, tone, &summary.label, &badges, None) {
            mode = mode.toggle_main(default_mode, summary);
            set_files_fold_mode(ui.ctx(), id, default_mode, mode);
        }
        let can_filter = summary.has_mixed()
            || (default_mode == FilesFoldMode::CollapsedChangedOnly && summary.unchanged() > 0);
        if can_filter && mode.is_open(default_mode, summary) {
            let active = mode == FilesFoldMode::ChangedOnly;
            if show_filter_pill(ui, t, active, tone, "Changed only") {
                mode = mode.toggle_changed_only();
                set_files_fold_mode(ui.ctx(), id, default_mode, mode);
            }
        }
    });

    mode
}

/// Aggregated metadata for a message's tool/skill calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolsSummary {
    pub total: usize,
    pub running: usize,
    pub failed: usize,
    pub label: String,
}

pub fn summarize_tools(calls: &[&ToolCallRecord]) -> ToolsSummary {
    summarize_tool_iter(calls.iter().copied())
}

/// Summarizes a specific subset of `calls` by index (e.g. non-subagent tools only).
pub fn summarize_tool_indices(calls: &[&ToolCallRecord], indices: &[usize]) -> ToolsSummary {
    summarize_tool_iter(indices.iter().filter_map(|&i| calls.get(i).copied()))
}

fn summarize_tool_iter<'a>(iter: impl Iterator<Item = &'a ToolCallRecord>) -> ToolsSummary {
    let mut total = 0;
    let mut running = 0;
    let mut failed = 0;
    for tc in iter {
        total += 1;
        match tc.status {
            ToolCallStatus::InProgress | ToolCallStatus::Pending => running += 1,
            ToolCallStatus::Failed => failed += 1,
            ToolCallStatus::Completed => {}
        }
    }
    let label = if total == 1 { "1 tool used".into() } else { format!("{total} tools used") };
    ToolsSummary { total, running, failed, label }
}

/// Aggregated metadata for a message's touched/modified files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilesSummary {
    pub total: usize,
    pub modified: usize,
    pub added: u32,
    pub removed: u32,
    pub label: String,
}

impl FilesSummary {
    pub fn has_modifications(&self) -> bool {
        self.modified > 0
    }

    /// Whether the list contains both changed files and unchanged (read-only/referenced) files.
    pub fn has_mixed(&self) -> bool {
        self.modified > 0 && self.modified < self.total
    }

    pub fn unchanged(&self) -> usize {
        self.total.saturating_sub(self.modified)
    }
}

pub fn summarize_files(touched: &[FileTouch]) -> FilesSummary {
    let total = touched.len();
    let mut modified = 0;
    let mut added = 0u32;
    let mut removed = 0u32;
    for f in touched {
        if f.is_changed() {
            modified += 1;
        }
        added = added.saturating_add(f.added);
        removed = removed.saturating_add(f.removed);
    }
    let label = if modified == total {
        if total == 1 { "1 file modified".into() } else { format!("{total} files modified") }
    } else if modified > 0 {
        format!("{total} files ({modified} modified)")
    } else if total == 1 {
        "1 file".into()
    } else {
        format!("{total} files")
    };
    FilesSummary { total, modified, added, removed, label }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orbit::acp::ToolCallKind;
    use std::time::Instant;

    fn tool(status: ToolCallStatus) -> ToolCallRecord {
        ToolCallRecord {
            id: "t".into(),
            title: "Read".into(),
            kind: ToolCallKind::Read,
            status,
            raw_input: String::new(),
            raw_output: String::new(),
            diff_preview: None,
            locations: Vec::new(),
            parent_id: None,
            agent_text: None,
            started_at: Instant::now(),
            duration_ms: None,
            expanded: false,
        }
    }

    fn touch(action: &'static str, added: u32, removed: u32) -> FileTouch {
        FileTouch { path: "/p/a.rs".into(), name: "a.rs".into(), action, added, removed }
    }

    #[test]
    fn fold_override_tracks_and_resets_with_default() {
        let ctx = egui::Context::default();
        let id = Id::unique("section-test");

        assert!(!is_open(&ctx, id, false));
        assert!(is_open(&ctx, id, true));

        // User opens a collapsed-by-default section.
        set_open(&ctx, id, false, true);
        assert!(is_open(&ctx, id, false));

        // Changing global default to expanded resets the stale override cleanly.
        assert!(is_open(&ctx, id, true));

        // User collapses an expanded-by-default section.
        set_open(&ctx, id, true, false);
        assert!(!is_open(&ctx, id, true));

        // Switching global default back to collapsed follows the new default.
        assert!(!is_open(&ctx, id, false));
    }

    #[test]
    fn files_fold_mode_override_tracks_and_resets_with_default() {
        let ctx = egui::Context::default();
        let id = Id::unique("files-mode-test");

        assert_eq!(files_fold_mode(&ctx, id, FilesFoldMode::ChangedOnly), FilesFoldMode::ChangedOnly);

        set_files_fold_mode(&ctx, id, FilesFoldMode::ChangedOnly, FilesFoldMode::Expanded);
        assert_eq!(files_fold_mode(&ctx, id, FilesFoldMode::ChangedOnly), FilesFoldMode::Expanded);

        // Changing global default resets stale override.
        assert_eq!(files_fold_mode(&ctx, id, FilesFoldMode::Collapsed), FilesFoldMode::Collapsed);
    }

    #[test]
    fn files_fold_mode_transitions_and_filtering() {
        let edited = touch("Edited", 5, 2);
        let written = touch("Written", 10, 0);
        let changed = touch("Changed", 0, 0);
        let read = touch("Read", 0, 0);
        let link = touch("File", 0, 0);

        assert!(!FilesFoldMode::Collapsed.shows_file(&edited));
        assert!(FilesFoldMode::ChangedOnly.shows_file(&edited));
        assert!(FilesFoldMode::ChangedOnly.shows_file(&written));
        assert!(FilesFoldMode::ChangedOnly.shows_file(&changed));
        assert!(!FilesFoldMode::ChangedOnly.shows_file(&read));
        assert!(!FilesFoldMode::ChangedOnly.shows_file(&link));
        assert!(FilesFoldMode::Expanded.shows_file(&read));

        let mixed = summarize_files(&[read.clone(), edited.clone()]);
        assert!(mixed.has_mixed());
        assert_eq!(mixed.unchanged(), 1);
        assert_eq!(FilesFoldMode::Collapsed.toggle_main(FilesFoldMode::ChangedOnly, &mixed), FilesFoldMode::ChangedOnly);
        assert_eq!(FilesFoldMode::Collapsed.toggle_main(FilesFoldMode::Collapsed, &mixed), FilesFoldMode::Expanded);
        assert_eq!(FilesFoldMode::ChangedOnly.toggle_main(FilesFoldMode::ChangedOnly, &mixed), FilesFoldMode::Collapsed);
        assert_eq!(FilesFoldMode::Expanded.toggle_main(FilesFoldMode::Expanded, &mixed), FilesFoldMode::Collapsed);
        assert_eq!(FilesFoldMode::ChangedOnly.toggle_changed_only(), FilesFoldMode::Expanded);
        assert_eq!(FilesFoldMode::Expanded.toggle_changed_only(), FilesFoldMode::ChangedOnly);

        // Read-only list under ChangedOnly shows nothing initially, then toggles straight to Expanded.
        let read_only = summarize_files(&[read]);
        assert!(!read_only.has_mixed());
        assert!(!FilesFoldMode::ChangedOnly.shows_any(&read_only));
        assert_eq!(FilesFoldMode::ChangedOnly.toggle_main(FilesFoldMode::ChangedOnly, &read_only), FilesFoldMode::Expanded);
        assert_eq!(FilesFoldMode::Collapsed.toggle_main(FilesFoldMode::ChangedOnly, &read_only), FilesFoldMode::Expanded);
        let default = FilesFoldMode::default();
        assert_eq!(default, FilesFoldMode::CollapsedChangedOnly);
        assert_eq!(default.toggle_main(default, &mixed), FilesFoldMode::ChangedOnly);
        assert_eq!(default.toggle_main(default, &read_only), FilesFoldMode::ChangedOnly);
        assert!(FilesFoldMode::ChangedOnly.is_open(default, &read_only));
        assert_eq!(FilesFoldMode::ChangedOnly.toggle_main(default, &read_only), FilesFoldMode::Collapsed);
    }

    #[test]
    fn files_fold_mode_deserializes_strings_and_legacy_booleans() {
        assert_eq!(serde_json::from_str::<FilesFoldMode>("\"collapsed\"").unwrap(), FilesFoldMode::Collapsed);
        assert_eq!(serde_json::from_str::<FilesFoldMode>("\"changed-only\"").unwrap(), FilesFoldMode::ChangedOnly);
        assert_eq!(serde_json::from_str::<FilesFoldMode>("\"changed\"").unwrap(), FilesFoldMode::ChangedOnly);
        assert_eq!(serde_json::from_str::<FilesFoldMode>("\"expanded\"").unwrap(), FilesFoldMode::Expanded);
        assert_eq!(serde_json::from_str::<FilesFoldMode>("false").unwrap(), FilesFoldMode::Collapsed);
        assert_eq!(serde_json::from_str::<FilesFoldMode>("true").unwrap(), FilesFoldMode::Expanded);
    }

    #[test]
    fn tools_summary_counts_statuses_and_pluralises() {
        let t1 = tool(ToolCallStatus::Completed);
        let one = summarize_tools(&[&t1]);
        assert_eq!((one.total, one.running, one.failed, one.label.as_str()), (1, 0, 0, "1 tool used"));

        let t2 = tool(ToolCallStatus::InProgress);
        let t3 = tool(ToolCallStatus::Pending);
        let t4 = tool(ToolCallStatus::Failed);
        let mixed = summarize_tools(&[&t1, &t2, &t3, &t4]);
        assert_eq!((mixed.total, mixed.running, mixed.failed, mixed.label.as_str()), (4, 2, 1, "4 tools used"));
    }

    #[test]
    fn files_summary_distinguishes_modified_mixed_and_read_only() {
        let single_mod = summarize_files(&[touch("Edited", 10, 3)]);
        assert!(single_mod.has_modifications());
        assert!(!single_mod.has_mixed());
        assert_eq!((single_mod.label.as_str(), single_mod.added, single_mod.removed), ("1 file modified", 10, 3));

        let all_mod = summarize_files(&[touch("Written", 20, 0), touch("Changed", 0, 0)]);
        assert!(!all_mod.has_mixed());
        assert_eq!((all_mod.label.as_str(), all_mod.modified, all_mod.added), ("2 files modified", 2, 20));

        let mixed = summarize_files(&[touch("Read", 0, 0), touch("Edited", 5, 2), touch("File", 0, 0)]);
        assert!(mixed.has_modifications());
        assert!(mixed.has_mixed());
        assert_eq!(mixed.unchanged(), 2);
        assert_eq!((mixed.label.as_str(), mixed.total, mixed.modified, mixed.added, mixed.removed), ("3 files (1 modified)", 3, 1, 5, 2));

        let read_only = summarize_files(&[touch("Read", 0, 0)]);
        assert!(!read_only.has_modifications());
        assert!(!read_only.has_mixed());
        assert_eq!(read_only.label, "1 file");
    }
}
