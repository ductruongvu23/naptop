fn main() {
    println!("cargo:rerun-if-changed=naptop.manifest");
    println!("cargo:rerun-if-changed=assets/naptop.ico");
    println!("cargo:rerun-if-changed=ui/app.slint");
    println!("cargo:rerun-if-changed=ui/parts.slint");
    println!("cargo:rerun-if-changed=ui/library.slint");
    println!("cargo:rerun-if-changed=ui/settings.slint");
    println!("cargo:rerun-if-changed=lang");
    println!("cargo:rerun-if-changed=lang/vi/LC_MESSAGES/naptop.po");
    // Windows loads the DLLs in the import table before main() can restrict where they come from.
    // It protects its best-known ones itself. These others bring along DLLs which it would look for
    // next to naptop.exe first, so they load at their first use. tools/dll-check.ps1 checks this.
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    for dll in [
        "bcrypt",
        "d2d1",
        "d3d11",
        "d3dcompiler_47",
        "dcomp",
        "dwmapi",
        "dwrite",
        "dxgi",
        "mfplat",
        "mfreadwrite",
        "uiautomationcore",
        "userenv",
        "uxtheme",
        "winhttp",
        "wtsapi32",
    ] {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{dll}.dll");
    }
    println!("cargo:rustc-link-arg-bins=delayimp.lib");

    let config = slint_build::CompilerConfiguration::new()
        .with_style("fluent".into())
        .with_default_translation_context(slint_build::DefaultTranslationContext::None)
        .with_bundled_translations("lang");
    if let Err(err) = slint_build::compile_with_config("ui/app.slint", config) {
        panic!("failed to compile ui/app.slint: {err}");
    }

    let mut res = winresource::WindowsResource::new();
    res.set_manifest_file("naptop.manifest");
    res.set_icon_with_id("assets/naptop.ico", "1");
    // The name Task Manager and the list of startup apps show.
    res.set("FileDescription", "Naptop");
    res.set("ProductName", "Naptop");
    if let Err(err) = res.compile() {
        panic!("failed to compile Windows resources: {err}");
    }
}
