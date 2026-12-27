//! Gives the program its icon on Windows, and has it be built again for another release.

fn main() {
    println!("cargo:rerun-if-env-changed=TAIGA_LAUNCHER_RELEASE");
    println!("cargo:rerun-if-changed=icon.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new().set_icon("icon.ico").compile().expect("it can have an icon");
}
