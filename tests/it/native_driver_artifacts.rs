//! Shared native-driver support: resolve externs from the running test's exact Cargo cohort,
//! and give each driver call its own staging directory.
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// A staging directory owned by exactly one driver call, removed on drop.
pub(super) struct Scratch(pub(super) PathBuf);

impl Scratch {
    /// Creates a new directory under `target`. Tests run on parallel threads and can read the
    /// same clock value, so a process-wide sequence number makes the name unique; the clock only
    /// keeps it apart from directories a killed earlier run left behind.
    pub(super) fn create(target: &Path, prefix: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = target.join(format!(
            "{prefix}-{}-{nanos}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(target).unwrap();
        fs::create_dir(&directory).expect("a staging directory no other driver call holds");
        Self(directory)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn dependency(name: &str) -> PathBuf {
    let executable = std::env::current_exe().expect("running integration executable");
    let profile = profile_dir(&executable);
    let deps = profile.join("deps");
    let executable_name = executable.file_stem().unwrap().to_str().unwrap();
    let hash = executable_name
        .strip_prefix("it-")
        .expect("integration test artifact hash");
    let fingerprints = profile.join(".fingerprint");
    let legacy_owner = fingerprints
        .join(format!("filament-contract-codegen-{hash}"))
        .join("test-integration-test-it.json");
    let build_owner = executable
        .parent()
        .and_then(Path::parent)
        .map(|directory| directory.join("fingerprint/test-integration-test-it.json"));
    let owner_path = [Some(legacy_owner), build_owner]
        .into_iter()
        .flatten()
        .find(|path| path.is_file())
        .expect("running test Cargo fingerprint");
    let owner: serde_json::Value =
        serde_json::from_slice(&fs::read(owner_path).expect("running test Cargo fingerprint"))
            .unwrap();
    let matches = owner["deps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|dep| dep[1].as_str() == Some(name))
        .collect::<Vec<_>>();
    let [dependency] = matches.as_slice() else {
        panic!("one direct dependency {name} in running test fingerprint");
    };
    let expected = dependency[3]
        .as_u64()
        .expect("Cargo dependency fingerprint");
    let mut fingerprint_directories: Vec<_> = if fingerprints.is_dir() {
        fs::read_dir(&fingerprints)
            .unwrap()
            .map(|directory| directory.unwrap().path())
            .collect()
    } else {
        Vec::new()
    };
    if let Ok(packages) = fs::read_dir(profile.join("build")) {
        for package in packages.flatten() {
            let Ok(builds) = fs::read_dir(package.path()) else {
                continue;
            };
            for build in builds.flatten() {
                let directory = build.path().join("fingerprint");
                if directory.is_dir() {
                    fingerprint_directories.push(directory);
                }
            }
        }
    }

    let mut artifacts = Vec::new();
    for directory in fingerprint_directories {
        let marker = directory.join(format!("lib-{name}"));
        let Ok(contents) = fs::read_to_string(&marker) else {
            continue;
        };
        let Ok(bytes) = u64::from_str_radix(contents.trim(), 16) else {
            continue;
        };
        if bytes.swap_bytes() != expected {
            continue;
        }
        let metadata: serde_json::Value =
            serde_json::from_slice(&fs::read(marker.with_extension("json")).unwrap()).unwrap();
        if metadata["rustc"] != owner["rustc"] {
            continue;
        }
        let suffix = directory
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.rsplit_once('-').map(|(_, suffix)| suffix))
            .or_else(|| {
                directory
                    .parent()
                    .and_then(Path::file_name)
                    .and_then(|name| name.to_str())
            })
            .expect("Cargo dependency fingerprint hash");
        let artifact_name = format!("lib{name}-{suffix}.rlib");
        let artifact_directory =
            if directory.file_name().and_then(|name| name.to_str()) == Some("fingerprint") {
                directory
                    .parent()
                    .expect("Cargo build fingerprint directory")
                    .join("out")
            } else {
                deps.clone()
            };
        let artifact = artifact_directory.join(artifact_name);
        if artifact.is_file() {
            artifacts.push(artifact);
        }
    }
    let [artifact] = artifacts.as_slice() else {
        panic!("one exact compiled dependency {name} for {executable_name}: {artifacts:?}");
    };
    artifact.clone()
}

/// Returns all Cargo dependency search paths for the running test's profile.
/// Cargo's build-dir layout puts each crate's artifacts in its own `out` directory.
pub(super) fn dependency_search_paths() -> Vec<PathBuf> {
    let executable = std::env::current_exe().expect("running integration executable");
    let profile = profile_dir(&executable);
    let mut paths = vec![profile.join("deps")];
    if let Ok(packages) = fs::read_dir(profile.join("build")) {
        for package in packages.flatten() {
            let Ok(builds) = fs::read_dir(package.path()) else {
                continue;
            };
            for build in builds.flatten() {
                let output = build.path().join("out");
                if output.is_dir() {
                    paths.push(output);
                }
            }
        }
    }
    paths
}

fn profile_dir(executable: &Path) -> PathBuf {
    let build = executable
        .parent()
        .filter(|directory| directory.file_name().is_some_and(|name| name == "out"))
        .and_then(Path::parent)
        .filter(|directory| {
            directory
                .join("fingerprint/test-integration-test-it.json")
                .is_file()
        })
        .and_then(Path::parent)
        .and_then(Path::parent)
        .filter(|directory| directory.file_name().is_some_and(|name| name == "build"));
    if let Some(build) = build {
        return build
            .parent()
            .expect("Cargo build profile directory")
            .to_owned();
    }
    executable
        .ancestors()
        .find(|ancestor| ancestor.join(".fingerprint").is_dir() && ancestor.join("deps").is_dir())
        .expect("Cargo profile directory for running integration executable")
        .to_owned()
}

/// Use the toolchain that compiled this test, rather than a changed ambient default.
pub(super) fn compiler(command: &mut std::process::Command) {
    let Some(toolchain) = option_env!("RUSTUP_TOOLCHAIN") else {
        panic!("native driver requires the running test's recorded rustup toolchain");
    };
    command.env("RUSTUP_TOOLCHAIN", toolchain);
}
