use std::{env, process::Command};

fn main() {
    slint_build::compile("src/gui/classic.slint").expect("compile Slint user interface");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        for variable in [
            "PKG_CONFIG_PATH",
            "PKG_CONFIG_LIBDIR",
            "PKG_CONFIG_SYSROOT_DIR",
        ] {
            println!("cargo:rerun-if-env-changed={variable}");
        }

        for package in [
            "wayland-client",
            "wayland-cursor",
            "xkbcommon",
            "xkbcommon-x11",
        ] {
            add_nix_runtime_path(package);
        }
    }
}

fn add_nix_runtime_path(package: &str) {
    let Ok(output) = Command::new("pkg-config")
        .args(["--variable=libdir", package])
        .output()
    else {
        return;
    };

    if !output.status.success() {
        return;
    }

    let path = String::from_utf8_lossy(&output.stdout);
    let path = path.trim();
    if path.starts_with("/nix/store/") {
        // Winit and softbuffer dlopen these, so Cargo's native link search path isn't enough at runtime.
        println!("cargo:rustc-link-arg=-Wl,-rpath,{path}");
    }
}
