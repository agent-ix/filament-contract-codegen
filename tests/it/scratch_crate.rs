//! Scratch crates the tests compile generated code in.
//!
//! Every such crate names the runtime with the spelling an emitted manifest carries
//! (`filament_contract_codegen::RUNTIME_DEPENDENCY_SOURCE`, one place) and is seeded with this
//! repository's own `Cargo.lock`, so the runtime it compiles against is the commit CG's lock
//! records and not whatever `main` the machine's shared git cache last fetched.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    process::Command,
    sync::{Mutex, MutexGuard, PoisonError},
    thread::ThreadId,
};

use filament_contract_codegen::RUNTIME_DEPENDENCY_SOURCE;

static AGREEMENT_BUILD: Mutex<()> = Mutex::new(());

/// Reuse this integration binary's target artifacts for generated native agreements.
pub(crate) fn agreement_target() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR"))
        .parent()
        .expect("Cargo scratch directory belongs to the target directory")
        .to_path_buf()
}

/// Keep compilation and execution together: Cargo releases its build lock before a
/// test runs, when another child could otherwise replace the executable.
///
/// The lock serializes processes and guards no data, so a test that fails while holding it
/// leaves nothing inconsistent: the next holder takes the poisoned lock instead of failing
/// with an error that hides which test broke.
pub(crate) fn lock_agreement_build() -> MutexGuard<'static, ()> {
    AGREEMENT_BUILD
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// The `filament-contract-runtime` dependency line of a scratch manifest, with `features`.
pub(crate) fn runtime_dependency(features: &[&str]) -> String {
    if features.is_empty() {
        return format!("filament-contract-runtime = {{ {RUNTIME_DEPENDENCY_SOURCE} }}");
    }
    let features = features
        .iter()
        .map(|feature| format!("\"{feature}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "filament-contract-runtime = {{ {RUNTIME_DEPENDENCY_SOURCE}, features = [{features}] }}"
    )
}

/// `manifest` with its `[package]` name suffixed by `label`.
///
/// Cargo names a test executable and its fingerprint after the package, so scratch crates that
/// share a package name in the shared target directory can run one another's stale executable.
/// Helpers that serve several labels with one manifest text name each crate after its label.
pub(crate) fn per_label_package(manifest: &str, label: &str) -> String {
    let mut in_package = false;
    let mut renamed = 0;
    let lines = manifest
        .lines()
        .map(|line| {
            let trimmed = line.trim();
            if trimmed.starts_with('[') {
                in_package = trimmed == "[package]";
            }
            if in_package && renamed == 0 && trimmed.starts_with("name") {
                if let Some((_, value)) = trimmed.split_once('=') {
                    let name = value.trim().trim_matches('"');
                    renamed += 1;
                    return format!("name = \"{name}-{label}\"");
                }
            }
            line.to_owned()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        renamed, 1,
        "the manifest names its package once: {manifest}"
    );
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

/// Whether a `cargo test` run executed at least one test. A run whose stale or filtered
/// executable selected nothing exits 0 with `running 0 tests`, which checked nothing.
pub(crate) fn tests_ran(output: &str) -> bool {
    output
        .lines()
        .filter_map(|line| line.trim().strip_prefix("test result: ok. "))
        .any(|rest| {
            rest.split_whitespace()
                .next()
                .and_then(|count| count.parse::<u64>().ok())
                .is_some_and(|count| count > 0)
        })
}

/// Copies this repository's `Cargo.lock` beside the manifest in `directory`.
pub(crate) fn seed_lock(directory: &Path) {
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.lock"),
        directory.join("Cargo.lock"),
    )
    .expect("seed the scratch crate's lockfile");
}

/// Adapt the seeded lock to the scratch package offline, retaining the root's Git sources.
/// The following build or test can then require `--locked --offline`.
pub(crate) fn resolve_seeded_lock(directory: &Path) -> serde_json::Value {
    resolve_seeded_lock_with_git_source(directory, None)
}

/// Resolve a scratch crate with one explicitly admitted immutable source outside the root lock.
/// Only an explicit additional source permits Cargo to fetch dependencies.
pub(crate) fn resolve_seeded_lock_with_git_source(
    directory: &Path,
    additional_source: Option<&str>,
) -> serde_json::Value {
    seed_lock(directory);
    let mut command = Command::new(env!("CARGO"));
    command.args(["metadata", "--format-version", "1"]);
    if additional_source.is_none() {
        command.arg("--offline");
    }
    let output = command
        .env("CARGO_TARGET_DIR", directory.join("target"))
        .current_dir(directory)
        .output()
        .expect("adapt the seeded scratch lock");
    assert!(
        output.status.success(),
        "seeded scratch metadata failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("scratch metadata JSON");
    let root_lock = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.lock"))
        .expect("read the root lock");
    let locked_sources: BTreeSet<String> = root_lock
        .lines()
        .filter_map(|line| line.strip_prefix("source = \"")?.strip_suffix('"'))
        .map(|source| source.replace("%2F", "/"))
        .collect();
    for package in metadata["packages"].as_array().expect("metadata packages") {
        if let Some(source) = package["source"]
            .as_str()
            .filter(|source| source.starts_with("git+"))
        {
            let source = source.replace("%2F", "/");
            assert!(
                locked_sources.contains(&source) || additional_source == Some(source.as_str()),
                "scratch package {} changed the root Git source: {source}",
                package["name"]
            );
        }
    }
    metadata
}

/// Writes `manifest` as the `Cargo.toml` of `directory` and seeds the lock beside it.
pub(crate) fn write_manifest(directory: &Path, manifest: &str) {
    fs::write(directory.join("Cargo.toml"), manifest).expect("write the scratch manifest");
    seed_lock(directory);
}

/// The prefixes held right now, each with the thread that holds it. A thread asking for a
/// prefix it already holds would wait on its own lock forever, so that is refused up front.
static HELD: Mutex<BTreeMap<PathBuf, ThreadId>> = Mutex::new(BTreeMap::new());

/// Scratch crate directory at a stable path under the Cargo target directory.
///
/// A run killed before `Drop` leaves its directory behind; the next run claims the same
/// path and clears it, and `cargo clean` removes it with the rest of the target directory.
/// An exclusive advisory lock on a sibling file is held for the value's lifetime, so a
/// concurrent run waits instead of clearing a live directory, and the kernel releases the
/// lock when a run dies, which marks its directory as reclaimable. A thread that asks for a
/// prefix it still holds panics naming the prefix: each live directory of one thread needs
/// its own prefix.
pub(crate) struct TemporaryDirectory {
    pub(crate) path: PathBuf,
    _lock: fs::File,
}

impl TemporaryDirectory {
    pub(crate) fn new(prefix: &str) -> Self {
        Self::in_directory(Path::new(env!("CARGO_TARGET_TMPDIR")), prefix)
    }

    fn in_directory(base: &Path, prefix: &str) -> Self {
        fs::create_dir_all(base).unwrap();
        let path = base.join(prefix);
        let lock_path = base.join(format!("{prefix}.lock"));
        let me = std::thread::current().id();
        if HELD.lock().unwrap().get(&path) == Some(&me) {
            panic!(
                "scratch prefix `{prefix}` is already held by this thread; \
                 a second live directory needs its own prefix ({})",
                lock_path.display()
            );
        }
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_path)
            .unwrap();
        match lock.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => {
                eprintln!("waiting for the scratch lock {}", lock_path.display());
                lock.lock().unwrap();
            }
            Err(fs::TryLockError::Error(error)) => {
                panic!("locking {}: {error}", lock_path.display())
            }
        }
        HELD.lock().unwrap().insert(path.clone(), me);
        match fs::remove_dir_all(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => panic!(
                "clearing stale scratch directory {}: {error}",
                path.display()
            ),
        }
        fs::create_dir_all(path.join("src")).unwrap();
        Self { path, _lock: lock }
    }
}

impl Drop for TemporaryDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
        HELD.lock().unwrap().remove(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::{runtime_dependency, write_manifest};

    #[test]
    fn scratch_directory_lives_under_target_tmpdir() {
        let scratch = super::TemporaryDirectory::new("filament-bound-populations-location");
        assert!(
            scratch.path.starts_with(env!("CARGO_TARGET_TMPDIR")),
            "{} is outside the target directory",
            scratch.path.display()
        );
        assert!(!scratch.path.starts_with(std::env::temp_dir()));
    }

    #[test]
    fn scratch_directory_reclaims_leftover_from_dead_run() {
        let base = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
        let leftover = base.join("filament-bound-populations-reclaim");
        std::fs::create_dir_all(leftover.join("target")).unwrap();
        std::fs::write(leftover.join("target/stale"), "x").unwrap();
        let scratch =
            super::TemporaryDirectory::in_directory(base, "filament-bound-populations-reclaim");
        assert_eq!(scratch.path, leftover);
        assert!(!leftover.join("target/stale").exists());
        assert!(leftover.join("src").is_dir());
    }

    #[test]
    fn scratch_directory_is_locked_while_live() {
        let base = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
        let scratch =
            super::TemporaryDirectory::in_directory(base, "filament-bound-populations-live");
        let probe = std::fs::File::open(base.join("filament-bound-populations-live.lock")).unwrap();
        assert!(matches!(
            probe.try_lock(),
            Err(std::fs::TryLockError::WouldBlock)
        ));
        drop(scratch);
        // A child forked by a concurrent test can briefly hold a duplicate of the descriptor
        // until it execs, so the release is awaited rather than assumed instantaneous.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while probe.try_lock().is_err() {
            assert!(
                std::time::Instant::now() < deadline,
                "the lock is released once the directory drops"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn dropping_the_directory_removes_it() {
        let scratch = super::TemporaryDirectory::new("filament-scratch-drop");
        let path = scratch.path.clone();
        assert!(path.is_dir());
        drop(scratch);
        assert!(!path.exists());
    }

    #[test]
    fn a_waiting_thread_proceeds_after_the_holder_drops() {
        let base = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
        let holder = super::TemporaryDirectory::in_directory(base, "filament-scratch-wait");
        let marker = holder.path.join("holder");
        std::fs::write(&marker, "x").unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        let waiter = std::thread::spawn(move || {
            let scratch = super::TemporaryDirectory::in_directory(
                std::path::Path::new(env!("CARGO_TARGET_TMPDIR")),
                "filament-scratch-wait",
            );
            sender.send(scratch.path.join("holder").exists()).unwrap();
        });
        assert!(
            receiver
                .recv_timeout(std::time::Duration::from_millis(300))
                .is_err(),
            "the waiter must block while the holder is live"
        );
        drop(holder);
        let saw_holder_file = receiver
            .recv_timeout(std::time::Duration::from_secs(30))
            .expect("the waiter proceeds once the holder drops");
        assert!(
            !saw_holder_file,
            "the waiter starts from a cleared directory"
        );
        waiter.join().unwrap();
    }

    #[test]
    #[should_panic(expected = "scratch prefix `filament-scratch-reentrant` is already held")]
    fn reacquiring_a_held_prefix_on_one_thread_panics_naming_it() {
        let _first = super::TemporaryDirectory::new("filament-scratch-reentrant");
        let _second = super::TemporaryDirectory::new("filament-scratch-reentrant");
    }

    /// The `source` of the `filament-contract-runtime` entry in `lock`.
    fn locked_runtime_source(lock: &str) -> String {
        let block = lock
            .split("[[package]]")
            .find(|block| block.contains("name = \"filament-contract-runtime\""))
            .expect("CG's lock names the runtime");
        block
            .lines()
            .find_map(|line| line.strip_prefix("source = \""))
            .and_then(|rest| rest.strip_suffix('"'))
            .expect("the runtime entry has a source")
            // The lock percent-encodes the branch name; `cargo metadata` does not.
            .replace("%2F", "/")
    }

    /// Architecture evidence: AD-004 L-11.
    #[test]
    fn a_scratch_crate_resolves_the_runtime_commit_cg_locks() {
        let scratch = super::TemporaryDirectory::new("filament-codegen-scratch-lock");
        let directory = scratch.path.clone();
        std::fs::write(directory.join("src/lib.rs"), "").unwrap();
        write_manifest(
            &directory,
            &format!(
                "[package]\nname = \"scratch-lock-probe\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[dependencies]\n{}\n\n[workspace]\n",
                runtime_dependency(&[])
            ),
        );
        let scratch_probe_cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let output = Command::new(scratch_probe_cargo)
            .args(["metadata", "--offline", "--format-version", "1"])
            .current_dir(&directory)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let metadata: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let resolved = metadata["packages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|package| package["name"] == "filament-contract-runtime")
            .expect("the scratch crate depends on the runtime")["source"]
            .as_str()
            .unwrap()
            .to_owned();
        let lock = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.lock"),
        )
        .unwrap();
        assert_eq!(resolved, locked_runtime_source(&lock));
    }
}
