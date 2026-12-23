//! The checked-package fixtures are read from the `FSPEC_DIR` checkout, so a checkout at another
//! revision than the `filament-specification-qualification` dev-dependency pins gives misleading
//! failures. The pinned revision is read from Cargo metadata; nothing here repeats it.

use std::path::PathBuf;
use std::process::Command;

fn pinned_revision() -> String {
    let output = Command::new(env!("CARGO"))
        .args(["metadata", "--format-version", "1", "--locked", "--offline"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run cargo metadata");
    assert!(
        output.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("cargo metadata JSON");
    // A transitive dependency may lock another revision of the same package, so the revision is
    // read from the edge the root crate itself declares, not from the first package of that name.
    let root = &metadata["resolve"]["root"];
    let dependency = metadata["resolve"]["nodes"]
        .as_array()
        .expect("metadata resolve nodes")
        .iter()
        .find(|node| &node["id"] == root)
        .and_then(|node| node["deps"].as_array())
        .expect("the root crate is resolved")
        .iter()
        .find(|dependency| dependency["name"] == "filament_specification")
        .expect("the root crate declares filament-specification");
    let source = metadata["packages"]
        .as_array()
        .expect("metadata packages")
        .iter()
        .find(|package| package["id"] == dependency["pkg"])
        .and_then(|package| package["source"].as_str())
        .expect("the filament-specification-qualification dev-dependency is locked");
    source
        .rsplit_once('#')
        .map(|(_, revision)| revision.to_owned())
        .expect("a locked git source names its commit")
}

#[test]
fn the_fspec_dir_checkout_is_at_the_pinned_revision() {
    let directory = PathBuf::from(
        std::env::var_os("FSPEC_DIR").expect("FSPEC_DIR names a filament-specification checkout"),
    );
    let output = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&directory)
        .output()
        .expect("run git in FSPEC_DIR");
    assert!(
        output.status.success(),
        "FSPEC_DIR {} is not a git checkout",
        directory.display()
    );
    let actual = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let pinned = pinned_revision();
    assert_eq!(
        actual, pinned,
        "FSPEC_DIR is at {actual}, not the revision Cargo.lock pins; run `git -C {} checkout {pinned}`",
        directory.display()
    );
}
