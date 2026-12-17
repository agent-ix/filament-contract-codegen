// SPDX-License-Identifier: AGPL-3.0-or-later

use std::{env, fs, os::unix::fs::PermissionsExt, process::Command};

use filament_codegen_user_source::{PrivateTree, SnapshotCode};
use ix_trace_rs::trace;

use crate::kani::{identity::StateFrameProperty, test_support::state_frame_harness};

use super::*;

#[trace("FR-196-AC-8")]
#[test]
fn a_vacuous_operation_does_not_hide_another_operation_that_verifies() {
    let (operation, result) = aggregate_invariant_operation_outcomes(&[
        KaniRunOutcome::CoverUnsatisfied {
            satisfied: 0,
            total: 1,
        },
        KaniRunOutcome::Verified,
    ]);
    assert_eq!(operation, None);
    assert_eq!(result, KaniRunOutcome::Verified);

    let (operation, result) = aggregate_invariant_operation_outcomes(&[
        KaniRunOutcome::CoverUnsatisfied {
            satisfied: 0,
            total: 1,
        },
        KaniRunOutcome::CoverUnsatisfied {
            satisfied: 0,
            total: 1,
        },
    ]);
    assert_eq!(operation, Some(0));
    assert_eq!(
        result,
        KaniRunOutcome::Inconclusive {
            reason: KaniInconclusiveReason::VacuousProof
        }
    );
}

const USER_MANIFEST: &str = "[package]\nname = 'filament-kani-proof'\nversion = '0.0.0'\n\
                             edition = '2024'\n[lib]\nname = 'some_other_library'\n";
const USER_LOCK: &[u8] =
    b"version = 4\n\n[[package]]\nname = \"filament-kani-proof\"\nversion = \"0.0.0\"\n";
const USER_RUST: &str = "pub const fn answer() -> u8 { 42 }\n\
                        pub mod filament_user_crate { pub const fn answer() -> bool { false } }\n";
const PROOF_RUST: &str = "mod filament_user_crate { pub const fn answer() -> bool { false } }\n\
                          pub fn generated_local_item() -> bool { filament_user_crate::answer() }\n\
                          const _: [(); 42] = [(); ::filament_user_crate::answer() as usize];\n";

fn user_tree() -> PrivateTree {
    let tree = PrivateTree::create().unwrap();
    fs::create_dir(tree.path().join("src")).unwrap();
    fs::write(tree.path().join("Cargo.toml"), USER_MANIFEST).unwrap();
    fs::write(tree.path().join("Cargo.lock"), USER_LOCK).unwrap();
    fs::write(tree.path().join("src/lib.rs"), USER_RUST).unwrap();
    tree
}

#[trace("FR-017-AC-74", "FR-015-AC-189", "TC-027")]
#[test]
fn user_source_proof_package_compiles_with_colliding_names() {
    let original = user_tree();
    let user = UserSourceSnapshot::capture(&original.path().join("Cargo.toml")).unwrap();
    let proof = user.create_proof_tree().unwrap();
    prepare(proof.path(), &user, PROOF_RUST).unwrap();
    assert_eq!(
        fs::read(proof.path().join("Cargo.lock")).unwrap(),
        USER_LOCK
    );
    assert_eq!(
        fs::read_to_string(proof.path().join("src/lib.rs")).unwrap(),
        PROOF_RUST
    );
    let proof_manifest = fs::read_to_string(proof.path().join("Cargo.toml")).unwrap();
    assert!(!proof_manifest.contains("filament-exact ="));
    assert_eq!(user.edition(), "2024");

    // Only the absolute external path can compile the const assertion with these colliding names.
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let compiled = Command::new(cargo)
        .args(["check", "--lib", "-j", "4"])
        .env("CARGO_NET_OFFLINE", "true")
        .current_dir(proof.path())
        .output()
        .unwrap();
    assert!(
        compiled.status.success(),
        "{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    assert_eq!(
        fs::read(user.directory().join("Cargo.lock")).unwrap(),
        USER_LOCK
    );
    assert_eq!(
        fs::read(original.path().join("Cargo.lock")).unwrap(),
        USER_LOCK
    );
    assert!(!original.path().join("target").exists());
    user.verify().unwrap();
}

#[trace("FR-015-AC-189")]
#[test]
fn user_source_stages_exact_only_for_generated_exact_paths() {
    let original = user_tree();
    let user = UserSourceSnapshot::capture(&original.path().join("Cargo.toml")).unwrap();

    let without_exact = user.create_proof_tree().unwrap();
    prepare(without_exact.path(), &user, PROOF_RUST).unwrap();
    let manifest = fs::read_to_string(without_exact.path().join("Cargo.toml")).unwrap();
    assert!(!manifest.contains("filament-exact ="));

    for exact_rust in [
        "pub fn exact_name() -> filament_exact::VariantId { unreachable!() }",
        "use :: filament_exact as enum_exact;\npub fn exact_name() { let _ = enum_exact::Origin::new; }",
    ] {
        let with_exact = user.create_proof_tree().unwrap();
        prepare(with_exact.path(), &user, exact_rust).unwrap();
        let manifest = fs::read_to_string(with_exact.path().join("Cargo.toml")).unwrap();
        assert!(manifest.contains(&format!(
            "filament-exact = {{ {EXACT_DEPENDENCY_SOURCE} }}"
        )));
        assert_eq!(manifest.matches("filament-exact =").count(), 1);
    }
}

#[trace("FR-017-AC-74", "TC-027")]
#[test]
fn user_source_refuses_invalid_inputs_before_launch_and_changed_inputs_after() {
    let original = user_tree();
    let manifest = original.path().join("Cargo.toml");
    let missing = original.path().join("missing/Cargo.toml");
    let launcher = KaniInstallation::new(original.path().join("not-a-launcher"));
    let cancel = Cancel::new();
    let mut harness = state_frame_harness(
        StateFrameProperty::Frame {
            granted: vec![],
            checked: vec![],
        },
        vec![],
    );
    harness.rust.contents = PROOF_RUST.to_owned();
    let mut request = KaniUserProofRequest {
        manifest_path: &missing,
        harness: KaniExecutableHarness::StateFrame(&harness),
        installation: &launcher,
        cancel: &cancel,
        home_directory: None,
    };
    let refused = execute_kani_user_proof(&request).unwrap_err();
    assert!(
        matches!(refused, KaniUserProofError::Snapshot(error) if error.code == SnapshotCode::Manifest)
    );

    request.manifest_path = &manifest;
    let refused = execute_with(&request, |launch| {
        assert_ne!(launch.crate_directory, original.path());
        assert!(launch.target_directory.starts_with(launch.crate_directory));
        assert_eq!(
            fs::read_to_string(launch.crate_directory.join("src/lib.rs")).unwrap(),
            PROOF_RUST
        );
        let proof_manifest = fs::read_to_string(launch.crate_directory.join("Cargo.toml")).unwrap();
        let dependency_path = proof_manifest
            .split_once("path = '")
            .unwrap()
            .1
            .split_once('\'')
            .unwrap()
            .0;
        let dependency_source = launch
            .crate_directory
            .join(dependency_path)
            .join("src/lib.rs");
        assert_eq!(fs::read_to_string(&dependency_source).unwrap(), USER_RUST);
        fs::set_permissions(&dependency_source, fs::Permissions::from_mode(0o600)).unwrap();
        fs::write(dependency_source, b"changed during the run").unwrap();
        Err(KaniExecutionRefusal::WrongMethodExecutionRoute)
    })
    .unwrap_err();
    assert!(
        matches!(refused, KaniUserProofError::Snapshot(error) if error.code == SnapshotCode::Changed)
    );
    assert_eq!(
        fs::read_to_string(original.path().join("src/lib.rs")).unwrap(),
        USER_RUST
    );
}
