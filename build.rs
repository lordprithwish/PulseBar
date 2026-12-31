fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/pulsebar.ico")
            .set("ProductName", "Pulsebar")
            .compile()
            .expect("embedding the icon failed");
    }
}
