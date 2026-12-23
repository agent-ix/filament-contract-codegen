//! Same-invocation generation, native execution, profile merge, and LLVM export.
//!
//! The returned analysis remains an observation. The private invocation context is the only
//! place where the producer chain and the typed FSL outcome are associated.

use std::{
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

use filament_codegen_core::publication::publish::write_bundle_atomic;
use filament_codegen_strategy::strategy::{
    numeric::{
        generate_v2_numeric_strategy, V2NumericBundle, V2NumericIdentity, V2NumericPolicy,
        V2NumericRequest,
    },
    population::Population,
    selected_claim::V2SelectedClaimKey,
};
use filament_contract_model::CheckedPackageV2;
use filament_exact::{Bounds, Stop, StorageBudget};
use fsl_replay_spine::spine::native_result::{
    read_native_run_result_bounded, NativeRunLimits, NativeRunReadError, NativeRunResult,
};
use ix_trace_rs::implements;
use serde_json::Value;

/// Caller-owned limits for the original FSL `/2` input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LiveBoundCoverageLimits {
    /// Maximum encoded input size, checked before calling FSL's reader.
    pub max_encoded_input_bytes: usize,
    /// Maximum cumulative decoded working bytes charged by FSL's bounded reader.
    pub max_decoded_working_bytes: u64,
}

/// Non-success while preparing or running a live generated campaign.
#[derive(Debug, thiserror::Error)]
pub enum LiveBoundCoverageError {
    /// The caller's request owner stopped structural identity reconstruction.
    #[error("V2 identity reconstruction stopped: {0:?}")]
    Stopped(Stop),
    /// The supplied original FSL wire document exceeded its encoded bound.
    #[error("encoded input limit exceeded: {actual} bytes > {limit} bytes")]
    EncodedInputLimit {
        /// Encoded bytes observed, including the one-byte overflow probe.
        actual: usize,
        /// Caller-supplied maximum encoded input length.
        limit: usize,
    },
    /// FSL refused the document because decoding would exceed the caller's working-byte bound.
    #[error("decoded working-byte limit exceeded: {required} bytes > {bound} bytes")]
    DecodedWorkingByteLimit {
        /// FSL's measured cumulative decoded working bytes including refused growth.
        required: u64,
        /// Caller-supplied maximum decoded working bytes.
        bound: u64,
    },
    /// FSL refused the original wire document under its strict bounded reader.
    #[error("FSL native-run-result/2 refusal: {0}")]
    FslWire(String),
    /// The `/2` result does not name the admitted V2 package and selected claim.
    #[error("FSL run identity does not match the selected V2 campaign: {0}")]
    V2IdentityMismatch(&'static str),
    /// Generated artifacts could not be represented as a runnable native campaign.
    #[error("generated campaign is unsupported: {0}")]
    Unsupported(String),
    /// A producer process could not be started or did not complete successfully.
    #[error("{association} producer failed: {detail}")]
    Producer {
        /// Producer association that failed.
        association: &'static str,
        /// Retained command or validation detail.
        detail: String,
    },
    /// A generated source or source-map file changed after the campaign was written.
    #[error("producer_run_mismatch: generated artifact changed at {0}")]
    ArtifactMismatch(String),
    /// A filesystem operation failed inside the private invocation directory.
    #[error("private run directory I/O failed: {0}")]
    Io(#[from] io::Error),
}

/// Public producer result from one V2 campaign invocation.
///
/// The checked selection and FSL run identity were matched before campaign launch. This result
/// keeps the strict FSL variant and selected V2 identity, but carries no qualification token.
pub struct LiveV2NumericCoverageRun {
    fsl_result: NativeRunResult,
    identity: V2NumericIdentity,
    campaign_succeeded: bool,
    export_tool_version: String,
    producer_error: Option<LiveBoundCoverageError>,
}

struct OwnedArtifact {
    path: String,
    bytes: Vec<u8>,
}

impl LiveV2NumericCoverageRun {
    /// The exact V2 checked identity used to generate this invocation's campaign.
    #[must_use]
    pub fn identity(&self) -> &V2NumericIdentity {
        &self.identity
    }

    /// The FSL result variant decoded from the original bounded `/2` bytes.
    #[must_use]
    pub fn fsl_result(&self) -> &NativeRunResult {
        &self.fsl_result
    }

    /// Whether the same invocation's campaign, merge, and export completed.
    #[must_use]
    pub fn producer_was_live(&self) -> bool {
        self.campaign_succeeded
            && !self.export_tool_version.is_empty()
            && self.producer_error.is_none()
    }

    /// Producer refusal, if identity matching or the live chain did not complete.
    #[must_use]
    pub fn producer_error(&self) -> Option<&LiveBoundCoverageError> {
        self.producer_error.as_ref()
    }
}

/// Run a live campaign generated directly from one admitted V2 package and selected claim.
///
/// Unlike the legacy V1 route, this path keeps the checked clause, claim owner, occurrence,
/// package name, and complete lock together through generation. Before launching the campaign,
/// FSL's strict `/2` result must carry the same package identity and the exact selected clause
/// claim occurrence. The private producer chain then executes only this generated V2 bundle.
#[ix_trace_rs::trace("TC-006", "FR-004-AC-10", "FR-011-AC-18")]
#[implements("FR-004-AC-10")]
pub fn run_live_v2_numeric_coverage(
    package: &CheckedPackageV2,
    key: V2SelectedClaimKey<'_>,
    population: Population,
    policy: V2NumericPolicy,
    fsl_wire: impl Read,
    limits: LiveBoundCoverageLimits,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<LiveV2NumericCoverageRun, LiveBoundCoverageError> {
    let wire = read_limited_wire(fsl_wire, limits.max_encoded_input_bytes)?;
    let native = read_native_run_result_bounded(
        &wire,
        NativeRunLimits {
            max_input_bytes: u64::try_from(limits.max_encoded_input_bytes).unwrap_or(u64::MAX),
            max_working_bytes: limits.max_decoded_working_bytes,
        },
    )
    .map_err(|error| match error {
        NativeRunReadError::WorkingBytes { bound, required } => {
            LiveBoundCoverageError::DecodedWorkingByteLimit { required, bound }
        }
        error => LiveBoundCoverageError::FslWire(error.to_string()),
    })?;
    let generated = generate_v2_numeric_strategy(&V2NumericRequest {
        package,
        key,
        population,
        policy,
        process_source: None,
    })
    .map_err(|diagnostic| {
        LiveBoundCoverageError::Unsupported(format!(
            "V2 selected campaign refused at {} ({:?})",
            diagnostic.path, diagnostic.code
        ))
    })?;
    validate_v2_run_identity(package, &native, &generated.identity, bounds, storage)?;
    let identity = generated.identity.clone();
    let (campaign_succeeded, export_tool_version, producer_error) =
        run_v2_producers(&generated, &wire)?;
    Ok(LiveV2NumericCoverageRun {
        fsl_result: native,
        identity,
        campaign_succeeded,
        export_tool_version,
        producer_error,
    })
}

#[implements("FR-004-AC-10")]
fn validate_v2_run_identity(
    package: &CheckedPackageV2,
    result: &NativeRunResult,
    expected: &V2NumericIdentity,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<(), LiveBoundCoverageError> {
    let NativeRunResult::Clause(record) = result else {
        return Err(LiveBoundCoverageError::V2IdentityMismatch(
            "selected campaign requires a clause-run result",
        ));
    };
    let result_package = record
        .package_id()
        .ok_or(LiveBoundCoverageError::V2IdentityMismatch(
            "clause run has no package_id",
        ))?;
    let actual_package = canonical_identity(result_package)?;
    let expected_package = canonical_identity(&expected.source)?;
    if actual_package != expected_package {
        return Err(LiveBoundCoverageError::V2IdentityMismatch(
            "package name or complete lock differs",
        ));
    }
    let claim = record
        .claim()
        .ok_or(LiveBoundCoverageError::V2IdentityMismatch(
            "clause run has no driven claim",
        ))?;
    let graph = fsl_package::wire_id::WireGraph::new(
        package
            .resolved_graph()
            .nodes
            .iter()
            .map(|node| &node.node_id),
        bounds,
        storage,
    )
    .map_err(|error| match error {
        fsl_package::wire_id::WireIdError::Stopped(stop) => LiveBoundCoverageError::Stopped(stop),
        _ => LiveBoundCoverageError::V2IdentityMismatch(
            "checked package graph cannot resolve FSL structural identities",
        ),
    })?;
    let expected_node =
        graph
            .key(&expected.clause, bounds, storage)
            .map_err(|error| match error {
                fsl_package::wire_id::WireIdError::Stopped(stop) => {
                    LiveBoundCoverageError::Stopped(stop)
                }
                _ => LiveBoundCoverageError::V2IdentityMismatch(
                    "selected checked clause cannot resolve to an FSL structural identity",
                ),
            })?;
    if claim.node() != &expected_node {
        return Err(LiveBoundCoverageError::V2IdentityMismatch(
            "claim node differs from selected checked clause",
        ));
    }
    let origin = claim.origin();
    if origin.role().as_str() != "claim"
        || origin.ordinal() != expected.occurrence.ordinal
        || expected.occurrence.role != filament_contract_model::CheckedOccurrenceRole::Claim
    {
        return Err(LiveBoundCoverageError::V2IdentityMismatch(
            "claim role or ordinal differs from selected checked occurrence",
        ));
    }
    Ok(())
}

#[implements("FR-004-AC-10")]
fn canonical_identity<T: serde::Serialize>(value: &T) -> Result<Vec<u8>, LiveBoundCoverageError> {
    let value = serde_json::to_value(value).map_err(|error| {
        LiveBoundCoverageError::Unsupported(format!("identity serialization failed: {error}"))
    })?;
    filament_codegen_core::core::canonical::content_bytes(&value).map_err(|error| {
        LiveBoundCoverageError::Unsupported(format!("identity canonicalization failed: {error}"))
    })
}

#[implements("FR-004-AC-10")]
fn run_v2_producers(
    generated: &V2NumericBundle,
    original_wire: &[u8],
) -> Result<(bool, String, Option<LiveBoundCoverageError>), LiveBoundCoverageError> {
    let result = run_v2_producer_chain(generated, original_wire);
    match result {
        Ok(tool_version) => Ok((true, tool_version, None)),
        Err(error) => Ok((false, String::new(), Some(error))),
    }
}

#[implements("FR-004-AC-10")]
fn run_v2_producer_chain(
    generated: &V2NumericBundle,
    original_wire: &[u8],
) -> Result<String, LiveBoundCoverageError> {
    if original_wire.is_empty() {
        return Err(LiveBoundCoverageError::Producer {
            association: "original FSL wire input",
            detail: "the strict reader admitted no bytes".to_owned(),
        });
    }
    let scratch = PrivateRunDirectory::new()?;
    let package_root = scratch.path.join("package");
    write_bundle_atomic(&generated.artifacts, &package_root).map_err(|error| {
        LiveBoundCoverageError::Producer {
            association: "generated V2 source/map publication",
            detail: error.message,
        }
    })?;
    fs::create_dir_all(package_root.join("tests"))?;
    fs::write(
        package_root.join("tests/live_campaign.rs"),
        make_v2_campaign_harness()?,
    )?;
    fs::write(package_root.join("Cargo.toml"), v2_campaign_manifest())?;
    fs::write(
        package_root.join("Cargo.lock"),
        include_str!("../../../../Cargo.lock"),
    )?;

    let profile_root = scratch.path.join("profiles");
    fs::create_dir(&profile_root)?;
    if fs::read_dir(&profile_root)?.next().is_some() {
        return Err(LiveBoundCoverageError::Producer {
            association: "fresh profile directory",
            detail: "profile directory was not empty before V2 campaign launch".to_owned(),
        });
    }
    let target = scratch.path.join("target");
    let (rust_toolchain, host, llvm_tools) = llvm_tools()?;
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let build = Command::new(cargo)
        .args([
            "test",
            "--manifest-path",
            package_root.join("Cargo.toml").to_str().ok_or_else(|| {
                LiveBoundCoverageError::Unsupported("non-UTF-8 package path".to_owned())
            })?,
            "--test",
            "live_campaign",
            "--no-run",
            "--message-format=json",
            "-j",
            "4",
        ])
        .current_dir(&package_root)
        .env("CARGO_TARGET_DIR", &target)
        .env("CARGO_PROFILE_TEST_DEBUG", "0")
        .env("CARGO_INCREMENTAL", "0")
        .env("RUSTFLAGS", "-C instrument-coverage")
        .env("RUSTUP_TOOLCHAIN", &rust_toolchain)
        .output()?;
    if !build.status.success() {
        return Err(process_error("V2 campaign compilation", &build.stderr));
    }
    let executable = test_executable(&build.stdout)?;
    let profile_pattern = profile_root.join("%p-%m.profraw");
    let mut campaign = Command::new(&executable)
        .args(["--test-threads=1"])
        .current_dir(&package_root)
        .env("LLVM_PROFILE_FILE", profile_pattern)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let campaign_status = campaign.wait()?;
    if !campaign_status.success() {
        return Err(LiveBoundCoverageError::Producer {
            association: "V2 campaign child",
            detail: format!("generated V2 campaign exited with {campaign_status}"),
        });
    }
    let artifacts = generated
        .artifacts
        .artifacts()
        .iter()
        .map(|artifact| OwnedArtifact {
            path: artifact.path.clone(),
            bytes: artifact.contents.as_bytes().to_vec(),
        })
        .collect::<Vec<_>>();
    verify_artifacts_unchanged(&package_root, &artifacts)?;
    let profiles = fs::read_dir(&profile_root)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "profraw")
        })
        .collect::<Vec<_>>();
    if profiles.is_empty() {
        return Err(LiveBoundCoverageError::Producer {
            association: "V2 campaign profile output",
            detail: "campaign produced no private raw profile".to_owned(),
        });
    }
    let merged_profile = scratch.path.join("merged.profdata");
    let mut merge = Command::new(llvm_tools.join("llvm-profdata"))
        .arg("merge")
        .arg("-sparse")
        .args(&profiles)
        .arg("-o")
        .arg(&merged_profile)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let merge_stderr = merge
        .stderr
        .take()
        .map(read_pipe)
        .transpose()?
        .unwrap_or_default();
    let merge_status = merge.wait()?;
    if !merge_status.success() {
        return Err(process_error("V2 profile merge", &merge_stderr));
    }
    let version_output = Command::new(llvm_tools.join("llvm-cov"))
        .arg("--version")
        .output()?;
    if !version_output.status.success() {
        return Err(process_error("llvm-cov version", &version_output.stderr));
    }
    let tool_version = String::from_utf8_lossy(&version_output.stdout)
        .trim()
        .to_owned();
    let (mut export, stdout, stderr) = spawn_capture(
        Command::new(llvm_tools.join("llvm-cov"))
            .arg("export")
            .arg(&executable)
            .arg(format!("-instr-profile={}", merged_profile.display()))
            .current_dir(&package_root),
    )?;
    let export_status = export.wait()?;
    if !export_status.success() {
        return Err(process_error("V2 LLVM export", &stderr));
    }
    if stdout.is_empty() {
        return Err(LiveBoundCoverageError::Producer {
            association: "V2 LLVM export child stdout",
            detail: "export child returned an empty direct output stream".to_owned(),
        });
    }
    verify_child_handle(
        Some(&mut campaign),
        Some(campaign_status),
        "V2 campaign child",
    )?;
    let mut merge_child = merge;
    verify_child_handle(
        Some(&mut merge_child),
        Some(merge_status),
        "V2 profile merge",
    )?;
    verify_child_handle(Some(&mut export), Some(export_status), "V2 LLVM export")?;
    if host.is_empty() {
        return Err(LiveBoundCoverageError::Unsupported(
            "rustc did not report a host target".to_owned(),
        ));
    }
    let source = generated
        .artifacts
        .artifacts()
        .iter()
        .find(|artifact| artifact.path.ends_with(".rs"))
        .ok_or_else(|| {
            LiveBoundCoverageError::Unsupported("V2 source artifact is missing".into())
        })?;
    let map = generated
        .artifacts
        .artifacts()
        .iter()
        .find(|artifact| artifact.path.ends_with(".json"))
        .ok_or_else(|| LiveBoundCoverageError::Unsupported("V2 source map is missing".into()))?;
    validate_producer_binding(ProducerBinding {
        run_root: &scratch.path,
        package_root: &package_root,
        campaign_executable: Some(&executable),
        campaign: ProcessAssociation {
            child_present: true,
            succeeded: campaign_status.success(),
        },
        source: Some(ArtifactAssociation {
            path: &source.path,
            bytes: source.contents.as_bytes(),
        }),
        expected_source: ArtifactAssociation {
            path: &source.path,
            bytes: source.contents.as_bytes(),
        },
        map: Some(ArtifactAssociation {
            path: &map.path,
            bytes: map.contents.as_bytes(),
        }),
        expected_map: ArtifactAssociation {
            path: &map.path,
            bytes: map.contents.as_bytes(),
        },
        profile_root: Some(&profile_root),
        profiles: Some(&profiles),
        merged_profile: Some(&merged_profile),
        merge: ProcessAssociation {
            child_present: true,
            succeeded: merge_status.success(),
        },
        export_executable: Some(&llvm_tools.join("llvm-cov")),
        export: ProcessAssociation {
            child_present: true,
            succeeded: export_status.success(),
        },
        export_bytes: Some(&stdout),
        version_executable: Some(&llvm_tools.join("llvm-cov")),
        tool_version: Some(&tool_version),
    })?;
    Ok(tool_version)
}

#[implements("FR-004-AC-10")]
fn make_v2_campaign_harness() -> Result<String, LiveBoundCoverageError> {
    let harness = r#"
#[path = "../src/generated/numeric.rs"]
mod generated;

#[test]
fn selected_v2_campaign_runs_population_and_census() {
    let config = proptest::test_runner::Config {
        cases: 32,
        max_global_rejects: 0,
        failure_persistence: None,
        ..proptest::test_runner::Config::default()
    };
    let mut runner = proptest::test_runner::TestRunner::new_with_rng(
        config,
        proptest::test_runner::TestRng::deterministic_rng(
            proptest::test_runner::RngAlgorithm::ChaCha,
        ),
    );
    let mut report = filament_contract_runtime::CampaignReport::new(
        generated::V2_NUMERIC_IDENTITY,
    );
    generated::run_v2_numeric_population(&mut runner, &mut report)
        .expect("generated V2 population campaign");
    let mut census_report = filament_contract_runtime::CampaignReport::new(
        generated::V2_NUMERIC_IDENTITY,
    );
    generated::run_v2_numeric_census(&mut census_report)
        .expect("generated V2 census campaign");
}
"#;
    syn::parse_file(harness).map_err(|error| {
        LiveBoundCoverageError::Unsupported(format!("V2 campaign harness parse: {error}"))
    })?;
    Ok(harness.to_owned())
}

#[implements("FR-004-AC-10")]
fn v2_campaign_manifest() -> String {
    format!(
        "[package]\nname = \"cg-live-v2-numeric-campaign\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[dependencies]\nproptest = \"=1.12.0\"\nfilament-contract-runtime = {{ {}, features = [\"exact\"] }}\nfilament-exact = {{ {} }}\nfilament-semantic-value = {{ {} }}\n\n[workspace]\n",
        filament_codegen_core::core::profile::RUNTIME_DEPENDENCY_SOURCE,
        filament_codegen_core::core::profile::EXACT_DEPENDENCY_SOURCE,
        filament_codegen_core::core::profile::SEMANTIC_VALUE_DEPENDENCY_SOURCE,
    )
}

struct PrivateRunDirectory {
    path: PathBuf,
}

impl PrivateRunDirectory {
    fn new() -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let base = env::temp_dir();
        for _ in 0..32 {
            let nonce = NEXT.fetch_add(1, Ordering::Relaxed);
            let time = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let path = base.join(format!("cg-live-{}-{time:x}-{nonce:x}", std::process::id()));
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not allocate a unique private run directory",
        ))
    }
}

impl Drop for PrivateRunDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn test_executable(stdout: &[u8]) -> Result<PathBuf, LiveBoundCoverageError> {
    for line in stdout
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
    {
        let Ok(value) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        if value.get("reason").and_then(Value::as_str) != Some("compiler-artifact")
            || !value["target"]["kind"]
                .as_array()
                .is_some_and(|kinds| kinds.iter().any(|kind| kind.as_str() == Some("test")))
            || value["target"]["name"].as_str() != Some("live_campaign")
        {
            continue;
        }
        if let Some(executable) = value["executable"].as_str() {
            return Ok(PathBuf::from(executable));
        }
    }
    Err(LiveBoundCoverageError::Producer {
        association: "campaign executable",
        detail: "Cargo did not report the generated test executable".to_owned(),
    })
}

fn llvm_tools() -> Result<(String, String, PathBuf), LiveBoundCoverageError> {
    let preferred = env::var("RUSTUP_TOOLCHAIN")
        .ok()
        .or_else(|| option_env!("RUSTUP_TOOLCHAIN").map(str::to_owned));
    let minimum = env!("CARGO_PKG_RUST_VERSION").to_owned();
    let mut candidates = Vec::new();
    if let Some(preferred) = preferred {
        candidates.push(preferred);
    }
    if !candidates.iter().any(|candidate| candidate == &minimum) {
        candidates.push(minimum);
    }
    let mut unavailable = String::new();
    for toolchain in candidates {
        let rustc = Command::new("rustc")
            .arg("-vV")
            .env("RUSTUP_TOOLCHAIN", &toolchain)
            .output()?;
        if !rustc.status.success() {
            unavailable = String::from_utf8_lossy(&rustc.stderr).trim().to_owned();
            continue;
        }
        let output = String::from_utf8_lossy(&rustc.stdout);
        let Some(host) = output.lines().find_map(|line| line.strip_prefix("host: ")) else {
            unavailable = "rustc host is absent".to_owned();
            continue;
        };
        let sysroot = Command::new("rustc")
            .args(["--print", "sysroot"])
            .env("RUSTUP_TOOLCHAIN", &toolchain)
            .output()?;
        if !sysroot.status.success() {
            unavailable = String::from_utf8_lossy(&sysroot.stderr).trim().to_owned();
            continue;
        }
        let tools = PathBuf::from(String::from_utf8_lossy(&sysroot.stdout).trim())
            .join("lib/rustlib")
            .join(host)
            .join("bin");
        if ["llvm-cov", "llvm-profdata"]
            .iter()
            .all(|tool| tools.join(tool).is_file())
        {
            return Ok((toolchain, host.to_owned(), tools));
        }
        unavailable = format!("LLVM tools are unavailable in {}", tools.display());
    }
    Err(LiveBoundCoverageError::Unsupported(unavailable))
}

fn verify_artifacts_unchanged(
    package_root: &Path,
    expected: &[OwnedArtifact],
) -> Result<(), LiveBoundCoverageError> {
    for artifact in expected {
        let path = package_root.join(&artifact.path);
        let actual = fs::read(&path)?;
        if actual != artifact.bytes {
            return Err(LiveBoundCoverageError::ArtifactMismatch(
                artifact.path.clone(),
            ));
        }
    }
    Ok(())
}

fn process_error(association: &'static str, bytes: &[u8]) -> LiveBoundCoverageError {
    LiveBoundCoverageError::Producer {
        association,
        detail: String::from_utf8_lossy(bytes).trim().to_owned(),
    }
}

fn verify_child_handle(
    child: Option<&mut Child>,
    status: Option<ExitStatus>,
    association: &'static str,
) -> Result<(), LiveBoundCoverageError> {
    let child = child.ok_or_else(|| LiveBoundCoverageError::Producer {
        association,
        detail: "the invocation lost its linked child handle".to_owned(),
    })?;
    let expected = status.ok_or_else(|| LiveBoundCoverageError::Producer {
        association,
        detail: "the invocation did not retain a child exit status".to_owned(),
    })?;
    let actual = child
        .try_wait()?
        .ok_or_else(|| LiveBoundCoverageError::Producer {
            association,
            detail: "the linked child has not completed".to_owned(),
        })?;
    if actual != expected || !actual.success() {
        return Err(LiveBoundCoverageError::Producer {
            association,
            detail: "the linked child status changed or was unsuccessful".to_owned(),
        });
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct ProcessAssociation {
    child_present: bool,
    succeeded: bool,
}

#[derive(Clone, Copy)]
struct ArtifactAssociation<'a> {
    path: &'a str,
    bytes: &'a [u8],
}

struct ProducerBinding<'a> {
    run_root: &'a Path,
    package_root: &'a Path,
    campaign_executable: Option<&'a Path>,
    campaign: ProcessAssociation,
    source: Option<ArtifactAssociation<'a>>,
    expected_source: ArtifactAssociation<'a>,
    map: Option<ArtifactAssociation<'a>>,
    expected_map: ArtifactAssociation<'a>,
    profile_root: Option<&'a Path>,
    profiles: Option<&'a [PathBuf]>,
    merged_profile: Option<&'a Path>,
    merge: ProcessAssociation,
    export_executable: Option<&'a Path>,
    export: ProcessAssociation,
    export_bytes: Option<&'a [u8]>,
    version_executable: Option<&'a Path>,
    tool_version: Option<&'a str>,
}

#[implements("FR-004-AC-10")]
#[implements("FR-267-AC-5")]
#[implements("FR-267-AC-6")]
#[implements("FR-267-AC-7")]
fn validate_producer_binding(binding: ProducerBinding<'_>) -> Result<(), LiveBoundCoverageError> {
    let fail = |association, detail: &str| LiveBoundCoverageError::Producer {
        association,
        detail: detail.to_owned(),
    };
    let target_root = binding.run_root.join("target");
    if !binding.package_root.starts_with(binding.run_root)
        || binding
            .campaign_executable
            .is_none_or(|path| !path.starts_with(&target_root))
        || !binding.campaign.child_present
        || !binding.campaign.succeeded
    {
        return Err(fail(
            "campaign run",
            "campaign is missing or belongs to another run",
        ));
    }
    if !binding.source.is_some_and(|source| {
        source.path == binding.expected_source.path && source.bytes == binding.expected_source.bytes
    }) {
        return Err(fail(
            "generated source",
            "source path or bytes differ from generation",
        ));
    }
    if !binding.map.is_some_and(|map| {
        map.path == binding.expected_map.path && map.bytes == binding.expected_map.bytes
    }) {
        return Err(fail(
            "generated source map",
            "map path or bytes differ from generation",
        ));
    }
    let profile_root = binding
        .profile_root
        .ok_or_else(|| fail("campaign profile", "fresh profile directory is missing"))?;
    if !profile_root.starts_with(binding.run_root.join("profiles")) {
        return Err(fail(
            "campaign profile",
            "profile directory belongs to another run",
        ));
    }
    let profiles = binding
        .profiles
        .filter(|profiles| !profiles.is_empty())
        .ok_or_else(|| fail("campaign profile", "campaign produced no private profiles"))?;
    if profiles.iter().any(|profile| {
        !profile.starts_with(profile_root)
            || profile
                .extension()
                .is_none_or(|extension| extension != "profraw")
    }) {
        return Err(fail(
            "campaign profile",
            "profile path is foreign or malformed",
        ));
    }
    let merged_profile = binding
        .merged_profile
        .ok_or_else(|| fail("profile merge", "merged profile is missing"))?;
    if !merged_profile.starts_with(binding.run_root)
        || !binding.merge.child_present
        || !binding.merge.succeeded
    {
        return Err(fail(
            "profile merge child",
            "merge is missing, foreign, or unsuccessful",
        ));
    }
    let export_executable = binding
        .export_executable
        .ok_or_else(|| fail("LLVM export child", "export executable is missing"))?;
    if !binding.export.child_present || !binding.export.succeeded {
        return Err(fail(
            "LLVM export child",
            "export child is missing or unsuccessful",
        ));
    }
    if binding.export_bytes.is_none_or(<[u8]>::is_empty) {
        return Err(fail(
            "LLVM export child stdout",
            "direct export stream is missing or empty",
        ));
    }
    if binding.version_executable != Some(export_executable)
        || binding.tool_version.is_none_or(str::is_empty)
    {
        return Err(fail(
            "LLVM tool/version",
            "export tool identity or version is missing or mismatched",
        ));
    }
    Ok(())
}

#[implements("FR-004-AC-14")]
fn read_limited_wire(
    mut reader: impl Read,
    limit: usize,
) -> Result<Vec<u8>, LiveBoundCoverageError> {
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        let remaining = limit.saturating_sub(bytes.len());
        let request = remaining.saturating_add(1).min(buffer.len());
        let read = reader.read(&mut buffer[..request])?;
        if read == 0 {
            return Ok(bytes);
        }
        if read > remaining {
            return Err(LiveBoundCoverageError::EncodedInputLimit {
                actual: bytes.len().saturating_add(read),
                limit,
            });
        }
        bytes.extend_from_slice(&buffer[..read]);
    }
}

fn read_pipe(mut pipe: impl Read + Send + 'static) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    pipe.read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn spawn_capture(command: &mut Command) -> io::Result<(Child, Vec<u8>, Vec<u8>)> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("child stdout is not piped"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| io::Error::other("child stderr is not piped"))?;
    let stdout = thread::spawn(move || read_pipe(stdout));
    let stderr = thread::spawn(move || read_pipe(stderr));
    let stdout = stdout
        .join()
        .map_err(|_| io::Error::other("stdout reader panicked"))??;
    let stderr = stderr
        .join()
        .map_err(|_| io::Error::other("stderr reader panicked"))??;
    Ok((child, stdout, stderr))
}
