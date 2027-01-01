//! Keep tests with synthetic sessions out of the user's chat directory.
pub use acrux_backend_desktop::viewer;
pub fn listed(key: &str, title: &str) -> bool {
    cfg!(test) || acrux_backend_desktop::listed(key, title)
}
