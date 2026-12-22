fn main() {
    println!("cargo:rerun-if-changed=naptop.manifest");
    println!("cargo:rerun-if-changed=assets/naptop.ico");
    println!("cargo:rerun-if-changed=ui/app.slint");
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");

    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    if let Err(err) = slint_build::compile_with_config("ui/app.slint", config) {
        panic!("failed to compile ui/app.slint: {err}");
    }

    let mut res = winresource::WindowsResource::new();
    res.set_manifest_file("naptop.manifest");
    res.set_icon_with_id("assets/naptop.ico", "1");
    if let Err(err) = res.compile() {
        panic!("failed to compile Windows resources: {err}");
    }
}
