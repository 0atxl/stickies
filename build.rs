fn watch(path: &std::path::Path) {
    println!("cargo:rerun-if-changed={}", path.display());
    if let Ok(entries) = std::fs::read_dir(path) {
        let mut children: Vec<_> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
        children.sort();
        for child in children {
            watch(&child);
        }
    }
}

fn main() {
    watch(std::path::Path::new("assets"));
    let target =
        std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("stickies.gresource");
    let status = std::process::Command::new("glib-compile-resources")
        .args(["--sourcedir=assets", "--target"])
        .arg(&target)
        .arg("assets/stickies.gresource.xml")
        .status()
        .expect("glib-compile-resources is required");
    assert!(status.success(), "could not compile UI resources");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let panel = "examples/macos-prototype/panel.m";
        println!("cargo:rerun-if-changed={panel}");
        let object = target.with_file_name("panel.o");
        let flags = std::process::Command::new("pkg-config")
            .args(["--cflags", "gtk4"])
            .output()
            .expect("pkg-config is required");
        assert!(flags.status.success(), "missing GTK4 development headers");
        let status = std::process::Command::new("xcrun")
            .args(["clang", "-fobjc-arc", "-Wall", "-c", panel, "-o"])
            .arg(&object)
            .args(
                std::str::from_utf8(&flags.stdout)
                    .unwrap()
                    .split_whitespace(),
            )
            .status()
            .expect("Xcode command line tools are required");
        assert!(status.success(), "could not compile the AppKit edge panel");
        println!("cargo:rustc-link-arg-examples={}", object.display());
    }
}
