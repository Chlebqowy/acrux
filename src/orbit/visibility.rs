//! Desktop adapter for the shared native-session registry.
pub fn viewer() -> &'static str {
    static APP: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    APP.get_or_init(|| {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.file_stem()?.to_str().map(str::to_owned))
            .filter(|s| s.starts_with("meissa"))
            .map_or_else(|| "acrux".into(), |_| "meissa".into())
    })
}

pub fn listed(key: &str, title: &str) -> bool {
    if !cfg!(test) {
        if let Err(error) = acrux_core::register(key, "tui", title) {
            eprintln!("Cannot index session: {error}");
        }
    }
    acrux_core::visible(key, viewer())
}
