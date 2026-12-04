fn main() {
    // The version the app reports and compares in the update check, with its
    // pre-release part. Installers built from a tag set INTERCEPTLY_VERSION to
    // the tag (v0.3.0-beta.1 -> 0.3.0-beta.1); other builds use the crate version.
    println!("cargo:rerun-if-env-changed=INTERCEPTLY_VERSION");
    let version = std::env::var("INTERCEPTLY_VERSION")
        .ok()
        .map(|v| v.trim().trim_start_matches('v').to_owned())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| std::env::var("CARGO_PKG_VERSION").unwrap_or_default());
    println!("cargo:rustc-env=INTERCEPTLY_VERSION={version}");

    slint_build::compile("ui/app.slint").expect("Slint UI failed to compile");

    // Give the Windows .exe its icon (shown in Explorer and the taskbar).
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/icon.ico");
        // The name Windows shows in the taskbar, Task Manager and Start menu.
        res.set("ProductName", "Interceptly");
        res.set("FileDescription", "Interceptly");
        res.compile().expect("could not embed the Windows icon");
    }
}
