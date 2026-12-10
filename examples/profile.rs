//! Headless performance profiler for Acrux: measures real frame times, startup/tab-spawn
//! hangups, tessellation geometry counts, and wgpu render times across realistic workloads.
//!
//! ```text
//! cargo run --example profile
//! cargo run --release --example profile
//! ```

#[cfg(not(target_os = "android"))]
mod desktop {
    use std::time::{Duration, Instant};

    use acrux::orbit::acp::{SessionSummary, ToolCallKind, ToolCallStatus};
    use acrux::orbit::agents::AgentRegistry;
    use acrux::orbit::backend::BackendKind;
    use acrux::orbit::config::{AppConfig, ThemeMode};
    use acrux::orbit::state::{AppState, StreamItem, ToolCallRecord};
    use acrux::orbit::theme::Theme;
    use acrux::prelude::*;
    use acrux::setup;
    use acrux::sky::{self, World};
    use acrux::ui::Shell;
    use acrux::ui::sidebar::AGENTS;
    use acrux::ui::style::Tokens;
    use egui::{Event, Key, Modifiers, Pos2, RawInput, Rect, pos2, vec2};

    const SCREEN: Rect = Rect { min: Pos2::ZERO, max: pos2(1440.0, 900.0) };

    fn stats(name: &str, samples: &[Duration], extra: &str) {
        if samples.is_empty() {
            return;
        }
        let mut sorted: Vec<Duration> = samples.to_vec();
        sorted.sort();
        let total: Duration = sorted.iter().sum();
        let avg = total / sorted.len() as u32;
        let p50 = sorted[sorted.len() / 2];
        let p95 = sorted[(sorted.len() * 95 / 100).min(sorted.len() - 1)];
        let max = *sorted.last().unwrap();
        println!(
            "{name:<36} avg {:>8.2} ms | p50 {:>7.2} ms | p95 {:>7.2} ms | max {:>7.2} ms{extra}",
            avg.as_secs_f64() * 1000.0,
            p50.as_secs_f64() * 1000.0,
            p95.as_secs_f64() * 1000.0,
            max.as_secs_f64() * 1000.0,
        );
    }

    fn build_heavy_state(turns: usize, sessions: usize) -> AppState {
        let mut s = AppState::new("C:\\Users\\Chlebqowy\\Projects\\acrux".into(), AppConfig::default());
        s.backend = BackendKind::Claude;
        s.connection = acrux::orbit::state::ConnectionState::Demo;
        s.session_id = Some("heavy-session-0".into());
        for i in 0..sessions {
            s.sessions.push(SessionSummary {
                backend: [BackendKind::Claude, BackendKind::Agy, BackendKind::Codex, BackendKind::Local][i % 4],
                id: format!("sess-{i:04}"),
                title: format!("Implement optimization pass #{i} and fix streaming stalls"),
                cwd: format!("C:\\Users\\Chlebqowy\\Projects\\workspace-{i}\\acrux"),
                updated_at: format!("{}m", i + 1),
                updated_ms: 1_700_000_000_000 - i as i64 * 60_000,
            });
        }
        let old_code: String = (0..60).map(|l| format!("    let v{l} = compute_step({l});\n")).collect();
        let new_code: String = (0..60)
            .map(|l| {
                if l % 7 == 0 {
                    format!("    let v{l} = compute_step_fast({l}, cache);\n")
                } else {
                    format!("    let v{l} = compute_step({l});\n")
                }
            })
            .collect();
        for t in 0..turns {
            s.items.push(StreamItem::User {
                text: format!("Turn {t}: Inspect `src/ui/stream.rs` and optimize frame time and memory clones."),
                timestamp: "11:00".into(),
                delivered: true,
            });
            for k in 0..3 {
                let id = format!("tool-{t}-{k}");
                let path = format!("src/ui/module_{}_{}.rs", t % 8, k);
                let raw_input = serde_json::json!({
                    "file_path": path,
                    "old_string": old_code,
                    "new_string": new_code,
                })
                .to_string();
                s.tools.push(ToolCallRecord {
                    id: id.clone(),
                    title: if k == 0 { "Read".into() } else { "Edit".into() },
                    kind: if k == 0 { ToolCallKind::Read } else { ToolCallKind::Edit },
                    status: ToolCallStatus::Completed,
                    raw_input,
                    raw_output: "ok".into(),
                    diff_preview: None,
                    locations: vec![path],
                    parent_id: None,
                    agent_text: None,
                    started_at: Instant::now(),
                    duration_ms: Some(42),
                    expanded: false,
                });
                s.items.push(StreamItem::ToolInline { tool_call_id: id });
            }
            s.items.push(StreamItem::Assistant {
                thought: format!("Analyzing turn {t}: checking hot paths across sky, frost, stream, markdown, and sidebar rendering."),
                thought_expanded: false,
                thought_seconds: Some(1.4),
                markdown: format!(
                    "### Turn {t} findings\n\nUpdated `src/ui/module_{}.rs` and verified the layout.\n\n```rust\npub fn fast_step_{t}(x: f32) -> f32 {{\n    let y = x * 2.0 + 1.0;\n    y.clamp(0.0, 1.0)\n}}\n```\n\n- Cached derived turn data\n- Skipped off-screen work\n",
                    t % 8
                ),
                streaming: false,
                elapsed_secs: Some(3.2),
            });
        }
        s
    }

    fn run_app_frames(
        label: &str,
        app: &mut App,
        ctx: &egui::Context,
        frames: usize,
        dt: f64,
        step: impl Fn(usize, &mut App, &egui::Context),
    ) {
        let mut ui_times = Vec::with_capacity(frames);
        let mut tess_times = Vec::with_capacity(frames);
        let mut total_shapes = 0usize;
        let mut total_verts = 0usize;
        let mut total_tris = 0usize;
        let mut time = 1.0;

        // Warmup 3 frames
        for _ in 0..3 {
            let input = RawInput { screen_rect: Some(SCREEN), time: Some(time), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| app.frame_ui(ui));
            let _ = ctx.tessellate(out.shapes, out.pixels_per_point);
            out.textures_delta.clear();
            time += dt;
        }

        for i in 0..frames {
            step(i, app, ctx);
            let input = RawInput { screen_rect: Some(SCREEN), time: Some(time), ..Default::default() };
            let t0 = Instant::now();
            let mut out = ctx.run_ui(input, |ui| app.frame_ui(ui));
            let t1 = Instant::now();
            let shape_count = out.shapes.len();
            let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
            let t2 = Instant::now();
            let (mut verts, mut tris) = (0usize, 0usize);
            for p in &prims {
                if let egui::epaint::Primitive::Mesh(m) = &p.primitive {
                    verts += m.vertices.len();
                    tris += m.indices.len() / 3;
                }
            }
            out.textures_delta.clear();
            ui_times.push(t1 - t0);
            tess_times.push(t2 - t1);
            total_shapes += shape_count;
            total_verts += verts;
            total_tris += tris;
            time += dt;
        }
        let extra = format!(
            " | shapes {:>4} | verts {:>6} | tris {:>6}",
            total_shapes / frames,
            total_verts / frames,
            total_tris / frames
        );
        stats(&format!("{label} (ui)"), &ui_times, &extra);
        stats(&format!("{label} (tessellate)"), &tess_times, "");
    }

    fn inspect_component_costs(label: &str, app: &mut App, ctx: &egui::Context, shell: &Shell, heavy: Option<std::sync::Arc<AppState>>) {
        let input = RawInput { screen_rect: Some(SCREEN), time: Some(1.0), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| app.frame_ui(ui));
        out.textures_delta.clear();
        if let Some(h_arc) = heavy {
            shell.with(ctx, |acrux| {
                if let Some(h) = acrux.tabs[acrux.active].agent() {
                    *h.snapshot.lock().unwrap() = h_arc.clone();
                }
            });
        }
        // Warmup 2 frames
        for k in 0..2 {
            let input = RawInput { screen_rect: Some(SCREEN), time: Some(1.1 + k as f64 * 0.016), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| app.frame_ui(ui));
            out.textures_delta.clear();
        }
        // Measure one frame and inspect shape breakdown!
        shell.with(ctx, |acrux| {
            acrux.busy = 1.0;
            acrux.sky_clock += 0.016;
        });
        let input = RawInput { screen_rect: Some(SCREEN), time: Some(2.0), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| app.frame_ui(ui));
        #[derive(Default)]
        struct ShapeStats {
            mesh: usize,
            rect: usize,
            text: usize,
            path: usize,
            vec: usize,
            other: usize,
            top_meshes: Vec<(usize, usize, Rect)>,
        }
        fn walk(s: &egui::Shape, clip: Rect, stats: &mut ShapeStats) {
            match s {
                egui::Shape::Mesh(m) => {
                    stats.mesh += 1;
                    stats.top_meshes.push((m.vertices.len(), m.indices.len() / 3, clip));
                }
                egui::Shape::Rect(_) => stats.rect += 1,
                egui::Shape::Text(_) => stats.text += 1,
                egui::Shape::Path(_) => stats.path += 1,
                egui::Shape::Vec(vs) => {
                    stats.vec += 1;
                    for v in vs {
                        walk(v, clip, stats);
                    }
                }
                _ => stats.other += 1,
            }
        }
        let mut stats = ShapeStats::default();
        for c in &out.shapes {
            walk(&c.shape, c.clip_rect, &mut stats);
        }
        stats.top_meshes.sort_by_key(|a| std::cmp::Reverse(a.0));
        let sum_mesh_verts: usize = stats.top_meshes.iter().map(|m| m.0).sum();
        println!(
            "  [{label}] shapes: mesh={} ({sum_mesh_verts} verts) rect={} text={} path={} vec={} other={}",
            stats.mesh, stats.rect, stats.text, stats.path, stats.vec, stats.other
        );
        for (i, (v, t, r)) in stats.top_meshes.iter().take(12).enumerate() {
            println!("    top mesh #{i:2}: {v:>6} verts, {t:>6} tris | clip [{:.0},{:.0} {:.0}x{:.0}]", r.min.x, r.min.y, r.width(), r.height());
        }
        out.textures_delta.clear();
    }

    pub fn main() {
        println!("=== Acrux Performance Profile (1440x900) ===\n");

        // 0. Deep breakdown of shape/vertex counts & chat_files cost
        {
            let ctx = egui::Context::default();
            let shell = Shell::with_demo(Some("populated".into()));
            let mut app = setup::build_with(setup::config(), shell.clone());
            inspect_component_costs("populated", &mut app, &ctx, &shell, None);
        }
        {
            let heavy = build_heavy_state(25, 80);
            // Time chat_files::extract_from_records across 25 turns
            let t0 = Instant::now();
            let mut total_files = 0usize;
            for turn in 0..25 {
                let records: Vec<&ToolCallRecord> = heavy.tools[turn * 3..turn * 3 + 3].iter().collect();
                total_files += acrux::ui::chat_files::extract_from_records(&records, "").len();
            }
            println!(
                "  [chat_files x25 turns] {:.2} ms (extracted {total_files} file touches)\n",
                t0.elapsed().as_secs_f64() * 1000.0
            );
            let ctx = egui::Context::default();
            let shell = Shell::with_demo(Some("populated".into()));
            let mut app = setup::build_with(setup::config(), shell.clone());
            inspect_component_costs("HEAVY", &mut app, &ctx, &shell, Some(std::sync::Arc::new(heavy)));
        }
        println!();

        // 1. Startup / Tab-spawn blocking operations
        let mut detect_times = Vec::new();
        for _ in 0..3 {
            let t0 = Instant::now();
            let _ = AgentRegistry::detect("agy", "claude", "codex", "kimi", "http://127.0.0.1:11434");
            detect_times.push(t0.elapsed());
        }
        stats("AgentRegistry::detect (bg only)", &detect_times, "");

        let mut detect_fast_times = Vec::new();
        for _ in 0..10 {
            let t0 = Instant::now();
            let _ = AgentRegistry::detect_fast("agy", "claude", "codex", "kimi", "http://127.0.0.1:11434");
            detect_fast_times.push(t0.elapsed());
        }
        stats("AgentRegistry::detect_fast (UI)", &detect_fast_times, "");

        let theme = Theme::load(ThemeMode::Dark);
        let mut tok_times = Vec::new();
        for _ in 0..200 {
            let t0 = Instant::now();
            let _ = Tokens::build(&theme, Some(BackendKind::Claude), 0.0, 1.0);
            for k in AGENTS {
                let _ = Tokens::build(&theme, Some(k), 0.0, 1.0);
            }
            tok_times.push(t0.elapsed());
        }
        stats("Tokens::build x5 (per frame)", &tok_times, "");

        // 2. Sky + Frost animated cost
        let ctx = egui::Context::default();
        let pal = sky::demo_palette(World::Claude, true);
        let mut sky_times = Vec::new();
        let mut frost_times = Vec::new();
        for i in 0..60 {
            let clock = i as f64 * 0.016;
            let input = RawInput { screen_rect: Some(SCREEN), time: Some(clock), ..Default::default() };
            let mut out = ctx.run_pass(input, |ctx| {
                let p = ctx.layer_painter(egui::LayerId::background());
                let t0 = Instant::now();
                sky::paint(&p, SCREEN, SCREEN, &pal, clock, 1.0);
                sky_times.push(t0.elapsed());
                let t1 = Instant::now();
                let _ = sky::frost(ctx, SCREEN, SCREEN, &pal, clock, 1.0);
                frost_times.push(t1.elapsed());
            });
            out.textures_delta.clear();
        }
        stats("sky::paint (animated 1440x900)", &sky_times, "");
        stats("sky::frost (animated 96x64 CPU)", &frost_times, "");

        // 3. Heavy AppState::clone()
        let heavy = build_heavy_state(25, 80);
        let mut clone_times = Vec::new();
        for _ in 0..60 {
            let t0 = Instant::now();
            let cloned = std::hint::black_box(heavy.clone());
            drop(cloned);
            clone_times.push(t0.elapsed());
        }
        stats("AppState::clone (25 turns, 80 sess)", &clone_times, "");

        println!();

        // 4. Full App: populated idle
        {
            let ctx = egui::Context::default();
            let shell = Shell::with_demo(Some("populated".into()));
            let mut app = setup::build_with(setup::config(), shell);
            run_app_frames("App populated (idle)", &mut app, &ctx, 40, 0.016, |_, _, _| {});
        }

        // 5. Full App: populated busy (sky + frost + ribbons + edge animating every frame)
        {
            let ctx = egui::Context::default();
            let shell = Shell::with_demo(Some("populated".into()));
            let mut app = setup::build_with(setup::config(), shell.clone());
            run_app_frames("App populated (busy/animating)", &mut app, &ctx, 40, 0.016, |_, _, ctx| {
                shell.with(ctx, |acrux| {
                    acrux.busy = 1.0;
                    acrux.sky_clock += 0.016;
                });
            });
        }

        // 6. Full App: heavy conversation (25 turns, 75 edits w/ diffs, 80 sidebar sessions)
        {
            let ctx = egui::Context::default();
            let shell = Shell::with_demo(Some("populated".into()));
            let mut app = setup::build_with(setup::config(), shell.clone());
            // Init first frame
            let input = RawInput { screen_rect: Some(SCREEN), time: Some(0.0), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| app.frame_ui(ui));
            out.textures_delta.clear();
            let heavy_arc = std::sync::Arc::new(heavy);
            shell.with(&ctx, |acrux| {
                if let Some(h) = acrux.tabs[acrux.active].agent() {
                    *h.snapshot.lock().unwrap() = heavy_arc.clone();
                }
            });
            run_app_frames("App HEAVY (25 turns, 80 sess)", &mut app, &ctx, 30, 0.016, |_, _, ctx| {
                shell.with(ctx, |acrux| {
                    acrux.busy = 1.0;
                    acrux.sky_clock += 0.016;
                });
            });
        }

        // 7. Editor tab
        {
            let ctx = egui::Context::default();
            let shell = Shell::with_demo(Some("populated".into()));
            let mut app = setup::build_with(setup::config(), shell);
            let input = RawInput { screen_rect: Some(SCREEN), time: Some(0.0), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| app.frame_ui(ui));
            out.textures_delta.clear();
            let input = RawInput {
                screen_rect: Some(SCREEN),
                time: Some(0.1),
                events: vec![Event::Key {
                    key: Key::F4,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| app.frame_ui(ui));
            out.textures_delta.clear();
            run_app_frames("App Editor tab", &mut app, &ctx, 30, 0.016, |_, _, _| {});
        }

        // 8. Real wgpu GPU render (egui_kittest offscreen wgpu)
        {
            let shell = Shell::with_demo(Some("populated".into()));
            let app = setup::build_with(setup::config(), shell.clone());
            let mut harness = egui_kittest::Harness::builder()
                .with_size(vec2(1440.0, 900.0))
                .with_pixels_per_point(1.0)
                .with_os(egui::os::OperatingSystem::Windows)
                .with_accessibility_check(false)
                .allow_missing_glyphs()
                .with_render_cursor(false)
                .wgpu()
                .build_eframe(|cc| app.start(cc));
            harness.run_steps(3);
            let mut step_times = Vec::new();
            let mut render_times = Vec::new();
            for _ in 0..10 {
                let ctx = harness.ctx.clone();
                shell.with(&ctx, |acrux| {
                    acrux.busy = 1.0;
                    acrux.sky_clock += 0.016;
                });
                let t0 = Instant::now();
                harness.step();
                let t1 = Instant::now();
                let _ = harness.render().expect("wgpu render");
                let t2 = Instant::now();
                step_times.push(t1 - t0);
                render_times.push(t2 - t1);
            }
            stats("eframe+wgpu harness.step (busy)", &step_times, "");
            stats("eframe+wgpu harness.render (readback)", &render_times, "");
        }
    }
}

#[cfg(not(target_os = "android"))]
fn main() {
    desktop::main();
}

#[cfg(target_os = "android")]
fn main() {}
