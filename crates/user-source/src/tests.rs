// SPDX-License-Identifier: AGPL-3.0-or-later

use std::{
    fs,
    net::TcpListener,
    os::unix::{
        fs::{symlink, PermissionsExt},
        net::UnixListener,
    },
    path::Path,
    process::Command,
};

use ix_trace_rs::trace;
use tempfile::TempDir;

use crate::{
    create_confined_launcher, tree::MAX_BYTES, ConfinedLauncherCode, SnapshotCode,
    UserSourceSnapshot,
};

const MANIFEST: &str = "[package]\nname = 'user-package'\nversion = '0.1.0'\nedition = '2024'\n\
                       [lib]\nname = 'different_lib'\npath = 'implementation/root.rs'\n";
const SOURCE: &[u8] = b"pub fn answer() -> u8 { 42 }\n";
const LOCK: &[u8] = b"version = 4\n\n[[package]]\nname = \"user-package\"\nversion = \"0.1.0\"\n";

fn package(manifest: &str, relative: &str) -> TempDir {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join(relative);
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::write(&source, SOURCE).unwrap();
    fs::write(temp.path().join("Cargo.toml"), manifest).unwrap();
    temp
}

fn capture(root: &Path) -> UserSourceSnapshot {
    UserSourceSnapshot::capture(&root.join("Cargo.toml")).unwrap()
}

fn assert_refusal(root: &Path, code: SnapshotCode) {
    let refused = UserSourceSnapshot::capture(&root.join("Cargo.toml")).unwrap_err();
    assert_eq!(refused.code, code, "{refused:?}");
}

#[trace("FR-017-AC-72", "TC-027")]
#[test]
fn capture_preserves_bytes_edition_and_user_permissions() {
    let original = package(MANIFEST, "implementation/root.rs");
    let original = original.path();
    let source = original.join("implementation/root.rs");
    fs::set_permissions(&source, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(original.join("Cargo.lock"), LOCK).unwrap();
    fs::create_dir(original.join("target")).unwrap();
    fs::write(original.join("target/output"), b"build output").unwrap();

    let snapshot = capture(original);
    let copied = snapshot.directory().to_owned();
    assert!(!copied.starts_with(original));
    assert_eq!(snapshot.package_name(), "user-package");
    assert_eq!(snapshot.edition(), "2024");
    assert_eq!(snapshot.lockfile(), Some(LOCK));
    assert_eq!(
        fs::read(copied.join("Cargo.toml")).unwrap(),
        MANIFEST.as_bytes()
    );
    assert_eq!(fs::read(copied.join("Cargo.lock")).unwrap(), LOCK);
    assert_eq!(
        fs::read(copied.join("implementation/root.rs")).unwrap(),
        SOURCE
    );
    assert!(!copied.join("target").exists());
    for (path, mode) in [
        ("", 0o500),
        ("implementation", 0o500),
        ("implementation/root.rs", 0o400),
    ] {
        assert_eq!(
            fs::metadata(copied.join(path))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            mode
        );
    }
    assert_eq!(
        fs::metadata(&source).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(fs::read(&source).unwrap(), SOURCE);
    assert_eq!(fs::read(original.join("Cargo.lock")).unwrap(), LOCK);
    assert_eq!(
        fs::read(original.join("target/output")).unwrap(),
        b"build output"
    );
    fs::write(&source, b"new original").unwrap();
    assert_eq!(
        fs::read(copied.join("implementation/root.rs")).unwrap(),
        SOURCE
    );
    snapshot.verify().unwrap();
    drop(snapshot);
    assert!(!copied.exists());
    assert_eq!(fs::read(source).unwrap(), b"new original");
}

#[trace("FR-017-AC-75", "TC-027")]
#[test]
fn confined_user_proof_writes_only_to_staging_and_cannot_reach_network() {
    let root = tempfile::tempdir().unwrap();
    let proof = root.path().join("proof");
    let target = proof.join("target");
    fs::create_dir_all(&target).unwrap();
    fs::create_dir(proof.join("src")).unwrap();
    fs::write(
        proof.join("Cargo.toml"),
        "[package]\nname = 'confined-proof-test'\nversion = '0.0.0'\nedition = '2021'\nbuild = 'build.rs'\n",
    )
    .unwrap();
    fs::write(proof.join("src/lib.rs"), "pub fn proof() {}\n").unwrap();
    fs::write(
        proof.join("build.rs"),
        "fn main() {\n    match std::fs::write(\"../outside-sentinel\", b\"escaped\") {\n        Ok(()) => panic!(\"outside write succeeded\"),\n        Err(_) => {\n            let marker = std::env::var(\"BOUNDARY_MARKER\").unwrap();\n            std::fs::write(marker, b\"ran\").unwrap();\n        }\n    }\n}\n",
    )
    .unwrap();

    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let marker = target.join("build-script-ran");
    let launcher = match create_confined_launcher(&proof, &target, Path::new(&cargo)) {
        Ok(launcher) => launcher,
        Err(error) if error.code == ConfinedLauncherCode::UnsupportedPlatform => return,
        Err(error) => panic!("could not establish user-proof boundary: {error}"),
    };

    let write = Command::new(&launcher)
        .args(["build", "--offline", "--target-dir"])
        .arg(&target)
        .current_dir(&proof)
        .env_remove("RUSTC_WRAPPER")
        .env("BOUNDARY_MARKER", &marker)
        .output()
        .unwrap();
    assert!(
        write.status.success(),
        "isolated Cargo build must succeed: {}",
        String::from_utf8_lossy(&write.stderr)
    );
    assert!(
        fs::read(&marker).is_ok_and(|contents| contents == b"ran"),
        "build script must run and write its marker beneath target"
    );
    assert!(
        !root.path().join("outside-sentinel").exists(),
        "Cargo build script must not write beside the staged crate"
    );

    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let network_launcher = create_confined_launcher(&proof, &target, Path::new("/bin/bash"))
        .expect("the already admitted boundary can launch the network control");
    let network = Command::new(&network_launcher)
        .args(["-c", &format!("echo reachable > /dev/tcp/127.0.0.1/{port}")])
        .status()
        .unwrap();
    assert!(!network.success(), "network access must be unavailable");
    assert!(
        listener.accept().is_err(),
        "the host listener must receive no connection"
    );
}

#[trace("FR-017-AC-72", "TC-027")]
#[test]
fn paths_and_bytes_determine_the_digest_independently() {
    let first = package(MANIFEST, "implementation/root.rs");
    let second = package(MANIFEST, "implementation/root.rs");
    let first = first.path();
    let second = second.path();
    for (root, file_names) in [(first, ["a", "b"]), (second, ["b", "a"])] {
        for name in file_names {
            fs::write(root.join(name), name).unwrap();
        }
    }
    let baseline = capture(first).digest();
    assert_eq!(baseline, capture(second).digest());
    fs::rename(second.join("a"), second.join("c")).unwrap();
    assert_ne!(baseline, capture(second).digest());
    fs::rename(second.join("c"), second.join("a")).unwrap();
    fs::write(second.join("a"), b"c").unwrap();
    assert_ne!(baseline, capture(second).digest());
}

#[trace("FR-017-AC-72", "FR-017-AC-73", "TC-027")]
#[test]
fn implicit_library_and_edition_keep_a_closed_path_dependency() {
    let fixture = package(
        "[package]\nname = 'user-package'\n[dependencies]\nhelper = { path = 'helper' }\n",
        "src/lib.rs",
    );
    let helper = fixture.path().join("helper");
    fs::create_dir_all(helper.join("src")).unwrap();
    fs::write(helper.join("Cargo.toml"), "[package]\nname = 'helper'\n").unwrap();
    fs::write(helper.join("src/lib.rs"), SOURCE).unwrap();
    let snapshot = capture(fixture.path());
    assert_eq!(snapshot.edition(), "2015");
    assert_eq!(snapshot.lockfile(), None);
    assert_eq!(
        fs::read(snapshot.directory().join("helper/src/lib.rs")).unwrap(),
        SOURCE
    );

    fs::write(helper.join("Cargo.toml"), "[package]\nname = 'helper'\n[target.'cfg(unix)'.dependencies]\nexternal = { path = '../../another-package' }\n").unwrap();
    assert_refusal(fixture.path(), SnapshotCode::ExternalInput);
}

#[trace("FR-017-AC-73", "TC-027")]
#[test]
fn rejects_bad_manifests_libraries_and_workspace_paths_by_code() {
    let manifest = format!("{MANIFEST}crate-type = ['cdylib']\n");
    for (input, source, reason) in [
        ("[package".to_owned(), "src/lib.rs", SnapshotCode::Manifest),
        (
            MANIFEST.to_owned(),
            "src/main.rs",
            SnapshotCode::LibraryTarget,
        ),
        (
            manifest,
            "implementation/root.rs",
            SnapshotCode::LibraryTarget,
        ),
        (
            "[package]\nname = 'member'\nedition.workspace = true\n".to_owned(),
            "src/lib.rs",
            SnapshotCode::ExternalInput,
        ),
    ] {
        let fixture = package(&input, source);
        assert_refusal(fixture.path(), reason);
    }
    let missing = tempfile::tempdir().unwrap();
    assert_refusal(missing.path(), SnapshotCode::Manifest);
}

#[trace("FR-017-AC-73", "TC-027")]
#[test]
fn refuses_symlinks_and_special_files_without_following_them() {
    let fixture = package(MANIFEST, "implementation/root.rs");
    let outside = tempfile::tempdir().unwrap();
    let link = fixture.path().join("link");
    symlink(outside.path(), &link).unwrap();
    assert_refusal(fixture.path(), SnapshotCode::UnsafeEntry);
    fs::remove_file(&link).unwrap();
    let _socket = UnixListener::bind(fixture.path().join("socket")).unwrap();
    assert_refusal(fixture.path(), SnapshotCode::UnsafeEntry);
}

#[trace("FR-017-AC-73", "TC-027")]
#[test]
fn refuses_a_file_past_the_byte_limit() {
    let fixture = package(MANIFEST, "implementation/root.rs");
    let oversized = fs::File::create(fixture.path().join("data")).unwrap();
    oversized.set_len(MAX_BYTES + 1).unwrap();
    assert_refusal(fixture.path(), SnapshotCode::Limit);
}
