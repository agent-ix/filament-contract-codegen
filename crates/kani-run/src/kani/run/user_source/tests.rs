// SPDX-License-Identifier: AGPL-3.0-or-later

use std::{
    env, fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

use filament_codegen_core::core::profile::{
    CODEGEN_CARGO_LOCK, oracle_crate_manifest, seed_exact_lockfile,
};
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
        assert!(manifest.contains(&format!("filament-exact = {{ {EXACT_DEPENDENCY_SOURCE} }}")));
        assert_eq!(manifest.matches("filament-exact =").count(), 1);
        let staged_lock = fs::read_to_string(with_exact.path().join("Cargo.lock")).unwrap();
        assert!(staged_lock.contains("name = \"filament-kani-proof\""));
        assert!(staged_lock.contains("name = \"filament-exact\""));
        assert!(staged_lock.contains("name = \"ix-trace-rs\""));
    }
}

#[trace("FR-017-AC-74", "FR-017-AC-48", "FR-015-AC-189", "TC-027")]
#[test]
fn exact_user_and_scalar_staging_seed_commit_only_trace_for_offline_locked_metadata() {
    let original = user_tree();
    let user = UserSourceSnapshot::capture(&original.path().join("Cargo.toml")).unwrap();
    let proof = user.create_proof_tree().unwrap();
    let exact_rust =
        "pub fn exact_name() -> filament_exact::Integer { filament_exact::Integer::from(1_i64) }";
    prepare(proof.path(), &user, exact_rust).unwrap();
    let seeded = fs::read(proof.path().join("Cargo.lock")).unwrap();
    assert!(String::from_utf8_lossy(&seeded).contains("name = \"ix-trace-rs\""));

    let cargo_home = commit_only_trace_cargo_home();
    let scalar_manifest = oracle_crate_manifest("generated-scalar-exact");
    let missing_owner_manifest = scalar_manifest.replacen(
        "[dependencies]\n",
        "[dependencies]\nmissing-owner-package = \"1.0.0\"\n",
        1,
    );
    let missing_owner = seed_exact_lockfile(None, &missing_owner_manifest, None)
        .expect_err("reachable package absent from the owner lock is a named refusal");
    assert_eq!(missing_owner.package, "missing-owner-package");
    assert_eq!(missing_owner.source, "missing from Codegen Cargo.lock");
    let exact_owner_entry = CODEGEN_CARGO_LOCK
        .split("[[package]]")
        .skip(1)
        .find(|entry| {
            entry
                .lines()
                .any(|line| line.trim() == "name = \"filament-exact\"")
        })
        .expect("Codegen's lock contains Exact");
    let exact_identity = exact_owner_entry
        .lines()
        .filter(|line| {
            ["name = ", "version = ", "source = "]
                .iter()
                .any(|field| line.trim().starts_with(field))
        })
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("\n");
    let existing_exact_lock =
        format!("version = 4\n\n[[package]]\n{exact_identity}\ndependencies = []\n");
    let merged_exact_lock =
        seed_exact_lockfile(Some(&existing_exact_lock), &scalar_manifest, None).unwrap();
    let merged_exact = merged_exact_lock
        .split("[[package]]")
        .skip(1)
        .find(|entry| {
            entry
                .lines()
                .any(|line| line.trim() == "name = \"filament-exact\"")
        })
        .expect("the same-source Exact entry is retained");
    assert!(merged_exact.contains("\"ix-trace-rs\""));
    let cases = [
        (
            proof.path().to_owned(),
            String::from_utf8(seeded).unwrap(),
            None,
        ),
        (
            proof.path().join("scalar"),
            seed_exact_lockfile(None, &scalar_manifest, None).unwrap(),
            Some(scalar_manifest),
        ),
    ];
    for (directory, lock, manifest) in cases {
        if let Some(manifest) = manifest {
            fs::create_dir_all(directory.join("src")).unwrap();
            fs::write(directory.join("Cargo.toml"), manifest).unwrap();
            fs::write(directory.join("src/lib.rs"), "pub fn staged() {}\n").unwrap();
        }
        let missing_trace = remove_package_entry(&lock, "ix-trace-rs");
        assert!(!missing_trace.contains("name = \"ix-trace-rs\""));
        assert!(lock.contains("name = \"ix-trace-rs\""));
        assert!(lock.contains("tag=v0.1.3"));
        fs::write(directory.join("Cargo.lock"), missing_trace).unwrap();
        let missing_locked = cargo_metadata(&directory, &cargo_home);
        assert!(
            !missing_locked.status.success(),
            "{} unexpectedly resolved with the ix-trace-rs v0.1.3 tag entry missing; Cargo stderr: {}",
            directory.display(),
            String::from_utf8_lossy(&missing_locked.stderr),
        );
        assert!(
            String::from_utf8_lossy(&missing_locked.stderr).contains("--locked"),
            "missing ix-trace-rs v0.1.3 tag entry did not produce a locked refusal: {}",
            String::from_utf8_lossy(&missing_locked.stderr)
        );

        fs::write(directory.join("Cargo.lock"), &lock).unwrap();
        let resolved = cargo_metadata(&directory, &cargo_home);
        assert!(
            resolved.status.success(),
            "{} failed with Codegen lock seed:\n{}",
            directory.display(),
            String::from_utf8_lossy(&resolved.stderr)
        );
    }
    fs::remove_dir_all(cargo_home.parent().unwrap()).unwrap();
}

fn cargo_metadata(directory: &Path, cargo_home: &Path) -> std::process::Output {
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    Command::new(cargo)
        .args(["metadata", "--offline", "--locked", "--format-version", "1"])
        .env("CARGO_HOME", cargo_home)
        .env("CARGO_NET_OFFLINE", "true")
        .current_dir(directory)
        .output()
        .expect("cargo metadata")
}

fn remove_package_entry(lock: &str, package_name: &str) -> String {
    let mut output = lock
        .split("[[package]]")
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_owned();
    for package in lock.split("[[package]]").skip(1) {
        let name = package
            .lines()
            .filter_map(|line| line.trim().strip_prefix("name = \"")?.strip_suffix('"'))
            .next();
        if name == Some(package_name) {
            continue;
        }
        output.push_str("\n\n[[package]]");
        output.push_str(package);
    }
    output
}

fn commit_only_trace_cargo_home() -> PathBuf {
    let source = env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".cargo")))
        .expect("Cargo home is available");
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = env::temp_dir().join(format!(
        "exact-user-proof-cargo-{}-{nonce}",
        std::process::id()
    ));
    let destination = root.join("cargo-home");
    fs::create_dir_all(destination.join("git/db")).unwrap();
    let registry = env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(".cargo/registry"))
        .filter(|registry| registry.exists())
        .unwrap_or_else(|| source.join("registry"));
    symlink(registry, destination.join("registry")).unwrap();

    for entry in fs::read_dir(source.join("git/db")).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        let url = Command::new("git")
            .arg("--git-dir")
            .arg(&path)
            .args(["config", "--get", "remote.origin.url"])
            .output()
            .unwrap();
        let target = destination.join("git/db").join(entry.file_name());
        if String::from_utf8_lossy(&url.stdout).contains("ix-trace-rs") {
            copy_directory(&path, &target);
            let refs = Command::new("git")
                .arg("--git-dir")
                .arg(&target)
                .args(["for-each-ref", "--format=%(refname)"])
                .output()
                .unwrap();
            for reference in String::from_utf8_lossy(&refs.stdout)
                .lines()
                .filter(|name| name.contains("tags/"))
            {
                assert!(
                    Command::new("git")
                        .arg("--git-dir")
                        .arg(&target)
                        .args(["update-ref", "-d", reference])
                        .status()
                        .unwrap()
                        .success()
                );
            }
            let refs = Command::new("git")
                .arg("--git-dir")
                .arg(&target)
                .args(["show-ref"])
                .output()
                .unwrap();
            assert!(String::from_utf8_lossy(&refs.stdout).contains("refs/commit/"));
            assert!(!String::from_utf8_lossy(&refs.stdout).contains("tags/"));
        } else {
            symlink(path, target).unwrap();
        }
    }
    if source.join("git/checkouts").exists() {
        fs::create_dir_all(destination.join("git/checkouts")).unwrap();
        for entry in fs::read_dir(source.join("git/checkouts")).unwrap() {
            let entry = entry.unwrap();
            if entry.file_name().to_string_lossy().contains("ix-trace-rs") {
                continue;
            }
            symlink(
                entry.path(),
                destination.join("git/checkouts").join(entry.file_name()),
            )
            .unwrap();
        }
    }
    destination
}

fn copy_directory(source: &Path, destination: &Path) {
    fs::create_dir_all(destination).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let target = destination.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_directory(&entry.path(), &target);
        } else if entry.file_type().unwrap().is_file() {
            fs::copy(entry.path(), target).unwrap();
        }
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
