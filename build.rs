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
        .arg(target)
        .arg("assets/stickies.gresource.xml")
        .status()
        .expect("glib-compile-resources is required");
    assert!(status.success(), "could not compile UI resources");
}
