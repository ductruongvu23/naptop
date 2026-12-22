fn main() {
    println!("cargo:rerun-if-changed=naptop.manifest");
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");

    let mut res = winresource::WindowsResource::new();
    res.set_manifest_file("naptop.manifest");
    if let Err(err) = res.compile() {
        panic!("failed to compile Windows resources: {err}");
    }
}
