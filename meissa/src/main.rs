//! Meissa: Acrux's terminal sibling. Orbit Deck's TUI (`~/Projects/agytui`), lighter, driving
//! Acrux's engine (`acrux::orbit`): one agent session, no tabs.

mod app;
mod clipboard;
mod icon;
mod keys;
mod links;
mod markdown;
mod mode;
mod screenshot;
mod settings;
mod shortcuts;
mod theme;
mod ui;
mod workspace;

// Deck's UI reads these as `crate::state`, `crate::acp`, ...: they are Acrux's engine now.
pub use acrux::orbit::{acp, backend, config, demo, state, usage};

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use acrux::orbit::agents::{AgentRegistry, run_interactive_auth, run_interactive_install};
use acrux::orbit::backend::{BackendKind, ResumeMode};
use acrux::orbit::config::{AppConfig, ThemeMode};
use acrux::orbit::core::{self, Cmd, TabSpec};
use acrux::orbit::state::{AppState, PickerKind};
use anyhow::Result;
use clap::Parser;
use crossterm::event::{
    DisableMouseCapture, EnableMouseCapture, Event, EventStream, KeyEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, SetTitle, disable_raw_mode, enable_raw_mode,
};
use futures::StreamExt;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use tokio::sync::mpsc;

use crate::app::App;
use crate::keys::{Effect, Keys};
use crate::links::Links;
use crate::settings::{Page as SettingsPage, SettingsSheet};

const TITLE: &str = "Meissa";

#[derive(Parser, Debug)]
#[command(name = "meissa", version, about = "Meissa: a light terminal home for coding agents (Acrux's engine)")]
struct Cli {
    /// Working directory for the session
    #[arg(long)]
    cwd: Option<String>,
    /// Agent to start with (agy, claude, codex, local)
    #[arg(long)]
    backend: Option<String>,
    /// Theme for this run (dark, black-hole, slate, light, aurora, paper, custom)
    #[arg(long)]
    theme: Option<String>,
    /// Continue the most recent session
    #[arg(short = 'c', long = "continue")]
    continue_session: bool,
    /// Resume a session by id
    #[arg(short = 'r', long)]
    resume: Option<String>,
    /// Show a demo (populated, streaming, permission, empty, error, ...) instead of an agent
    #[arg(long)]
    demo: Option<String>,
    /// Render one frame headlessly to this PNG and exit (with --demo)
    #[arg(long)]
    screenshot: Option<PathBuf>,
    /// Terminal size for --screenshot (WxH)
    #[arg(long, default_value = "156x44")]
    size: String,
    /// Open the command palette (screenshots)
    #[arg(long)]
    palette: bool,
    /// Open a picker: model, mode, effort, backend, workspace (screenshots)
    #[arg(long)]
    picker: Option<String>,
    /// Open Settings (screenshots)
    #[arg(long)]
    settings: bool,
    /// Settings tab to show (general, look, conversation, agents, sync, about)
    #[arg(long)]
    settings_tab: Option<String>,
    /// Open the keybindings sheet (screenshots)
    #[arg(long)]
    keys: bool,
    /// Open Agent Setup (screenshots)
    #[arg(long)]
    setup: bool,
    /// Open the Links sheet: share, pair, peers, join, rc (screenshots)
    #[arg(long)]
    links: Option<String>,
    /// Append this markdown file as an agent reply (screenshots)
    #[arg(long, hide = true)]
    markdown: Option<PathBuf>,
    /// Focus a pane: composer, stream, sidebar, inspector (screenshots)
    #[arg(long)]
    focus: Option<String>,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let mut config = AppConfig::load();
    if let Some(mode) = cli.theme.as_deref().and_then(ThemeMode::parse) {
        config.theme_mode = mode;
    }
    let backend = cli.backend.as_deref().and_then(BackendKind::parse).unwrap_or(config.backend);
    let cwd = cli.cwd.clone().unwrap_or_else(|| {
        std::env::current_dir().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| ".".into())
    });

    // Meissa's UI fields start from a fresh state (the engine keeps its own).
    let mut local = AppState::new(cwd.clone(), config.clone());
    local.backend = backend;
    apply_cli_overlays(&cli, &mut local);

    if let Some(out) = &cli.screenshot {
        return screenshot(&cli, local, out);
    }

    let rt = tokio::runtime::Runtime::new()?;
    let (wake_tx, wake_rx) = mpsc::unbounded_channel::<()>();
    let repaint: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        let _ = wake_tx.send(());
    });
    let (toast_tx, toast_rx) = mpsc::unbounded_channel::<String>();
    let globals = if cli.demo.is_some() {
        core::demo_globals(&config, repaint)
    } else {
        core::start_globals(rt.handle(), &config, repaint, toast_tx)
    };
    let resume = match (&cli.resume, cli.continue_session) {
        (Some(id), _) => ResumeMode::ResumeId(id.clone()),
        (None, true) => ResumeMode::ContinueLatest,
        _ => ResumeMode::Fresh,
    };
    if cli.demo.is_none() {
        config.push_workspace(&cwd);
    }
    let spec = TabSpec { backend, cwd, resume, demo: cli.demo.clone() };
    let tab = core::spawn_tab(rt.handle(), spec, config, globals.clone());

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture, SetTitle(TITLE))?;
    icon::init(true);
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout))?;
    terminal.clear()?;

    let mut app = App::new(
        tab,
        globals,
        local,
        Links::new(cli.demo.is_some()),
        SettingsSheet::new(cli.demo.is_some()),
    );
    let result = rt.block_on(run(&mut terminal, &mut app, wake_rx, toast_rx));

    app.send(Cmd::Shutdown);
    // Remote Control stops with Meissa, as it does with Acrux.
    acrux::orbit::claude_rc::stop();
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), DisableMouseCapture, LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    // Let the engine save the conversation and stop the agent.
    rt.shutdown_timeout(Duration::from_secs(3));
    result
}

/// The `--palette`, `--picker`, ... flags: open things on start (for screenshots).
fn apply_cli_overlays(cli: &Cli, s: &mut AppState) {
    s.show_palette = cli.palette;
    s.show_settings = cli.settings;
    s.show_keybinds = cli.keys;
    s.show_setup = cli.setup;
    if let Some(focus) = cli.focus.as_deref() {
        use acrux::orbit::state::FocusPane as F;
        s.focus = match focus {
            "stream" => F::Stream,
            "sidebar" => F::Sidebar,
            "inspector" => F::Inspector,
            _ => F::Composer,
        };
    }
}

/// Headless frame: the demo state drawn directly (no engine task).
fn screenshot(cli: &Cli, mut s: AppState, out: &std::path::Path) -> Result<()> {
    s.agent_registry = AgentRegistry::detect("agy", "claude", "codex", "kimi", &s.config.ollama_url);
    if let Some(scenario) = cli.demo.as_deref().and_then(demo::DemoScenario::parse) {
        let backend = s.backend;
        demo::apply_demo(&mut s, scenario);
        demo::show_as(&mut s, backend);
    }
    s.theme = acrux::orbit::theme::Theme::load(s.config.theme_mode);
    if let Some(path) = &cli.markdown {
        s.items.push(state::StreamItem::Assistant {
            thought: String::new(),
            thought_expanded: false,
            thought_seconds: None,
            markdown: std::fs::read_to_string(path)?,
            streaming: false,
            elapsed_secs: Some(3.2),
        });
        s.stream_auto_follow = true;
    }
    apply_cli_overlays(cli, &mut s);
    if let Some(kind) = cli.picker.as_deref().and_then(PickerKind::parse) {
        s.open_picker(kind);
    }
    s.link_hue_current = 0.0;
    icon::init(false);
    let (cols, rows) = cli
        .size
        .split_once('x')
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .unwrap_or((156, 44));
    let mut links = Links::new(true);
    if let Some(which) = cli.links.as_deref() {
        links.demo(which, &mut s);
    }
    let mut settings = SettingsSheet::new(true);
    if let Some(tab) = cli.settings_tab.as_deref().and_then(SettingsPage::parse) {
        s.show_settings = true;
        settings.open(Some(tab));
    }
    let issues = screenshot::render_to_png(&s, &links, &settings, cols, rows, out)?;
    println!("Saved {} ({cols}x{rows}, border issues: {})", out.display(), issues.len());
    for issue in issues {
        eprintln!("BORDER WARNING: {issue}");
    }
    Ok(())
}

async fn run(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut App,
    mut wake: mpsc::UnboundedReceiver<()>,
    mut toasts: mpsc::UnboundedReceiver<String>,
) -> Result<()> {
    let bin = app.globals.bins.codex.clone();
    let cwd = app.view.cwd.clone();
    let catalog = crate::backend::codex_models(&bin, cwd.as_ref());
    tokio::pin!(catalog);
    let mut codex_models = None;
    let mut events = EventStream::new();
    // Only the breathing hairline and toasts need frames without input.
    let mut ticker = tokio::time::interval(Duration::from_millis(100));
    loop {
        app.refresh();
        terminal.draw(|frame| ui::render(frame, &app.view, &app.links, &app.settings))?;
        if app.view.should_quit {
            return Ok(());
        }
        tokio::select! {
            models = &mut catalog, if codex_models.is_none() => {
                codex_models = Some(models.unwrap_or_default());
            }
            _ = ticker.tick() => {}
            Some(()) = wake.recv() => while wake.try_recv().is_ok() {},
            Some(text) = toasts.recv() => {
                app.view.set_toast(text);
                app.commit();
            }
            Some(Ok(event)) = events.next() => {
                let mut keys = Keys {
                    codex_models: codex_models.as_deref().unwrap_or_default(),
                    s: &mut app.view,
                    links: &mut app.links,
                    settings: &mut app.settings,
                    out: Vec::new(),
                };
                match event {
                    Event::Key(key) if key.kind == KeyEventKind::Press => keys.key(key),
                    Event::Mouse(mouse) => keys.mouse(mouse.kind),
                    _ => {}
                }
                let effects = std::mem::take(&mut keys.out);
                app.commit();
                for effect in effects {
                    match effect {
                        Effect::Cmd(cmd) => app.send(cmd),
                        Effect::Setup(kind, auth) => setup_in_terminal(terminal, app, kind, auth)?,
                        Effect::RefreshUsage => {
                            if app.view.remote_peer {
                                app.send(Cmd::RefreshPeerUsage);
                            } else {
                                let _ = app.globals.usage_cmd.send(acrux::orbit::usage::UsageCommand::Refresh { force: true });
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Agent Setup's install / sign-in: leave the TUI, run it in this terminal, come back.
fn setup_in_terminal(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut App,
    kind: BackendKind,
    auth: bool,
) -> Result<()> {
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), DisableMouseCapture, LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    let bins = &app.globals.bins;
    let outcome = if auth {
        run_interactive_auth(kind, &bins.agy, &bins.claude, &bins.codex)
    } else {
        run_interactive_install(kind)
    };
    enable_raw_mode()?;
    execute!(terminal.backend_mut(), EnterAlternateScreen, EnableMouseCapture, SetTitle(TITLE))?;
    terminal.clear()?;
    app.send(Cmd::DetectAgents);
    app.view.set_toast(outcome);
    app.commit();
    Ok(())
}
