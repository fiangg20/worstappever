fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/icon.ico");
        resource.set("ProductName", "Tayang");
        resource.set("FileDescription", "Tayang");
        if let Err(error) = resource.compile() {
            println!("cargo:warning=icon not embedded: {error}");
        }
    }
}
