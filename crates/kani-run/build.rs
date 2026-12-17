use std::{env, fs, path::PathBuf};

fn main() {
    let policy = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest directory"))
        .join("../../tools/kani-toolchain.mk");
    println!("cargo:rerun-if-changed={}", policy.display());
    let text = fs::read_to_string(policy).expect("read Kani toolchain policy");
    for (name, key) in [
        ("KANI_VERSION", "KANI_VERSION"),
        ("CBMC_VERSION", "CBMC_VERSION"),
    ] {
        let prefix = format!("{key} := ");
        let value = text
            .lines()
            .find_map(|line| line.strip_prefix(&prefix))
            .expect("version in Kani toolchain policy");
        assert!(
            !value.is_empty()
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || byte == b'.')
        );
        println!("cargo:rustc-env={name}={value}");
    }
}
