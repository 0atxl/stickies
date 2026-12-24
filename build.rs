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
        let panel = "src/macos/panel.m";
        println!("cargo:rerun-if-changed={panel}");
        println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
        let deployment_target = std::env::var("MACOSX_DEPLOYMENT_TARGET")
            .ok()
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "14.0".to_owned());
        let object = target.with_file_name("panel.o");
        let flags = std::process::Command::new("pkg-config")
            .args(["--cflags", "gtk4"])
            .output()
            .expect("pkg-config is required");
        assert!(flags.status.success(), "missing GTK4 development headers");
        let mut command = std::process::Command::new("xcrun");
        command.args(["clang", "-fobjc-arc", "-Wall"]);
        command.arg(format!("-mmacosx-version-min={deployment_target}"));
        if std::env::var("PROFILE").as_deref() == Ok("release") {
            command.arg("-O2");
        }
        let status = command
            .args(["-c", panel, "-o"])
            .arg(&object)
            .args(
                std::str::from_utf8(&flags.stdout)
                    .unwrap()
                    .split_whitespace(),
            )
            .status()
            .expect("Xcode command line tools are required");
        assert!(status.success(), "could not compile the AppKit edge panel");
        println!(
            "cargo:rustc-link-arg-bin=stickies-macos={}",
            object.display()
        );
    }
}
