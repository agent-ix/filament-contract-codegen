use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=src/scope_waiter.rs");
    println!("cargo:rerun-if-changed=src/scope_gate_wire.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux")
        || env::var_os("CARGO_FEATURE_UNIX_LAUNCH").is_none()
    {
        return;
    }

    // Embed a target executable so consumers never have to install a companion binary.
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo provides OUT_DIR"));
    let mut rustc = Command::new(env::var_os("RUSTC").expect("Cargo provides RUSTC"));
    rustc
        .arg("--target")
        .arg(env::var_os("TARGET").expect("Cargo provides TARGET"))
        .args(["--edition=2021", "-Copt-level=s", "-Cstrip=symbols"])
        .arg("src/scope_waiter.rs")
        .arg("-o")
        .arg(output.join("scope-waiter"));
    if let Some(linker) = env::var_os("RUSTC_LINKER") {
        rustc.arg("-C").arg({
            let mut option = std::ffi::OsString::from("linker=");
            option.push(linker);
            option
        });
    }
    assert!(rustc.status().expect("compile scope waiter").success());
}
