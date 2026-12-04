fn main() {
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
