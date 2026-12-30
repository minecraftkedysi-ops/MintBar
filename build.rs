use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let libs = [
        "X11",
        "Xrandr",
        "Xfixes",
        "Xrender",
        "cairo",
        "pangocairo-1.0",
        "pango-1.0",
        "gdk_pixbuf-2.0",
        "gobject-2.0",
        "glib-2.0",
    ];
    if let Ok(out) = Command::new("pkg-config")
        .args(["--libs-only-L", "cairo", "pangocairo", "gdk-pixbuf-2.0", "x11", "xrandr", "xfixes", "xrender"])
        .output()
    {
        if out.status.success() {
            for flag in String::from_utf8_lossy(&out.stdout).split_whitespace() {
                if let Some(dir) = flag.strip_prefix("-L") {
                    println!("cargo:rustc-link-search=native={dir}");
                }
            }
        }
    }
    for lib in libs {
        println!("cargo:rustc-link-lib={lib}");
    }
}
