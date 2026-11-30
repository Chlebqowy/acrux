//! Embeds the Acrux AI icon (`assets/icon/acrux-ai.ico`, made by `cargo run --example icon`)
//! and the product name into the Windows .exe. Does nothing for other targets.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon/acrux-ai.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/icon/acrux-ai.ico").set("ProductName", "Acrux AI").set("FileDescription", "Acrux AI");
    if let Err(e) = res.compile() {
        // A missing resource compiler only costs the .exe icon; the window icon still works.
        println!("cargo:warning=no .exe icon: {e}");
    }
}
