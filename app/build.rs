//! Gives the Windows program its icon and version details.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/icon.ico").set("ProductName", "Spotifast").set("FileDescription", "Spotifast");
    res.compile().expect("embed the Windows icon");
}
