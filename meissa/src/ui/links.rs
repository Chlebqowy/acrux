//! The Links sheet (`crate::links`): this computer's pairing QR, the saved peers and Claude
//! Remote Control, in the style of the other overlays.

use acrux::orbit::claude_rc;
use acrux::orbit::remote::peers::PAIRING_WARNING;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Padding, Paragraph};

use crate::links::{Confirm, Field, Links, Page};
use crate::state::{AppState, truncate_ellipsis};
use crate::theme::Theme;

/// Width of the text next to the QR code.
const BESIDE: usize = 38;

struct Sheet<'a> {
    t: &'a Theme,
    width: usize,
    lines: Vec<Line<'static>>,
}

impl Sheet<'_> {
    fn text(&mut self, text: &str, color: Color) {
        let text = truncate_ellipsis(text, self.width);
        self.lines.push(Line::from(Span::styled(text, Style::default().fg(color))));
    }

    /// Word-wrapped text.
    fn wrap(&mut self, text: &str, color: Color) {
        let mut line = String::new();
        for word in text.split_whitespace() {
            if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > self.width {
                self.text(&std::mem::take(&mut line), color);
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        self.text(&line, color);
    }

    fn gap(&mut self) {
        self.lines.push(Line::from(""));
    }

    /// Key hints: `(key, what it does)`, wrapped onto as many rows as they need.
    fn keys(&mut self, keys: &[(&str, &str)]) {
        let mut spans: Vec<Span<'static>> = Vec::new();
        let mut used = 0;
        for (key, what) in keys {
            let w = key.chars().count() + what.chars().count() + 3;
            if used > 0 && used + 3 + w > self.width {
                self.lines.push(Line::from(std::mem::take(&mut spans)));
                used = 0;
            }
            if used > 0 {
                spans.push(Span::raw("   "));
                used += 3;
            }
            let key_style = Style::default().fg(self.t.text).bg(self.t.surface).add_modifier(Modifier::BOLD);
            spans.push(Span::styled(format!(" {key} "), key_style));
            spans.push(Span::styled(format!(" {what}"), Style::default().fg(self.t.text_secondary)));
            used += w;
        }
        self.lines.push(Line::from(spans));
    }
}

pub fn render(frame: &mut Frame, area: Rect, state: &AppState, links: &Links) {
    let themed = crate::theme::of(state);
    let t = &themed;
    // The code is compared first; the QR is only for the next device.
    let link = state.remote_link.as_deref().filter(|_| links.page == Page::Share && state.remote_pair_code.is_none());
    let qr = link.and_then(qr_lines);
    // A QR code is tall: it goes beside the text where the terminal is wide enough.
    let beside = qr.as_ref().is_some_and(|(side, rows)| {
        area.width as usize >= side + BESIDE + 3 + 6 && area.height as usize >= rows.len() + 9
    });
    let w = match &qr {
        Some((side, _)) if beside => (side + BESIDE + 3 + 6) as u16,
        _ => area.width.saturating_sub(4).clamp(40, 76),
    };
    let width = w.saturating_sub(6) as usize;
    let mut sheet = Sheet { t, width, lines: Vec::new() };

    let mut tabs = vec![Span::styled("Links  ", Style::default().fg(t.text).add_modifier(Modifier::BOLD))];
    for (page, name) in Page::ALL {
        let style = if page == links.page {
            Style::default().fg(t.text).bg(t.surface_active).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(t.text_muted)
        };
        tabs.push(Span::styled(format!(" {name} "), style));
    }
    sheet.lines.push(Line::from(tabs));
    sheet.text(&"─".repeat(width), t.border);

    let max_h = area.height.saturating_sub(2) as usize;
    match links.page {
        Page::Share if beside => {
            let mut text = Sheet { t, width: BESIDE, lines: Vec::new() };
            share(&mut text, state, links);
            let (_, rows) = qr.unwrap_or_default();
            side_by_side(&mut sheet, text.lines, rows);
        }
        Page::Share => {
            share(&mut sheet, state, links);
            if let Some((side, rows)) = qr {
                sheet.gap();
                // What the sheet still needs after it: gap, footer, border and padding.
                let free = max_h.saturating_sub(sheet.lines.len() + 4);
                if side <= width && rows.len() <= free {
                    let pad = " ".repeat((width - side) / 2);
                    sheet.lines.extend(rows.into_iter().map(|mut row| {
                        row.spans.insert(0, Span::raw(pad.clone()));
                        row
                    }));
                } else {
                    let need = format!("{}x{}", side + BESIDE + 9, rows.len() + 9);
                    sheet.wrap(&format!("Enlarge the terminal to {need} for the QR code, or press c."), t.text_muted);
                }
            }
        }
        Page::Peers => peers(&mut sheet, state, links, max_h),
        Page::RemoteControl => remote_control(&mut sheet, max_h),
    }
    if let Some((field, text)) = &links.edit {
        sheet.gap();
        input(&mut sheet, *field, text);
    }
    if !links.error.is_empty() {
        sheet.wrap(&links.error, t.danger);
    }
    sheet.gap();
    let close = if links.edit.is_some() { "Enter save  ·  Ctrl+V paste  ·  Esc cancel" } else { "Tab page  ·  Esc close" };
    sheet.text(close, t.text_muted);

    let h = (sheet.lines.len() as u16 + 4).min(area.height);
    let modal = Rect {
        x: area.x + area.width.saturating_sub(w) / 2,
        y: area.y + area.height.saturating_sub(h) / 2,
        width: w.min(area.width),
        height: h,
    };
    // A blank column either side, so a wide sheet never doubles a pane's divider.
    let margin = Rect { x: modal.x.saturating_sub(1), width: modal.width + 2, ..modal }.intersection(area);
    frame.render_widget(Clear, margin);
    frame.render_widget(Block::default().style(Style::default().bg(t.bg)), margin);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.accent))
        .padding(Padding::new(2, 2, 1, 1))
        .style(Style::default().bg(t.surface_raised).fg(t.text));
    let inner = block.inner(modal);
    frame.render_widget(block, modal);
    frame.render_widget(Paragraph::new(sheet.lines), inner);
}

fn input(sheet: &mut Sheet<'_>, field: Field, text: &str) {
    let shown = if field == Field::Token { "•".repeat(text.chars().count()) } else { text.to_owned() };
    // The end of a long link is what is being typed.
    let skip = shown.chars().count().saturating_sub(sheet.width.saturating_sub(3));
    sheet.text(field.label(), sheet.t.text_secondary);
    sheet.text(&format!("› {}▍", shown.chars().skip(skip).collect::<String>()), sheet.t.warning);
}

fn share(sheet: &mut Sheet<'_>, state: &AppState, links: &Links) {
    let t = sheet.t;
    match &state.remote_url {
        Some(url) => {
            let hidden = links.peers.iter().any(|p| p.builtin && p.hide_url);
            let url = if hidden { "address hidden" } else { url };
            let n = state.remote_clients;
            sheet.text(&format!("● Sharing  ·  {n} connected"), t.success);
            sheet.text(url, t.accent_strong);
        }
        None => sheet.text("○ Not sharing. Press s to get a pairing link.", t.text_muted),
    }
    let n = links.devices;
    sheet.text(&format!("{n} linked device{}", if n == 1 { "" } else { "s" }), t.text_secondary);
    sheet.wrap(PAIRING_WARNING, t.warning);
    sheet.gap();
    let sharing = if state.remote_url.is_some() { "stop sharing" } else { "start sharing" };
    if let Some(code) = &state.remote_pair_code {
        sheet.text(&format!("A device wants to pair. Code: {code}"), t.warning);
        sheet.text("Accept only if that device shows the same code.", t.text_secondary);
        sheet.keys(&[("a", "codes match"), ("x", "reject")]);
        sheet.gap();
    }
    sheet.keys(&[("s", sharing), ("c", "copy link"), ("h", "hide address"), ("f", "forget devices")]);
    if links.confirm == Some(Confirm::Forget) {
        sheet.text("Press f again to revoke every linked phone and computer.", t.danger);
    }
}

/// Text on the left, the QR rows on the right.
fn side_by_side(sheet: &mut Sheet<'_>, left: Vec<Line<'static>>, right: Vec<Line<'static>>) {
    let rows = left.len().max(right.len());
    let (mut left, mut right) = (left.into_iter(), right.into_iter());
    for _ in 0..rows {
        let mut line = left.next().unwrap_or_default();
        let pad = (BESIDE + 3).saturating_sub(line.width());
        line.spans.push(Span::raw(" ".repeat(pad)));
        line.spans.extend(right.next().unwrap_or_default().spans);
        sheet.lines.push(line);
    }
}

/// The link as a QR code, two modules per cell (`▀`), dark on white with a quiet zone: its
/// width in columns and its rows.
fn qr_lines(link: &str) -> Option<(usize, Vec<Line<'static>>)> {
    const QUIET: usize = 2;
    let code = qrcode::QrCode::with_error_correction_level(link.as_bytes(), qrcode::EcLevel::L).ok()?;
    let n = code.width();
    let side = n + QUIET * 2;
    // Just off pure black and white, so the theme's background gradients leave them alone.
    let colour = |x: usize, y: usize| {
        let module = |v: usize| v.checked_sub(QUIET).filter(|v| *v < n);
        match (module(x), module(y)) {
            (Some(x), Some(y)) if code[(x, y)] == qrcode::Color::Dark => Color::Rgb(1, 1, 1),
            _ => Color::Rgb(254, 254, 254),
        }
    };
    let row = |y: usize| {
        let cell = |x| Span::styled("▀", Style::default().fg(colour(x, y)).bg(colour(x, y + 1)));
        Line::from((0..side).map(cell).collect::<Vec<_>>())
    };
    Some((side, (0..side).step_by(2).map(row).collect()))
}

fn peers(sheet: &mut Sheet<'_>, state: &AppState, links: &Links, max_h: usize) {
    let t = sheet.t;
    let cap = max_h.saturating_sub(18).clamp(3, 8);
    let start = links.selected.saturating_sub(cap - 1);
    for (i, peer) in links.peers.iter().enumerate().skip(start).take(cap) {
        let selected = i == links.selected;
        let bg = if selected { t.surface_active } else { t.surface_raised };
        let driving = Links::is_driving(peer, state);
        let name = if peer.name.is_empty() { "Unnamed" } else { &peer.name };
        let url = if peer.hide_url { "address hidden" } else { &peer.url };
        let name = format!("{:<18}", truncate_ellipsis(name, 18));
        let url = format!("{:<w$}", truncate_ellipsis(url, sheet.width.saturating_sub(22)), w = sheet.width.saturating_sub(22));
        sheet.lines.push(Line::from(vec![
            Span::styled(if selected { "▌ " } else { "  " }, Style::default().fg(t.accent).bg(bg)),
            Span::styled(if driving { "● " } else { "  " }, Style::default().fg(t.success).bg(bg)),
            Span::styled(name, Style::default().fg(t.text).bg(bg).add_modifier(Modifier::BOLD)),
            Span::styled(url, Style::default().fg(t.text_muted).bg(bg)),
        ]));
    }
    sheet.gap();
    let demo = links.demo_code.as_ref().map(|code| ("Work PC", Some(code), false));
    let joining = links.joining.as_ref().map(|j| (j.name(), j.code.as_ref(), j.confirmed)).or(demo);
    if let Some((name, code, confirmed)) = joining {
        match code {
            Some(code) => {
                sheet.text(&format!("Pairing with {name}. Code: {code}"), t.warning);
                let next = if confirmed { "Waiting for the other computer to confirm." } else { "Check that the other computer shows the same code." };
                sheet.text(next, t.text_secondary);
            }
            None => sheet.text(&format!("Connecting to {name}…"), t.text_secondary),
        }
        sheet.gap();
        sheet.keys(&[("Enter", "confirm"), ("Esc", "cancel pairing")]);
        return;
    }
    if let Some(peer) = links.current() {
        let token = if peer.token.is_empty() { "none" } else { "saved" };
        let folder = if peer.default_workspace.is_empty() { "bridge default" } else { &peer.default_workspace };
        sheet.text(&format!("Token: {token}  ·  Folder: {folder}"), t.text_secondary);
        sheet.gap();
    }
    sheet.keys(&[
        ("Enter", "use"),
        ("d", "disconnect"),
        ("p", "pair / add"),
        ("n", "name"),
        ("u", "URL"),
        ("t", "token"),
        ("w", "folder"),
        ("h", "hide address"),
        ("Del", "remove"),
    ]);
    if links.confirm == Some(Confirm::Remove) {
        sheet.text("Press Del again to remove this peer.", t.danger);
    }
}

fn remote_control(sheet: &mut Sheet<'_>, max_h: usize) {
    let t = sheet.t;
    let rc = claude_rc::status();
    if rc.running {
        sheet.text("● claude remote-control is running", t.success);
    } else {
        sheet.text("○ claude remote-control is stopped", t.text_muted);
    }
    sheet.wrap("Lets you continue a Claude Code session from the Claude app or claude.ai/code. It stops when Meissa closes.", t.text_secondary);
    if !rc.url.is_empty() {
        sheet.text(&rc.url, t.accent_strong);
    }
    sheet.gap();
    let toggle = if rc.running { "stop" } else { "start" };
    sheet.keys(&[("s", toggle), ("o", "open session"), ("c", "copy URL"), ("p", "join a pasted link")]);
    let keep = max_h.saturating_sub(sheet.lines.len() + 8).min(8);
    let log: Vec<&str> = rc.log.lines().filter(|l| !l.trim().is_empty()).collect();
    if !log.is_empty() && keep > 0 {
        sheet.gap();
        for line in &log[log.len().saturating_sub(keep)..] {
            sheet.text(line, t.text_muted);
        }
    }
}
