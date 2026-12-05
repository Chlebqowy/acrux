//! Orbit Deck's Settings & Defaults sheet keys (agytui `handle_settings_key` and
//! `adjust_setting_step`), editing the view's config; `App::commit` sends the change on.

use acrux::orbit::backend::BackendKind;
use acrux::orbit::state::AppState;
use crossterm::event::{KeyCode, KeyEvent};

/// Rows of the sheet (`ui::overlays::render_settings_modal`).
pub const ROWS: usize = 15;

fn parse_token_cap(s: &str) -> Option<u64> {
    let t = s.trim().to_ascii_lowercase();
    if let Some(m) = t.strip_suffix('m') {
        return m.parse::<f64>().ok().map(|v| (v * 1_000_000.0).round() as u64);
    }
    if let Some(k) = t.strip_suffix('k') {
        return k.parse::<f64>().ok().map(|v| (v * 1_000.0).round() as u64);
    }
    t.parse::<u64>().ok()
}

pub fn key(key: KeyEvent, state: &mut AppState) {
    
    if state.settings_editing {
        match key.code {
            KeyCode::Esc => {
                state.settings_editing = false;
            }
            KeyCode::Backspace => {
                state.settings_edit_buf.pop();
            }
            KeyCode::Char(c) => {
                state.settings_edit_buf.push(c);
            }
            KeyCode::Enter => {
                let val = state.settings_edit_buf.trim().to_string();
                state.settings_editing = false;
                if !val.is_empty() {
                    match state.settings_idx {
                        2 => state.config.set_default_model(BackendKind::Agy, val),
                        3 => state.config.set_default_model(BackendKind::Claude, val),
                        4 => state.config.set_default_model(BackendKind::Codex, val),
                        5 => state.config.set_default_model(BackendKind::Local, val),
                        8 => {
                            if let Some(n) = parse_token_cap(&val) {
                                state.config.agy_5h_cap = n.max(100_000);
                                state.limits.agy.cap_5h = state.config.agy_5h_cap;
                                state.config.save();
                            }
                        }
                        9 => {
                            if let Some(n) = parse_token_cap(&val) {
                                state.config.agy_7d_cap = n.max(100_000);
                                state.limits.agy.cap_7d = state.config.agy_7d_cap;
                                state.config.save();
                            }
                        }
                        10 => {
                            if let Some(n) = parse_token_cap(&val) {
                                state.config.claude_5h_cap = n.max(100_000);
                                state.limits.claude.cap_5h = state.config.claude_5h_cap;
                                state.config.save();
                            }
                        }
                        11 => {
                            if let Some(n) = parse_token_cap(&val) {
                                state.config.claude_7d_cap = n.max(100_000);
                                state.limits.claude.cap_7d = state.config.claude_7d_cap;
                                state.config.save();
                            }
                        }
                        12 => {
                            state.config.ollama_url = val;
                            state.config.save();
                        }
                        _ => {}
                    }
                    state.set_toast("Saved to config.toml");
                }
            }
            _ => {}
        }
        return;
    }

    match key.code {
        KeyCode::Esc => state.show_settings = false,
        KeyCode::Up | KeyCode::Char('k') => {
            state.settings_idx = state.settings_idx.saturating_sub(1);
        }
        KeyCode::Down | KeyCode::Char('j') => {
            if state.settings_idx + 1 < ROWS {
                state.settings_idx += 1;
            }
        }
        KeyCode::Left | KeyCode::Right => {
            let forward = key.code == KeyCode::Right;
            adjust_setting_step(state, forward);
        }
        KeyCode::Enter => match state.settings_idx {
            0 | 1 | 6 | 7 | 13 | 14 => adjust_setting_step(state, true),
            2 => {
                state.settings_edit_buf = state
                    .config
                    .default_model_for(BackendKind::Agy)
                    .unwrap_or_else(|| "gemini-2.5-pro".to_string());
                state.settings_editing = true;
            }
            3 => {
                state.settings_edit_buf = state
                    .config
                    .default_model_for(BackendKind::Claude)
                    .unwrap_or_else(|| "sonnet".to_string());
                state.settings_editing = true;
            }
            4 => {
                state.settings_edit_buf = state
                    .config
                    .default_model_for(BackendKind::Codex)
                    .unwrap_or_else(|| crate::backend::CODEX_DEFAULT_MODEL.to_string());
                state.settings_editing = true;
            }
            5 => {
                state.settings_edit_buf = state
                    .config
                    .default_model_for(BackendKind::Local)
                    .unwrap_or_else(|| "gemma4:12b".to_string());
                state.settings_editing = true;
            }
            8 => {
                state.settings_edit_buf = format!("{}M", state.config.agy_5h_cap / 1_000_000);
                state.settings_editing = true;
            }
            9 => {
                state.settings_edit_buf = format!("{}M", state.config.agy_7d_cap / 1_000_000);
                state.settings_editing = true;
            }
            10 => {
                state.settings_edit_buf =
                    format!("{:.1}M", state.config.claude_5h_cap as f64 / 1_000_000.0);
                state.settings_editing = true;
            }
            11 => {
                state.settings_edit_buf = format!("{}M", state.config.claude_7d_cap / 1_000_000);
                state.settings_editing = true;
            }
            12 => {
                state.settings_edit_buf = state.config.ollama_url.clone();
                state.settings_editing = true;
            }
            _ => {}
        },
        _ => {}
    }
}

fn adjust_setting_step(state: &mut AppState, forward: bool) {
    let cycle_list = |cur: &str, list: &[&str]| -> String {
        let pos = list
            .iter()
            .position(|x| x.eq_ignore_ascii_case(cur))
            .unwrap_or(0);
        let next = if forward {
            (pos + 1) % list.len()
        } else {
            (pos + list.len() - 1) % list.len()
        };
        list[next].to_string()
    };

    match state.settings_idx {
        0 => state.toggle_theme(),
        1 => {
            let order = [
                BackendKind::Agy,
                BackendKind::Claude,
                BackendKind::Codex,
                BackendKind::Local,
            ];
            let pos = order
                .iter()
                .position(|b| *b == state.config.backend)
                .unwrap_or(0);
            let next = if forward {
                (pos + 1) % order.len()
            } else {
                (pos + order.len() - 1) % order.len()
            };
            state.config.backend = order[next];
            state.config.save();
        }
        2 => {
            let cur = state
                .config
                .default_model_for(BackendKind::Agy)
                .unwrap_or_else(|| "gemini-2.5-pro".to_string());
            let next = cycle_list(&cur, &["gemini-2.5-pro", "gemini-2.5-flash"]);
            state.config.set_default_model(BackendKind::Agy, next);
        }
        3 => {
            let cur = state
                .config
                .default_model_for(BackendKind::Claude)
                .unwrap_or_else(|| "sonnet".to_string());
            let next = cycle_list(&cur, &["sonnet", "opus", "haiku"]);
            state.config.set_default_model(BackendKind::Claude, next);
        }
        4 => {
            let cur = state
                .config
                .default_model_for(BackendKind::Codex)
                .unwrap_or_else(|| crate::backend::CODEX_DEFAULT_MODEL.to_string());
            let next = cycle_list(&cur, crate::backend::CODEX_MODEL_IDS);
            state.config.set_default_model(BackendKind::Codex, next);
        }
        5 => {
            let cur = state
                .config
                .default_model_for(BackendKind::Local)
                .unwrap_or_else(|| "gemma4:12b".to_string());
            let next = cycle_list(&cur, &["gemma4:12b", "coder"]);
            state.config.set_default_model(BackendKind::Local, next);
        }
        6 => {
            let cur = if state.config.effort.is_empty() {
                "Medium".to_string()
            } else {
                state.config.effort.clone()
            };
            let next = cycle_list(&cur, &["Low", "Medium", "High", "XHigh", "Max"]);
            let _ = state.set_effort(&next);
        }
        7 => {
            let m = state.current_model.clone();
            let cur = state
                .config
                .model_efforts
                .get(&m)
                .cloned()
                .unwrap_or_else(|| "Inherit".to_string());
            let next = cycle_list(&cur, &["Inherit", "Low", "Medium", "High", "XHigh", "Max"]);
            if next == "Inherit" {
                state.config.set_model_effort(&m, None);
            } else {
                state.config.set_model_effort(&m, Some(&next));
                let _ = state.set_effort(&next);
            }
        }
        8 => {
            let step = 5_000_000u64;
            state.config.agy_5h_cap = if forward {
                state.config.agy_5h_cap.saturating_add(step)
            } else {
                state.config.agy_5h_cap.saturating_sub(step).max(1_000_000)
            };
            state.limits.agy.cap_5h = state.config.agy_5h_cap;
            state.config.save();
        }
        9 => {
            let step = 25_000_000u64;
            state.config.agy_7d_cap = if forward {
                state.config.agy_7d_cap.saturating_add(step)
            } else {
                state.config.agy_7d_cap.saturating_sub(step).max(5_000_000)
            };
            state.limits.agy.cap_7d = state.config.agy_7d_cap;
            state.config.save();
        }
        10 => {
            let step = 2_000_000u64;
            state.config.claude_5h_cap = if forward {
                state.config.claude_5h_cap.saturating_add(step)
            } else {
                state.config.claude_5h_cap.saturating_sub(step).max(1_000_000)
            };
            state.limits.claude.cap_5h = state.config.claude_5h_cap;
            state.config.save();
        }
        11 => {
            let step = 25_000_000u64;
            state.config.claude_7d_cap = if forward {
                state.config.claude_7d_cap.saturating_add(step)
            } else {
                state.config.claude_7d_cap.saturating_sub(step).max(5_000_000)
            };
            state.limits.claude.cap_7d = state.config.claude_7d_cap;
            state.config.save();
        }
        13 => state.toggle_sidebar(),
        14 => state.toggle_inspector(),
        _ => {}
    }
}
