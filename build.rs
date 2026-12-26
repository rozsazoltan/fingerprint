use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=assets/fingerprint.svg");
    println!("cargo:rerun-if-changed=assets/icon.ps1");
    if env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }

    let status = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-STA", "-Command"])
        .arg(include_str!("assets/icon.ps1"))
        .status()
        .expect("Windows PowerShell is required to render the application icon");
    assert!(status.success(), "Failed to generate the Windows icon");
    let icon = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("fingerprint.res");
    println!("cargo:rustc-link-arg-bin=fingerprint={}", icon.display());
}
