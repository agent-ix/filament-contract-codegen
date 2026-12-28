// SPDX-License-Identifier: AGPL-3.0-or-later
//! Confined comparison inputs for ordinary Rust from sealed Cargo packages.
//!
//! The capture records the compilation it ran under its fixed local profile.
//! Production proof use requires the Driver's admitted build identity and the
//! Verus artifact producer's authenticated erasure of the exact verifier input.

mod installation;

use std::{
    collections::BTreeSet,
    ffi::OsString,
    num::{NonZeroU64, NonZeroUsize},
    path::{Component, Path},
    time::{Duration, Instant},
};

use filament_exact::{Cancel, CancelCause};
use filament_process_runner::process::{
    run_bounded_process_until, ProcessError, ProcessLimits, ProcessOutcome, ProcessRequest,
};
use ix_trace_rs::implements;
use serde_json::Value;

use crate::{SnapshotDigest, SnapshotError, UserSourceSnapshot};
use installation::Installation;

const TARGET: &str = "x86_64-unknown-linux-gnu";
const SOURCE: &str = "/source";
const CARGO: &str = "/toolchain/bin/cargo";
const RUSTC: &str = "/toolchain/bin/rustc";
const OUTPUT_LIMIT: NonZeroUsize = NonZeroUsize::new(32 * 1024 * 1024).unwrap();
const MEMORY_LIMIT: NonZeroU64 = NonZeroU64::new(16_000_000_000).unwrap();

/// Caller-owned limits shared by both compilations and all compiler queries.
#[derive(Clone, Copy)]
pub struct CaptureLimits<'a> {
    /// Absolute request deadline.
    pub deadline: Instant,
    /// Hard aggregate memory budget for each compiler process tree.
    pub memory: NonZeroU64,
    /// The original request cancellation handle.
    pub cancel: &'a Cancel,
}

/// Why ordinary Rust evidence could not be captured.
#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    /// Source staging or integrity failed.
    #[error(transparent)]
    Source(#[from] SnapshotError),
    /// The selected compilation installation could not be pinned.
    #[error("compiler installation: {0}")]
    Installation(#[source] std::io::Error),
    /// The selected compilation installation changed during capture.
    #[error("compiler installation changed during capture")]
    InstallationChanged,
    /// Cargo needs a lockfile in the sealed directory.
    #[error("sealed compiler input requires Cargo.lock")]
    MissingLock,
    /// The package supplies configuration outside the fixed capture profile.
    #[error("sealed compiler input contains .cargo configuration")]
    CargoConfiguration,
    /// Cargo did not report a complete, package-local dependency graph.
    #[error("dependency closure: {0}")]
    Dependency(String),
    /// Cargo could not resolve the locked graph in the sealed offline input.
    #[error("cannot resolve the sealed offline Cargo dependency closure: {0}")]
    DependencyResolution(String),
    /// A dependency has an expansion or build input this capture cannot establish.
    #[error("uncaptured build or procedural macro inputs for {0}")]
    GeneratedInput(String),
    /// Compiler introspection changed the typed executable body.
    #[error("compiler introspection did not preserve ordinary typed MIR")]
    ExpansionProfile,
    /// The confined process mechanism failed.
    #[error(transparent)]
    Process(#[from] ProcessError),
    /// A compiler process stopped before producing complete evidence.
    #[error("{phase} did not complete: {outcome:?}")]
    Stopped {
        /// Failed capture phase.
        phase: &'static str,
        /// Bounded process stop.
        outcome: ProcessOutcome,
    },
    /// The caller's request was cancelled during capture.
    #[error("compiler capture cancelled: {0:?}")]
    Cancelled(CancelCause),
    /// The compiler or Cargo returned no successful evidence for the phase.
    #[error("{phase} failed: {detail}")]
    Tool {
        /// Failed capture phase.
        phase: &'static str,
        /// Bounded tool diagnostics.
        detail: String,
    },
}

/// Exact identities of the pinned native compilation installation.
#[derive(Debug)]
pub struct CompilerIdentity {
    /// Cargo version output.
    pub cargo: String,
    /// Rust compiler version output, including commit and host.
    pub rustc: String,
    /// Target that Cargo built.
    pub target: &'static str,
    /// Digest of the mounted executables, sysroot and runtime library bytes.
    pub files_sha256: [u8; 32],
}

/// The ordinary compiler's observations for one sealed library.
#[derive(Debug)]
pub struct CompilerCapture {
    graph: Value,
    manifest: Vec<u8>,
    lock: Vec<u8>,
    dependency_source_mount: Option<SnapshotDigest>,
    expanded: String,
    hir: String,
    mir: String,
}

impl CompilerCapture {
    /// Cargo's full graph and the source mount accessible to local dependencies match.
    pub fn same_dependencies(&self, other: &Self) -> bool {
        self.graph == other.graph
            && self.manifest == other.manifest
            && self.lock == other.lock
            && self.dependency_source_mount == other.dependency_source_mount
    }

    /// rustc's ordinary expanded compilation unit.
    pub fn expanded(&self) -> &str {
        &self.expanded
    }

    /// rustc's HIR owner tree for the ordinary compilation unit.
    pub fn hir(&self) -> &str {
        &self.hir
    }

    /// Typed MIR for the entire ordinary compilation unit matches.
    pub fn same_mir(&self, other: &Self) -> bool {
        self.mir == other.mir
    }
}

/// Two diagnostic compiler captures kept with their sealed input snapshots.
#[derive(Debug)]
pub struct CapturedCompilations<'a> {
    ordinary_source: &'a UserSourceSnapshot,
    candidate_source: &'a UserSourceSnapshot,
    ordinary: CompilerCapture,
    candidate: CompilerCapture,
    installation: CompilerIdentity,
}

impl<'a> CapturedCompilations<'a> {
    /// Reference sealed library package.
    pub fn ordinary_source(&self) -> &'a UserSourceSnapshot {
        self.ordinary_source
    }

    /// Sealed ordinary Rust package supplied as a candidate erasure.
    pub fn candidate_source(&self) -> &'a UserSourceSnapshot {
        self.candidate_source
    }

    /// Observations from the reference package.
    pub fn ordinary(&self) -> &CompilerCapture {
        &self.ordinary
    }

    /// Observations from the candidate package.
    pub fn candidate(&self) -> &CompilerCapture {
        &self.candidate
    }

    /// Exact toolchain used for both observations.
    pub fn installation(&self) -> &CompilerIdentity {
        &self.installation
    }
}

/// Capture two sealed Rust packages using a single selected Rust installation.
///
/// The installation directory is the sysroot containing actual Cargo and rustc
/// binaries. A proof consumer needs two further producer inputs: the Driver's
/// admitted build and dependency inputs, and the Verus artifact producer's
/// authenticated erasure of the verifier's exact artifact.
#[implements("FR-059-AC-12", "FR-059-AC-13")]
pub fn capture_compilations<'a>(
    ordinary: &'a UserSourceSnapshot,
    candidate: &'a UserSourceSnapshot,
    toolchain: &Path,
    limits: CaptureLimits<'_>,
) -> Result<CapturedCompilations<'a>, CaptureError> {
    let limits = CaptureLimits {
        deadline: limits
            .deadline
            .min(Instant::now() + Duration::from_secs(300)),
        memory: limits.memory.min(MEMORY_LIMIT),
        ..limits
    };
    check_limits(limits, "source integrity")?;
    validate(ordinary)?;
    validate(candidate)?;
    let install = Installation::read(toolchain).map_err(CaptureError::Installation)?;
    let files_sha256 = install.fingerprint(limits)?;
    let cargo = install.run(ordinary, limits, "Cargo version", CARGO, &["-vV"], false)?;
    let rustc = install.run(ordinary, limits, "rustc version", RUSTC, &["-vV"], false)?;
    if !rustc
        .lines()
        .any(|line| line.strip_prefix("host: ") == Some(TARGET))
    {
        return Err(CaptureError::Dependency(format!(
            "unsupported compiler host for {TARGET}"
        )));
    }
    let ordinary_capture = capture(ordinary, &install, limits)?;
    let candidate_capture = capture(candidate, &install, limits)?;
    let after = Installation::read(toolchain).map_err(CaptureError::Installation)?;
    if after.fingerprint(limits)? != files_sha256 {
        return Err(CaptureError::InstallationChanged);
    }
    validate(ordinary)?;
    validate(candidate)?;
    check_limits(limits, "source integrity")?;
    Ok(CapturedCompilations {
        ordinary_source: ordinary,
        candidate_source: candidate,
        ordinary: ordinary_capture,
        candidate: candidate_capture,
        installation: CompilerIdentity {
            cargo,
            rustc,
            target: TARGET,
            files_sha256,
        },
    })
}

fn check_limits(limits: CaptureLimits<'_>, phase: &'static str) -> Result<(), CaptureError> {
    if let Some(cause) = limits.cancel.cause() {
        return Err(CaptureError::Cancelled(cause));
    }
    if Instant::now() >= limits.deadline {
        return Err(CaptureError::Stopped {
            phase,
            outcome: ProcessOutcome::TimedOut,
        });
    }
    Ok(())
}

fn validate(source: &UserSourceSnapshot) -> Result<(), CaptureError> {
    source.verify()?;
    if source.lockfile().is_none() {
        return Err(CaptureError::MissingLock);
    }
    if source.directory().join(".cargo").exists() {
        return Err(CaptureError::CargoConfiguration);
    }
    Ok(())
}

fn capture(
    source: &UserSourceSnapshot,
    install: &Installation,
    limits: CaptureLimits<'_>,
) -> Result<CompilerCapture, CaptureError> {
    let run = |phase, args: &[&str], bootstrap| {
        install.run(source, limits, phase, CARGO, args, bootstrap)
    };
    let metadata = run(
        "Cargo dependency closure",
        &[
            "metadata",
            "--offline",
            "--locked",
            "--format-version",
            "1",
            "--filter-platform",
            TARGET,
        ],
        false,
    )
    .map_err(|error| match error {
        CaptureError::Tool { detail, .. } => CaptureError::DependencyResolution(detail),
        other => other,
    })?;
    let graph: Value = serde_json::from_str(&metadata)
        .map_err(|error| CaptureError::Dependency(error.to_string()))?;
    let dependency_source_mount = dependency_inputs(&graph, source)?;
    let manifest = std::fs::read(source.directory().join("Cargo.toml"))
        .map_err(|error| CaptureError::Dependency(error.to_string()))?;
    let lock = source.lockfile().ok_or(CaptureError::MissingLock)?.to_vec();
    let capture = |phase, format| {
        run(
            phase,
            &[
                "rustc",
                "--offline",
                "--locked",
                "--lib",
                "--target",
                TARGET,
                "-j",
                "4",
                "--",
                format,
            ],
            true,
        )
    };
    let mir = run(
        "ordinary typed MIR",
        &[
            "rustc",
            "--offline",
            "--locked",
            "--lib",
            "--target",
            TARGET,
            "-j",
            "4",
            "--",
            "--emit=mir=/proc/self/fd/1",
        ],
        false,
    )?;
    let expanded = capture("rustc expansion", "-Zunpretty=expanded")?;
    let hir = capture("rustc item identities", "-Zunpretty=hir-tree")?;
    // rustc's stable path does not enable the introspection environment that
    // expanded/HIR require. Refuse if that environment changes executable Rust.
    let inspected_mir = capture("rustc introspection MIR", "-Zunpretty=mir")?;
    if mir.is_empty() || mir != inspected_mir {
        return Err(CaptureError::ExpansionProfile);
    }
    Ok(CompilerCapture {
        graph,
        manifest,
        lock,
        dependency_source_mount,
        expanded,
        hir,
        mir,
    })
}

fn dependency_inputs(
    graph: &Value,
    source: &UserSourceSnapshot,
) -> Result<Option<SnapshotDigest>, CaptureError> {
    let malformed = || CaptureError::Dependency("incomplete Cargo metadata".to_owned());
    let root = graph["resolve"]["root"].as_str().ok_or_else(malformed)?;
    let packages = graph["packages"].as_array().ok_or_else(malformed)?;
    let members = graph["workspace_members"]
        .as_array()
        .ok_or_else(malformed)?;
    if members.len() != 1 || members[0].as_str() != Some(root) {
        return Err(CaptureError::Dependency(
            "expected one workspace member".to_owned(),
        ));
    }
    let mut admitted = BTreeSet::new();
    for package in packages {
        let id = package["id"].as_str().ok_or_else(malformed)?;
        let manifest = package["manifest_path"].as_str().ok_or_else(malformed)?;
        let targets = package["targets"].as_array().ok_or_else(malformed)?;
        if targets.iter().any(has_uncaptured_target) || !package["links"].is_null() {
            return Err(CaptureError::GeneratedInput(id.to_owned()));
        }
        Path::new(manifest)
            .strip_prefix(SOURCE)
            .ok()
            .filter(|path| {
                path.components()
                    .all(|part| matches!(part, Component::Normal(_)))
            })
            .and_then(Path::parent)
            .filter(|directory| {
                package["source"].is_null() && (directory.as_os_str().is_empty() == (root == id))
            })
            .ok_or_else(|| {
                CaptureError::Dependency(format!("package outside captured input: {id}"))
            })?;
        if !admitted.insert(id) {
            return Err(malformed());
        }
    }
    let resolved = graph["resolve"]["nodes"].as_array().ok_or_else(malformed)?;
    if !admitted.contains(root)
        || resolved.len() != admitted.len()
        || resolved
            .iter()
            .map(|node| node["id"].as_str())
            .collect::<Option<BTreeSet<_>>>()
            .as_ref()
            != Some(&admitted)
    {
        return Err(malformed());
    }
    // rustc can read sibling and root-package source files through this mount,
    // for example through include_bytes!. Seal the whole visible input tree.
    Ok((admitted.len() > 1).then(|| source.digest()))
}

fn has_uncaptured_target(target: &Value) -> bool {
    target["kind"].as_array().is_none_or(|kinds| {
        kinds
            .iter()
            .any(|kind| matches!(kind.as_str(), None | Some("custom-build" | "proc-macro")))
    })
}

fn run_bwrap(
    arguments: Vec<OsString>,
    limits: CaptureLimits<'_>,
    phase: &'static str,
) -> Result<String, CaptureError> {
    let run = run_bounded_process_until(
        ProcessRequest {
            executable: "/usr/bin/bwrap".into(),
            arguments,
            stdin: Vec::new(),
            limits: ProcessLimits {
                input_bytes: NonZeroUsize::MIN,
                wall_clock: limits.deadline.saturating_duration_since(Instant::now()),
                output_bytes: OUTPUT_LIMIT,
                memory_bytes: Some(limits.memory),
            },
            cancel: limits.cancel.clone(),
        },
        limits.deadline,
    )?;
    match run.outcome {
        ProcessOutcome::Completed { success: true, .. } => run
            .stdout
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .ok_or_else(|| CaptureError::Tool {
                phase,
                detail: "missing or invalid UTF-8 stdout".to_owned(),
            }),
        ProcessOutcome::Completed { .. } => Err(CaptureError::Tool {
            phase,
            detail: String::from_utf8_lossy(run.stderr.as_deref().unwrap_or_default()).into_owned(),
        }),
        ProcessOutcome::Cancelled { source } => Err(CaptureError::Cancelled(source)),
        outcome => Err(CaptureError::Stopped { phase, outcome }),
    }
}
