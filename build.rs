//! Embeds the Acrux AI icon (`assets/icon/acrux-ai.ico`, made by `cargo run --example icon`)
//! and the product name into the Windows .exe. Does nothing for other targets.

fn main() {
    let (icon, name) = match std::env::var_os("CARGO_FEATURE_TESTING") {
        Some(_) => ("assets/icon/acrux-ai-testing.ico", "Acrux AI Testing"),
        None => ("assets/icon/acrux-ai.ico", "Acrux AI"),
    };
    println!("cargo:rerun-if-changed={icon}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon(icon).set("ProductName", name).set("FileDescription", name);
    if let Err(e) = res.compile() {
        // A missing resource compiler only costs the .exe icon; the window icon still works.
        println!("cargo:warning=no .exe icon: {e}");
    }
}
