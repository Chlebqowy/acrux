//! Markdown and fenced code for the conversation, copied from Orbit mobile
//! (`agy-pocket/android-egui/src/markdown.rs`) onto Acrux's tokens and egui's own label
//! selection. Raw HTML and local file links are shown as text; only a click on an HTTP(S) link
//! opens a browser. Images on the agent's computer are shown (`ui::images`); images on the web
//! become links.

use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::{Arc, OnceLock};

use egui::text::{LayoutJob, TextFormat};
use egui::text_selection::LabelSelectionState;
use egui::{Color32, CornerRadius, Sense, Shape, Stroke, Ui, pos2, vec2};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use syntect::{easy::HighlightLines, highlighting::ThemeSet, parsing::SyntaxSet, util::LinesWithEndings};

use super::tip::Tip;
use super::style::{self, S2, S3, Tokens};
use super::tool::{self, Category};
use super::typography::{BODY, BODY_HEADING, BODY_STRONG, CODE, CODE_INLINE, COMMAND, CONTROL, Ink, TITLE};

pub enum Block {
    Text { job: LayoutJob, links: Vec<Link>, top_gap: f32, quote: bool },
    Code { language: String, raw: String, job: LayoutJob },
    Image { alt: String, src: String },
    Rule,
}

pub struct Link {
    chars: Range<usize>,
    url: String,
}

struct Document<'a> {
    t: &'a Tokens,
    blocks: Vec<Block>,
    job: LayoutJob,
    links: Vec<Link>,
    link: Option<(usize, String)>,
    lists: Vec<Option<u64>>,
    quote_depth: usize,
    heading_level: Option<u8>,
    bold: usize,
    italic: usize,
    strike: usize,
}

impl<'a> Document<'a> {
    fn new(t: &'a Tokens) -> Self {
        Self {
            t,
            blocks: Vec::new(),
            job: LayoutJob::default(),
            links: Vec::new(),
            link: None,
            lists: Vec::new(),
            quote_depth: 0,
            heading_level: None,
            bold: 0,
            italic: 0,
            strike: 0,
        }
    }

    fn flush(&mut self) {
        if !self.job.text.is_empty() {
            let top_gap = match self.heading_level {
                Some(1..=3) => 8.0,
                Some(_) => 4.0,
                None => 0.0,
            };
            self.blocks.push(Block::Text {
                job: std::mem::take(&mut self.job),
                links: std::mem::take(&mut self.links),
                top_gap,
                quote: self.quote_depth > 0,
            });
        }
    }

    /// A picture of its own, or its description where one can't go (a link, a table, inline data).
    fn image(&mut self, src: String, alt: String, in_table: bool) {
        if web_link(&src) && self.link.is_none() {
            let start = self.job.text.chars().count();
            self.link = Some((start, src));
            self.text(if alt.is_empty() { "image" } else { &alt }, false);
            if let Some((start, url)) = self.link.take() {
                self.links.push(Link { chars: start..self.job.text.chars().count(), url });
            }
        } else if src.is_empty() || src.starts_with("data:") || web_link(&src) || self.link.is_some() || in_table {
            self.text(&alt, false);
        } else {
            self.flush();
            self.blocks.push(Block::Image { alt, src });
        }
    }

    fn marker(&mut self, text: &str) {
        self.job.append(text, 0.0, BODY_STRONG.format(self.t.ramp_ink[1]));
    }

    fn text(&mut self, text: &str, code: bool) {
        let role = match self.heading_level {
            Some(1..=3) => BODY_HEADING.line_height(1.35),
            Some(_) => TITLE.line_height(1.4),
            None if code => CODE_INLINE,
            None if self.bold > 0 => BODY_STRONG,
            None => BODY,
        };
        let t = self.t;
        let colour = if self.link.is_some() {
            t.ink(Ink::AccentStrong)
        } else if code {
            t.text
        } else if self.quote_depth > 0 {
            t.ink(Ink::Secondary)
        } else if self.bold > 0 && self.heading_level.is_none() {
            t.ink(Ink::AccentStrong)
        } else {
            t.text
        };

        let mut fmt = role.format(colour);
        if code {
            fmt.background = style::alpha(t.fx.tone_search, 0.14);
        }
        fmt.italics = self.italic > 0;
        if self.link.is_some() {
            fmt.underline = Stroke::new(1.0, colour);
        }
        if self.strike > 0 {
            fmt.strikethrough = Stroke::new(1.0, colour);
        }
        self.job.append(text, 0.0, fmt);
    }
}

pub fn parse(source: &str, highlight: bool, t: &Tokens) -> Vec<Block> {
    let mut doc = Document::new(t);
    let mut code: Option<(String, String)> = None;
    let mut image: Option<(String, String)> = None;
    let mut in_table = false;
    let options = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_TABLES;
    for event in Parser::new_ext(source, options) {
        if let Some((_, raw)) = &mut code {
            match event {
                Event::End(TagEnd::CodeBlock) => {
                    if let Some((language, raw)) = code.take() {
                        let job = code_job(&language, &raw, highlight, t);
                        doc.blocks.push(Block::Code { language, raw, job });
                    }
                }
                Event::Text(text) => raw.push_str(&text),
                _ => {}
            }
            continue;
        }
        if let Some((_, alt)) = &mut image {
            match event {
                Event::End(TagEnd::Image) => {
                    if let Some((src, alt)) = image.take() {
                        doc.image(src, alt, in_table);
                    }
                }
                Event::Text(text) | Event::Code(text) => alt.push_str(&text),
                Event::SoftBreak | Event::HardBreak => alt.push(' '),
                _ => {}
            }
            continue;
        }
        match event {
            Event::Start(Tag::Image { dest_url, .. }) => image = Some((dest_url.into_string(), String::new())),
            Event::Start(Tag::Table(_)) => in_table = true,
            Event::End(TagEnd::Table) => in_table = false,
            Event::Start(Tag::Heading { level, .. }) => {
                doc.flush();
                doc.heading_level = Some(level as u8);
            }
            Event::End(TagEnd::Heading(_)) => {
                doc.flush();
                doc.heading_level = None;
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                doc.flush();
                let language = match kind {
                    CodeBlockKind::Fenced(info) => info.split_whitespace().next().unwrap_or_default().to_ascii_lowercase(),
                    CodeBlockKind::Indented => String::new(),
                };
                code = Some((language, String::new()));
            }
            Event::Start(Tag::List(start)) => {
                doc.flush();
                doc.lists.push(start);
            }
            Event::End(TagEnd::List(_)) => {
                doc.flush();
                doc.lists.pop();
            }
            Event::Start(Tag::Item) => {
                doc.flush();
                let mut prefix = "  ".repeat(doc.lists.len().saturating_sub(1).min(6));
                if let Some(Some(number)) = doc.lists.last_mut() {
                    prefix.push_str(&format!("{number}. "));
                    *number = number.saturating_add(1);
                } else {
                    prefix.push_str("• ");
                }
                doc.marker(&prefix);
            }
            Event::Start(Tag::BlockQuote(_)) => {
                doc.flush();
                doc.quote_depth += 1;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                doc.flush();
                doc.quote_depth -= 1;
            }
            Event::End(TagEnd::Paragraph | TagEnd::Item | TagEnd::TableHead | TagEnd::TableRow | TagEnd::HtmlBlock) => doc.flush(),
            Event::Start(Tag::TableCell) if !doc.job.text.is_empty() => doc.text("   │   ", false),
            Event::Start(Tag::Strong) => doc.bold += 1,
            Event::End(TagEnd::Strong) => doc.bold -= 1,
            Event::Start(Tag::Emphasis) => doc.italic += 1,
            Event::End(TagEnd::Emphasis) => doc.italic -= 1,
            Event::Start(Tag::Strikethrough) => doc.strike += 1,
            Event::End(TagEnd::Strikethrough) => doc.strike -= 1,
            Event::Start(Tag::Link { dest_url, .. }) if web_link(&dest_url) => {
                doc.link = Some((doc.job.text.chars().count(), dest_url.into_string()));
            }
            Event::End(TagEnd::Link) => {
                if let Some((start, url)) = doc.link.take() {
                    doc.links.push(Link { chars: start..doc.job.text.chars().count(), url });
                }
            }
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => doc.text(&text, false),
            Event::Code(text) => doc.text(&text, true),
            Event::SoftBreak => doc.text(" ", false),
            Event::HardBreak => doc.text("\n", false),
            Event::TaskListMarker(done) => doc.marker(if done { "[x] " } else { "[ ] " }),
            Event::Rule => {
                doc.flush();
                doc.blocks.push(Block::Rule);
            }
            _ => {}
        }
    }
    doc.flush();
    doc.blocks
}

/// The path of the last image [`show`] draws for `source`.
pub fn last_image(source: &str) -> Option<String> {
    if !source.contains("![") {
        return None;
    }
    let (mut found, mut inside) = (None, 0);
    for event in Parser::new_ext(source, Options::ENABLE_TABLES) {
        match event {
            Event::Start(Tag::Table(_) | Tag::Link { .. }) => inside += 1,
            Event::End(TagEnd::Table | TagEnd::Link) => inside -= 1,
            Event::Start(Tag::Image { dest_url, .. }) if inside == 0 && !web_link(&dest_url) && !dest_url.starts_with("data:") => {
                found = Some(dest_url.into_string());
            }
            _ => {}
        }
    }
    found
}

fn web_link(url: &str) -> bool {
    url.split_once("://")
        .is_some_and(|(scheme, rest)| (scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http")) && !rest.is_empty())
}

fn code_job(language: &str, raw: &str, highlight: bool, t: &Tokens) -> LayoutJob {
    let base = CODE.line_height(1.6).format(t.text);
    let plain = || LayoutJob::single_section(raw.to_owned(), base.clone());
    if !highlight || language.is_empty() || raw.len() > 64 * 1024 || raw.lines().any(|line| line.len() > 2048) {
        return plain();
    }
    static SYNTAXES: OnceLock<SyntaxSet> = OnceLock::new();
    static THEMES: OnceLock<ThemeSet> = OnceLock::new();
    let syntaxes = SYNTAXES.get_or_init(SyntaxSet::load_defaults_newlines);
    let token = match language {
        "ps1" | "pwsh" => "PowerShell",
        "sh" | "bash" | "zsh" => "Shell-Unix-Generic",
        "ts" | "tsx" => "js",
        other => other,
    };
    let Some(syntax) = syntaxes.find_syntax_by_token(token) else { return plain() };
    let theme_name = if t.dark { "base16-ocean.dark" } else { "InspiredGitHub" };
    let Some(theme) = THEMES.get_or_init(ThemeSet::load_defaults).themes.get(theme_name) else { return plain() };
    let mut highlighter = HighlightLines::new(syntax, theme);
    let mut job = LayoutJob::default();
    for line in LinesWithEndings::from(raw) {
        let Ok(parts) = highlighter.highlight_line(line, syntaxes) else { return plain() };
        for (style, text) in parts {
            let c = style.foreground;
            job.append(text, 0.0, TextFormat { color: Color32::from_rgb(c.r, c.g, c.b), ..base.clone() });
        }
    }
    job
}

/// The blocks of one message, parsed again only when its text, highlighting or colours change
/// (highlighting is too slow for every frame). Returns `(doc_hash, blocks)`.
fn cached(ui: &Ui, source: &str, highlight: bool, t: &Tokens) -> (u64, Arc<Vec<Block>>) {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (source, highlight, t.dark, t.text, t.text2, t.accent_strong, t.ramp_ink, t.fx.tone_search).hash(&mut hasher);
    let (id, hash) = (ui.scope_id().with("markdown"), hasher.finish());
    if let Some((old, blocks)) = ui.data(|d| d.get_temp::<(u64, Arc<Vec<Block>>)>(id))
        && old == hash
    {
        return (hash, blocks);
    }
    let blocks = Arc::new(parse(source, highlight, t));
    ui.data_mut(|d| d.insert_temp(id, (hash, blocks.clone())));
    (hash, blocks)
}

/// A selectable, wrapped text job; clicking one of its `links` opens it.
/// Caches the shaped `Arc<Galley>` per `(doc_hash, block_idx, wrap_width, font generation)` so static messages
/// don't clone `LayoutJob` and re-shape text every frame.
fn text(ui: &mut Ui, job: &LayoutJob, links: &[Link], t: &Tokens, doc_hash: u64) {
    let wrap_w = ui.available_width().max(1.0);
    let cache_id = ui.scope_id().with("md-galley");
    let cache_key = (doc_hash, (wrap_w * 2.0).round() as i32, super::fonts::generation());
    let galley = if let Some((key, cached_galley)) = ui.data(|d| d.get_temp::<((u64, i32, u64), Arc<egui::Galley>)>(cache_id))
        && key == cache_key
    {
        cached_galley
    } else {
        let mut sized = job.clone();
        sized.wrap.max_width = wrap_w;
        let g = ui.fonts_mut(|f| f.layout_job(sized));
        ui.data_mut(|d| d.insert_temp(cache_id, (cache_key, g.clone())));
        g
    };
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::click_and_drag());
    let pos = rect.min;
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &job.text));
    if !ui.is_rect_visible(rect) {
        return;
    }
    let link = response.hover_pos().and_then(|pointer| {
        let index = galley.cursor_from_pos(pointer - pos).index.0;
        links.iter().find(|link| link.chars.contains(&index))
    });
    LabelSelectionState::label_text_selection(ui, &response, pos, galley, t.text, Stroke::NONE);
    let link = link.or_else(|| (links.len() == 1 && response.has_focus()).then(|| &links[0]));
    if let Some(link) = link {
        if response.clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(&link.url));
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand).tip(&link.url);
    }
}

/// Draw one message. `highlight` colours fenced code (off while it still streams).
pub fn show(ui: &mut Ui, source: &str, highlight: bool, t: &Tokens) {
    show_avoiding(ui, source, highlight, t, &[]);
}

/// Draw one message, narrowing individual blocks that overlap `guide_cards` vertically so text
/// wraps beside floating mode guides while blocks below them expand back to full width.
pub fn show_avoiding(ui: &mut Ui, source: &str, highlight: bool, t: &Tokens, guide_cards: &[egui::Rect]) {
    let (doc_hash, blocks) = cached(ui, source, highlight, t);
    ui.spacing_mut().item_spacing.y = S2;
    for (index, block) in blocks.iter().enumerate() {
        ui.push_id(index, |ui| match block {
            Block::Text { job, links, top_gap, quote } => {
                if *top_gap > 0.0 && index > 0 {
                    ui.add_space(*top_gap);
                }
                super::stream::avoid_guide(ui, guide_cards, |ui| {
                    if *quote {
                        let slot = ui.painter().add(Shape::Noop);
                        let inner = egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 0, top: 2, bottom: 2 }).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            text(ui, job, links, t, doc_hash);
                        });
                        let r = inner.response.rect;
                        let bar = egui::Rect::from_min_max(r.min, pos2(r.left() + 2.0, r.bottom()));
                        ui.painter().set(slot, Shape::rect_filled(bar, CornerRadius::same(1), t.border_strong));
                    } else {
                        text(ui, job, links, t, doc_hash);
                    }
                });
            }
            Block::Code { language, raw, job } => {
                super::stream::avoid_guide(ui, guide_cards, |ui| show_code_block(ui, language, raw, job, t, doc_hash));
            }
            Block::Image { alt, src } => {
                super::stream::avoid_guide(ui, guide_cards, |ui| super::images::show(ui, t, alt, src));
            }
            Block::Rule => {
                super::stream::avoid_guide(ui, guide_cards, |ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
                    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, t.border));
                });
            }
        });
    }
}

/// `.md-code-block`: `--code-bg`, 1px `--border`, radius 14, `--shadow-card`, header with 3 window
/// dots + lowercase `--tone-edit` language + right-aligned Copy button, 12px mono body.
fn show_code_block(ui: &mut Ui, language: &str, raw: &str, job: &LayoutJob, t: &Tokens, doc_hash: u64) {
    let slot = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new().inner_margin(egui::Margin::same(1)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

        // .md-code-header: padding 4px 8px 4px 58px, --surface bg, bottom --border
        let header_h = 30.0;
        let (hrect, _) = ui.allocate_exact_size(vec2(ui.available_width(), header_h), Sense::hover());
        let p = ui.painter();
        let inner_r = (t.surface.card_radius as u8).saturating_sub(1);
        p.rect_filled(hrect, CornerRadius { nw: inner_r, ne: inner_r, sw: 0, se: 0 }, t.fx.surface);
        p.hline(hrect.x_range(), hrect.bottom() - 0.5, Stroke::new(1.0, t.border));

        // Window dots (8px circles, 13px step, left 12px)
        let dot_y = hrect.center().y;
        for (i, c) in style::WINDOW_DOTS.into_iter().enumerate() {
            p.circle_filled(pos2(hrect.left() + 16.0 + i as f32 * 13.0, dot_y), 4.0, c);
        }

        // .md-code-lang: mono 11px 700, --tone-edit, lowercase, starting at left + 58px
        let lang = if language.is_empty() { "text" } else { language };
        let tone = tool::tone(Category::Edit, t).0;
        let lang_g = COMMAND.galley(ui, lang, tone);
        p.galley(pos2(hrect.left() + 58.0, dot_y - lang_g.size().y / 2.0), lang_g, tone);

        // Copy button on the right
        let copy_id = ui.make_persistent_id("copied");
        let now = ui.input(|i| i.time);
        let copied = ui.ctx().data(|d| d.get_temp::<f64>(copy_id)).is_some_and(|until| now < until);
        let copy_label = if copied { "Copied" } else { "Copy" };
        let copy_col = t.ink(if copied { Ink::Success } else { Ink::Secondary });
        let copy_g = CONTROL.galley(ui, copy_label, copy_col);
        let btn_w = copy_g.size().x + 16.0;
        let btn_h = 22.0;
        let btn_rect = egui::Rect::from_min_size(pos2(hrect.right() - 8.0 - btn_w, dot_y - btn_h / 2.0), vec2(btn_w, btn_h));
        let copy_resp = ui.interact(btn_rect, copy_id.with("btn"), Sense::click());
        let bg = if copy_resp.hovered() || copy_resp.is_pointer_button_down_on() {
            t.fx.surface_hover
        } else {
            t.fx.surface_raised
        };
        p.rect(btn_rect, t.surface.ctrl_radius * 0.75, bg, Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
        p.galley(btn_rect.center() - copy_g.size() / 2.0, copy_g, copy_col);
        if copy_resp.clicked() {
            ui.ctx().copy_text(raw.to_owned());
            ui.ctx().data_mut(|d| d.insert_temp(copy_id, now + 1.8));
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(1800));
        }
        copy_resp.on_hover_cursor(egui::CursorIcon::PointingHand);

        // .md-pre: padding 12px, mono
        egui::Frame::new().inner_margin(egui::Margin::same(S3 as i8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            text(ui, job, &[], t, doc_hash);
        });
    });

    let rect = inner.response.rect;
    let radius = CornerRadius::same(t.surface.card_radius as u8);
    let shadow_color = if t.fx.fx.black_hole {
        Color32::from_rgba_unmultiplied(0, 0, 0, 184)
    } else if t.dark {
        Color32::from_rgba_unmultiplied(0, 0, 0, 71)
    } else {
        Color32::from_rgba_unmultiplied(40, 50, 110, 26)
    };
    let shadow = egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: shadow_color };
    let shapes = vec![
        shadow.as_shape(rect, radius).into(),
        Shape::rect_filled(rect, radius, t.code),
        Shape::rect_stroke(rect, radius, Stroke::new(1.0, t.border), egui::StrokeKind::Inside),
    ];
    // The header is already painted over `slot`.
    ui.painter().set(slot, Shape::Vec(shapes));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orbit::config::ThemeMode;
    use crate::orbit::theme::Theme;

    fn tokens() -> Tokens {
        Tokens::build(&Theme::load(ThemeMode::Dark), None, 0.0, 1.0)
    }

    #[test]
    fn fenced_rust_keeps_copy_text_and_adds_syntax_colours() {
        let blocks = parse("```rust\nfn main() { let count = 3; }\n```", true, &tokens());
        let [Block::Code { raw, job, .. }] = blocks.as_slice() else { panic!("expected one code block") };
        assert_eq!(raw, "fn main() { let count = 3; }\n");
        assert_eq!(job.text, *raw);
        assert!(job.sections.windows(2).any(|pair| pair[0].format.color != pair[1].format.color));
    }

    #[test]
    fn local_images_are_blocks_and_web_images_are_links() {
        let t = tokens();
        let blocks = parse("Before ![a *b*](</tmp/a b.png>) after\n\n![web](https://e.com/x.png) ![](data:image/png;base64,AA)", false, &t);
        let [Block::Text { .. }, Block::Image { alt, src }, Block::Text { .. }, Block::Text { job, links, .. }] = blocks.as_slice() else {
            panic!("expected text, image, text, link")
        };
        assert_eq!((alt.as_str(), src.as_str()), ("a b", "/tmp/a b.png"));
        assert_eq!(job.text, "web ");
        assert_eq!(links[0].url, "https://e.com/x.png");
        // Where a picture can't go, its description stays.
        for source in ["[![badge](x.png)](https://e.com)", "| a |\n|---|\n| ![badge](x.png) |"] {
            assert!(parse(source, false, &t).iter().any(|b| matches!(b, Block::Text { job, .. } if job.text == "badge")), "{source}");
        }
        assert_eq!(last_image("![a](/a.png)\n\n![b](b.png) end").as_deref(), Some("b.png"));
        assert_eq!(last_image("none"), None);
    }

    #[test]
    fn headings_and_bold_follow_the_theme() {
        let t = tokens();
        let blocks = parse("### Heading\n\nNormal **bold** `code`", true, &t);
        assert_eq!(blocks.len(), 2);
        let Block::Text { job, .. } = &blocks[1] else { panic!("expected paragraph") };
        assert_eq!(job.sections[0].format.color, t.text);
        assert_eq!(job.sections[1].format.color, t.ink(Ink::AccentStrong));
    }

    #[test]
    fn links_quotes_lists_and_rules_parse_like_mobile() {
        let t = tokens();
        let src = "> Quoted\n\n- [Docs](https://example.com) and [file](file:///etc/hosts)\n\n---";
        let blocks = parse(src, false, &t);
        assert_eq!(blocks.len(), 3);
        assert!(matches!(&blocks[0], Block::Text { quote: true, .. }));
        let Block::Text { job, links, quote: false, .. } = &blocks[1] else { panic!("expected list item") };
        assert!(job.text.starts_with("• "));
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].url, "https://example.com");
        assert!(matches!(&blocks[2], Block::Rule));
    }
}
