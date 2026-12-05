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

use filament_contract_model::{BoundPackage, CheckedPackageV2};
use fsl_replay::spine::{
    read_native_run_result_bounded, NativeRunLimits, NativeRunReadError, NativeRunResult,
};
use ix_trace_rs::implements;
use serde_json::Value;
use syn::{FnArg, Item, Type};

use crate::{
    evidence::bound_coverage::{
        analyze_live_bound_coverage, ArtifactBytes, BoundCoverageAnalysis, BoundCoverageInputs,
    },
    oracle::bound_v1::{BoundOracleGeneration, GeneratedBoundOracles},
    strategy::{
        bound::population::Population,
        v2_numeric::{
            generate_v2_numeric_strategy, V2NumericBundle, V2NumericIdentity, V2NumericPolicy,
            V2NumericRequest,
        },
        v2_selected_claim::V2SelectedClaimKey,
    },
    write_bundle_atomic,
};

/// Caller-owned limits for the original FSL `/2` input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LiveBoundCoverageLimits {
    /// Maximum encoded input size, checked before calling FSL's reader.
    pub max_encoded_input_bytes: usize,
    /// Maximum cumulative decoded working bytes charged by FSL's bounded reader.
    pub max_decoded_working_bytes: u64,
}

/// FSL's strict-reader variant retained by a live CG invocation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LiveFslOutcomeKind {
    /// A typed source-clause run.
    Clause,
    /// A typed command error.
    CommandError,
    /// A typed protocol analysis.
    ProtocolAnalysis,
}

fn fsl_outcome_kind(result: &NativeRunResult) -> LiveFslOutcomeKind {
    match result {
        NativeRunResult::Clause(_) => LiveFslOutcomeKind::Clause,
        NativeRunResult::CommandError(_) => LiveFslOutcomeKind::CommandError,
        NativeRunResult::ProtocolAnalysis(_) => LiveFslOutcomeKind::ProtocolAnalysis,
    }
}

/// Non-success while preparing or running a live generated campaign.
#[derive(Debug, thiserror::Error)]
pub enum LiveBoundCoverageError {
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
    /// A package had no generated executable population.
    #[error("live coverage requires a generated executable population")]
    NoExecutable,
    /// No campaign could be associated with the retained native result because there was no
    /// generated executable population to produce a campaign receipt.
    #[error(
        "campaign binding refused: absent producer/artifact receipt for {association} ({detail})"
    )]
    AbsentProducerReceipt {
        /// Missing producer association.
        association: &'static str,
        /// Why the producer could not issue its receipt.
        detail: &'static str,
    },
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

/// Public, non-authoritative outcome from one completed live producer invocation.
///
/// It carries the typed FSL result and domain observations, but no context or qualification token.
/// Forwarding this value cannot authorize a later run.
pub struct LiveBoundCoverageRun {
    fsl_result: NativeRunResult,
    analysis: Option<BoundCoverageAnalysis>,
    campaign_succeeded: bool,
    export_tool_version: String,
    producer_error: Option<LiveBoundCoverageError>,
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

impl LiveBoundCoverageRun {
    /// The FSL variant decoded from the exact input bytes for this invocation.
    #[must_use]
    pub fn fsl_outcome_kind(&self) -> LiveFslOutcomeKind {
        fsl_outcome_kind(&self.fsl_result)
    }

    /// The typed FSL result itself; the producer run does not rewrite its semantic outcome.
    #[must_use]
    pub fn fsl_result(&self) -> &NativeRunResult {
        &self.fsl_result
    }

    /// Whether the generated campaign child exited successfully.
    #[must_use]
    pub fn producer_was_live(&self) -> bool {
        self.campaign_succeeded
            && !self.export_tool_version.is_empty()
            && self.producer_error.is_none()
    }

    /// Producer refusal, if setup, execution, merge, or export did not complete.
    #[must_use]
    pub fn producer_error(&self) -> Option<&LiveBoundCoverageError> {
        self.producer_error.as_ref()
    }

    /// Live observations are not a detached or replayable qualification.
    #[must_use]
    pub const fn has_qualified_measurements(&self) -> bool {
        false
    }

    /// Domain observations exist only when FSL supplied a clause-run result.
    #[must_use]
    pub fn analysis(&self) -> Option<&BoundCoverageAnalysis> {
        self.analysis.as_ref()
    }
}

/// Run a generated Boolean-oracle campaign and LLVM export inside one private invocation.
///
/// The FSL document is read once, with FSL's strict bounded reader. The generated artifact
/// buffers are written to a new private package, instrumented, executed, and passed to LLVM as
/// the exact source and map population produced by this call. The LLVM export is captured from
/// that export child's stdout. The private binding context and child handles are dropped before
/// this function returns; the output contains no reusable qualification.
#[ix_trace_rs::trace("TC-006", "FR-004-AC-10", "FR-004-AC-14")]
#[implements("FR-004-AC-10")]
#[implements("FR-004-AC-14")]
#[implements("FR-267-AC-4")]
pub fn run_live_bound_coverage(
    package: &BoundPackage,
    generated: &BoundOracleGeneration,
    fsl_wire: impl Read,
    limits: LiveBoundCoverageLimits,
) -> Result<LiveBoundCoverageRun, LiveBoundCoverageError> {
    run_live_bound_coverage_with(package, generated, fsl_wire, limits, |invocation, _| {
        let kind = match invocation.fsl_result() {
            NativeRunResult::Clause(_) => LiveFslOutcomeKind::Clause,
            NativeRunResult::CommandError(_) => LiveFslOutcomeKind::CommandError,
            NativeRunResult::ProtocolAnalysis(_) => LiveFslOutcomeKind::ProtocolAnalysis,
        };
        (kind, invocation.original_wire().len())
    })
    .map(|(run, _)| run)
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
    validate_v2_run_identity(package, &native, &generated.identity)?;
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
    let graph = fsl_replay::WireGraph::new(
        package
            .resolved_graph()
            .nodes
            .iter()
            .map(|node| &node.node_id),
    )
    .map_err(|_| {
        LiveBoundCoverageError::V2IdentityMismatch(
            "checked package graph cannot resolve FSL structural identities",
        )
    })?;
    let expected_node = graph.key(&expected.clause).map_err(|_| {
        LiveBoundCoverageError::V2IdentityMismatch(
            "selected checked clause cannot resolve to an FSL structural identity",
        )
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
    filament_canonical::to_vec(&value, filament_canonical::Limits::new(1 << 20)).map_err(|error| {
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
        include_str!("../../Cargo.lock"),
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
#[path = "../src/generated/v2_numeric.rs"]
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
        crate::RUNTIME_DEPENDENCY_SOURCE,
        crate::EXACT_DEPENDENCY_SOURCE,
        crate::SEMANTIC_VALUE_DEPENDENCY_SOURCE,
    )
}

/// Run one producer invocation and call an in-crate consumer before its private context expires.
///
/// The callback can inspect the typed FSL result and live observations, but cannot construct,
/// clone, serialize, or retain the private binding context.
#[implements("FR-004-AC-10")]
#[implements("FR-004-AC-14")]
#[implements("FR-267-AC-4")]
#[implements("FR-267-AC-5")]
#[implements("FR-267-AC-6")]
#[implements("FR-267-AC-7")]
#[implements("FR-004-AC-12")]
pub(crate) fn run_live_bound_coverage_with<R>(
    package: &BoundPackage,
    generated: &BoundOracleGeneration,
    fsl_wire: impl Read,
    limits: LiveBoundCoverageLimits,
    consume: impl FnOnce(&LiveInvocation<'_>, Option<&BoundCoverageAnalysis>) -> R,
) -> Result<(LiveBoundCoverageRun, Option<R>), LiveBoundCoverageError> {
    let fsl_wire = read_limited_wire(fsl_wire, limits.max_encoded_input_bytes)?;
    let native = read_native_run_result_bounded(
        &fsl_wire,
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
    let generated = match generated {
        BoundOracleGeneration::Generated(generated) => generated,
        BoundOracleGeneration::NoExecutable(_) => {
            return Ok((
                failed_run(
                    native,
                    LiveBoundCoverageError::AbsentProducerReceipt {
                        association: "campaign and generated artifacts",
                        detail: "the executable population is empty",
                    },
                ),
                None,
            ));
        }
    };

    let mut invocation = match LiveInvocation::prepare(package, generated, &fsl_wire, native) {
        Ok(invocation) => invocation,
        Err((error, fsl_result)) => {
            return Ok((failed_run(fsl_result, error), None));
        }
    };
    let mut producer_error =
        validate_result_document_binding(&fsl_wire, invocation.original_wire())
            .err()
            .or_else(|| invocation.run_producers().err());
    let analysis = if producer_error.is_none()
        && matches!(
            invocation.fsl_result.as_ref(),
            Some(NativeRunResult::Clause(_))
        ) {
        match invocation.analyze() {
            Ok(analysis) => Some(analysis),
            Err(error) => {
                producer_error = Some(error);
                None
            }
        }
    } else {
        None
    };
    // A failed producer receipt is terminal. Do not expose the invocation to a consumer after
    // any producer, association, or analysis failure.
    let consumed = consume_after_binding(producer_error.as_ref(), || {
        consume(&invocation, analysis.as_ref())
    });
    let campaign_succeeded = invocation
        .campaign_status
        .is_some_and(|status| status.success());
    let export_tool_version = invocation.export_tool_version.clone();
    let fsl_result = invocation.take_fsl_result();
    Ok((
        LiveBoundCoverageRun {
            fsl_result,
            analysis,
            campaign_succeeded,
            export_tool_version,
            producer_error,
        },
        consumed,
    ))
}

#[implements("FR-267-AC-5")]
#[implements("FR-267-AC-6")]
#[implements("FR-267-AC-7")]
fn consume_after_binding<R>(
    producer_error: Option<&LiveBoundCoverageError>,
    consume: impl FnOnce() -> R,
) -> Option<R> {
    producer_error.is_none().then(consume)
}

#[implements("FR-267-AC-6")]
fn validate_result_document_binding(
    authenticated_result: &[u8],
    submitted_result: &[u8],
) -> Result<(), LiveBoundCoverageError> {
    if authenticated_result == submitted_result {
        return Ok(());
    }
    Err(LiveBoundCoverageError::Producer {
        association: "FSL result",
        detail: "result document bytes differ from the invocation-bound result".to_owned(),
    })
}

fn failed_run(
    fsl_result: NativeRunResult,
    producer_error: LiveBoundCoverageError,
) -> LiveBoundCoverageRun {
    LiveBoundCoverageRun {
        fsl_result,
        analysis: None,
        campaign_succeeded: false,
        export_tool_version: String::new(),
        producer_error: Some(producer_error),
    }
}

pub(crate) struct LiveInvocation<'a> {
    package: &'a BoundPackage,
    generated: &'a GeneratedBoundOracles,
    original_wire: Vec<u8>,
    fsl_result: Option<NativeRunResult>,
    scratch: PrivateRunDirectory,
    package_root: PathBuf,
    artifacts: Vec<OwnedArtifact>,
    campaign_child: Option<Child>,
    campaign_status: Option<ExitStatus>,
    merge_child: Option<Child>,
    merge_status: Option<ExitStatus>,
    export_child: Option<Child>,
    export_status: Option<ExitStatus>,
    export_bytes: Option<Vec<u8>>,
    export_tool_version: String,
}

struct OwnedArtifact {
    path: String,
    bytes: Vec<u8>,
}

impl<'a> LiveInvocation<'a> {
    fn prepare(
        package: &'a BoundPackage,
        generated: &'a GeneratedBoundOracles,
        original_wire: &[u8],
        fsl_result: NativeRunResult,
    ) -> Result<Self, (LiveBoundCoverageError, NativeRunResult)> {
        let scratch = match PrivateRunDirectory::new() {
            Ok(scratch) => scratch,
            Err(error) => return Err((LiveBoundCoverageError::Io(error), fsl_result)),
        };
        let package_root = scratch.path.join("package");
        let artifacts = generated
            .bundle()
            .artifacts()
            .iter()
            .map(|artifact| OwnedArtifact {
                path: artifact.path.clone(),
                bytes: artifact.contents.as_bytes().to_vec(),
            })
            .collect();
        let prepared = (|| -> Result<(), LiveBoundCoverageError> {
            write_bundle_atomic(generated.bundle(), &package_root).map_err(|error| {
                LiveBoundCoverageError::Producer {
                    association: "generated source/map publication",
                    detail: error.message,
                }
            })?;
            let harness = make_campaign_harness(generated, &package_root)?;
            fs::create_dir_all(package_root.join("tests"))?;
            fs::write(package_root.join("tests/live_campaign.rs"), harness)?;
            fs::write(package_root.join("Cargo.toml"), campaign_manifest())?;
            fs::write(
                package_root.join("Cargo.lock"),
                include_str!("../../Cargo.lock"),
            )?;
            Ok(())
        })();
        if let Err(error) = prepared {
            return Err((error, fsl_result));
        }
        Ok(Self {
            package,
            generated,
            original_wire: original_wire.to_vec(),
            fsl_result: Some(fsl_result),
            scratch,
            package_root,
            artifacts,
            campaign_child: None,
            campaign_status: None,
            merge_child: None,
            merge_status: None,
            export_child: None,
            export_status: None,
            export_bytes: None,
            export_tool_version: String::new(),
        })
    }

    fn run_producers(&mut self) -> Result<(), LiveBoundCoverageError> {
        if self.original_wire.is_empty() {
            return Err(LiveBoundCoverageError::Producer {
                association: "original FSL wire input",
                detail: "the strict reader admitted no bytes".to_owned(),
            });
        }
        let profile_root = self.scratch.path.join("profiles");
        fs::create_dir(&profile_root)?;
        if fs::read_dir(&profile_root)?.next().is_some() {
            return Err(LiveBoundCoverageError::Producer {
                association: "fresh profile directory",
                detail: "profile directory was not empty before campaign launch".to_owned(),
            });
        }
        let target = self.scratch.path.join("target");
        let (rust_toolchain, host, llvm_tools) = llvm_tools()?;
        let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let build = Command::new(cargo)
            .args([
                "test",
                "--manifest-path",
                self.package_root
                    .join("Cargo.toml")
                    .to_str()
                    .ok_or_else(|| {
                        LiveBoundCoverageError::Unsupported("non-UTF-8 package path".to_owned())
                    })?,
                "--test",
                "live_campaign",
                "--no-run",
                "--message-format=json",
                "-j",
                "4",
            ])
            .current_dir(&self.package_root)
            .env("CARGO_TARGET_DIR", &target)
            .env("CARGO_PROFILE_TEST_DEBUG", "0")
            .env("CARGO_INCREMENTAL", "0")
            .env("RUSTFLAGS", "-C instrument-coverage")
            .env("RUSTUP_TOOLCHAIN", &rust_toolchain)
            .output()?;
        if !build.status.success() {
            return Err(process_error("campaign compilation", &build.stderr));
        }
        let executable = test_executable(&build.stdout)?;
        let profile_pattern = profile_root.join("%p-%m.profraw");
        let mut campaign = Command::new(&executable)
            .args(["--test-threads=1"])
            .current_dir(&self.package_root)
            .env("LLVM_PROFILE_FILE", profile_pattern)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let status = campaign.wait()?;
        self.campaign_status = Some(status);
        self.campaign_child = Some(campaign);
        if !status.success() {
            return Err(LiveBoundCoverageError::Producer {
                association: "campaign child",
                detail: format!("generated campaign exited with {status}"),
            });
        }
        verify_artifacts_unchanged(&self.package_root, &self.artifacts)?;

        let profiles = fs::read_dir(&profile_root)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<Result<Vec<_>, _>>()?;
        let profiles = profiles
            .into_iter()
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "profraw")
            })
            .collect::<Vec<_>>();
        if profiles.is_empty() {
            return Err(LiveBoundCoverageError::Producer {
                association: "campaign profile output",
                detail: "campaign produced no private raw profile".to_owned(),
            });
        }
        let merged_profile = self.scratch.path.join("merged.profdata");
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
        self.merge_child = Some(merge);
        self.merge_status = Some(merge_status);
        if !merge_status.success() {
            return Err(process_error("profile merge", &merge_stderr));
        }

        let version_output = Command::new(llvm_tools.join("llvm-cov"))
            .arg("--version")
            .output()?;
        if !version_output.status.success() {
            return Err(process_error("llvm-cov version", &version_output.stderr));
        }
        self.export_tool_version = String::from_utf8_lossy(&version_output.stdout)
            .trim()
            .to_owned();
        let (mut export, stdout, stderr) = spawn_capture(
            Command::new(llvm_tools.join("llvm-cov"))
                .arg("export")
                .arg(&executable)
                .arg(format!("-instr-profile={}", merged_profile.display()))
                .current_dir(&self.package_root),
        )?;
        let status = export.wait()?;
        self.export_child = Some(export);
        self.export_status = Some(status);
        if !status.success() {
            return Err(process_error("LLVM export", &stderr));
        }
        if stdout.is_empty() {
            return Err(LiveBoundCoverageError::Producer {
                association: "LLVM export child stdout",
                detail: "export child returned an empty direct output stream".to_owned(),
            });
        }
        self.export_bytes = Some(stdout);
        verify_child_handle(
            self.campaign_child.as_mut(),
            self.campaign_status,
            "campaign child",
        )?;
        verify_child_handle(
            self.merge_child.as_mut(),
            self.merge_status,
            "profile merge child",
        )?;
        verify_child_handle(
            self.export_child.as_mut(),
            self.export_status,
            "LLVM export child",
        )?;
        if host.is_empty() {
            return Err(LiveBoundCoverageError::Unsupported(
                "rustc did not report a host target".to_owned(),
            ));
        }
        let clause = self.generated.clauses().first().ok_or_else(|| {
            LiveBoundCoverageError::Unsupported("generated population has no clauses".to_owned())
        })?;
        let source = association_artifact(&self.artifacts, &clause.bundle().rust.path);
        let map = association_artifact(&self.artifacts, &clause.bundle().source_map.path);
        let expected_source = ArtifactAssociation {
            path: &clause.bundle().rust.path,
            bytes: clause.bundle().rust.contents.as_bytes(),
        };
        let expected_map = ArtifactAssociation {
            path: &clause.bundle().source_map.path,
            bytes: clause.bundle().source_map.contents.as_bytes(),
        };
        validate_producer_binding(ProducerBinding {
            run_root: &self.scratch.path,
            package_root: &self.package_root,
            campaign_executable: Some(&executable),
            campaign: ProcessAssociation {
                child_present: self.campaign_child.is_some(),
                succeeded: self.campaign_status.is_some_and(|status| status.success()),
            },
            source,
            expected_source,
            map,
            expected_map,
            profile_root: Some(&profile_root),
            profiles: Some(&profiles),
            merged_profile: Some(&merged_profile),
            merge: ProcessAssociation {
                child_present: self.merge_child.is_some(),
                succeeded: self.merge_status.is_some_and(|status| status.success()),
            },
            export_executable: Some(&llvm_tools.join("llvm-cov")),
            export: ProcessAssociation {
                child_present: self.export_child.is_some(),
                succeeded: self.export_status.is_some_and(|status| status.success()),
            },
            export_bytes: self.export_bytes.as_deref(),
            version_executable: Some(&llvm_tools.join("llvm-cov")),
            tool_version: Some(&self.export_tool_version),
        })?;
        Ok(())
    }

    fn analyze(&self) -> Result<BoundCoverageAnalysis, LiveBoundCoverageError> {
        let exported =
            self.export_bytes
                .as_deref()
                .ok_or_else(|| LiveBoundCoverageError::Producer {
                    association: "LLVM export child stdout",
                    detail: "the current invocation has no captured export".to_owned(),
                })?;
        let borrowed = self
            .artifacts
            .iter()
            .map(|artifact| ArtifactBytes {
                path: &artifact.path,
                bytes: &artifact.bytes,
            })
            .collect::<Vec<_>>();
        let root = self.package_root.to_str().ok_or_else(|| {
            LiveBoundCoverageError::Unsupported("non-UTF-8 package root".to_owned())
        })?;
        Ok(analyze_live_bound_coverage(
            self.package,
            &BoundOracleGeneration::Generated(self.generated.clone()),
            BoundCoverageInputs {
                source_root: root,
                artifacts: &borrowed,
                llvm_export: Some(exported),
            },
        ))
    }

    fn take_fsl_result(&mut self) -> NativeRunResult {
        // Moving the typed value out ends its association with the private context. The returned
        // FSL fact is not itself a coverage receipt or campaign qualification.
        self.fsl_result
            .take()
            .expect("FSL result retained until binding")
    }

    pub(crate) fn fsl_result(&self) -> &NativeRunResult {
        self.fsl_result
            .as_ref()
            .expect("FSL result retained during consumer callback")
    }

    pub(crate) fn original_wire(&self) -> &[u8] {
        &self.original_wire
    }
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

fn campaign_manifest() -> String {
    format!(
        "[package]\nname = \"cg-live-coverage-campaign\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[dependencies]\nfilament-contract-runtime = {{ {}, features = [\"exact\"] }}\nfilament-exact = {{ {} }}\nfilament-semantic-value = {{ {} }}\n\n[workspace]\n",
        crate::RUNTIME_DEPENDENCY_SOURCE,
        crate::EXACT_DEPENDENCY_SOURCE,
        crate::SEMANTIC_VALUE_DEPENDENCY_SOURCE,
    )
}

fn make_campaign_harness(
    generated: &GeneratedBoundOracles,
    package_root: &Path,
) -> Result<String, LiveBoundCoverageError> {
    let mut modules = String::from("#![allow(dead_code)]\n");
    let mut calls = String::from("#[test]\nfn generated_campaign() {\n");
    for (index, clause) in generated.clauses().iter().enumerate() {
        let artifact = &clause.bundle().rust;
        let parsed = syn::parse_file(&artifact.contents).map_err(|error| {
            LiveBoundCoverageError::Unsupported(format!("generated Rust parse: {error}"))
        })?;
        let function = parsed
            .items
            .iter()
            .find_map(|item| match item {
                Item::Fn(function) if matches!(function.vis, syn::Visibility::Public(_)) => {
                    Some(function)
                }
                _ => None,
            })
            .ok_or_else(|| {
                LiveBoundCoverageError::Unsupported(
                    "generated artifact has no public oracle function".to_owned(),
                )
            })?;
        let module = format!("oracle_{index}");
        modules.push_str(&format!(
            "#[path = {:?}] mod {module};\n",
            package_root.join(&artifact.path).to_string_lossy()
        ));
        let mut bool_count = 0usize;
        let mut parameters = Vec::new();
        let mut meter_count = 0usize;
        for input in &function.sig.inputs {
            let FnArg::Typed(input) = input else {
                return Err(LiveBoundCoverageError::Unsupported(
                    "generated oracle has a receiver".to_owned(),
                ));
            };
            match input.ty.as_ref() {
                Type::Path(path) if path.path.is_ident("bool") => {
                    parameters.push(CampaignArgument::Boolean(bool_count));
                    bool_count += 1;
                }
                Type::Path(path) if path.path.is_ident("i64") => {
                    parameters.push(CampaignArgument::Integer);
                }
                Type::Reference(reference) if reference.mutability.is_some() => {
                    let Type::Path(path) = reference.elem.as_ref() else {
                        return Err(LiveBoundCoverageError::Unsupported(
                            "generated oracle has an unsupported mutable parameter".to_owned(),
                        ));
                    };
                    if path
                        .path
                        .segments
                        .last()
                        .is_some_and(|segment| segment.ident == "Meter")
                    {
                        parameters.push(CampaignArgument::Meter(meter_count));
                        meter_count += 1;
                    } else {
                        return Err(LiveBoundCoverageError::Unsupported(
                            "generated oracle has an unsupported mutable parameter".to_owned(),
                        ));
                    }
                }
                _ => {
                    return Err(LiveBoundCoverageError::Unsupported(
                        "live coverage campaign currently admits Boolean and i64 oracle inputs"
                            .to_owned(),
                    ));
                }
            }
        }
        if bool_count > 8 || meter_count > 1 {
            return Err(LiveBoundCoverageError::Unsupported(
                "campaign argument census exceeds its bounded shape".to_owned(),
            ));
        }
        let combinations = 1usize << bool_count;
        if meter_count > 0 && !modules.contains("use filament_exact as rt;") {
            modules.push_str("\nuse filament_exact as rt;\n");
        }
        for mask in 0..combinations {
            let values = parameters
                .iter()
                .map(|parameter| match parameter {
                    CampaignArgument::Boolean(index) => {
                        if (mask & (1 << index)) == 0 {
                            "false".to_owned()
                        } else {
                            "true".to_owned()
                        }
                    }
                    CampaignArgument::Integer => "0_i64".to_owned(),
                    CampaignArgument::Meter(index) => format!("&mut meter_{index}"),
                })
                .collect::<Vec<_>>()
                .join(", ");
            if meter_count > 0 {
                calls.push_str("    let mut meter_0 = live_meter();\n");
            }
            calls.push_str(&format!(
                "    std::hint::black_box({module}::{}({values}));\n",
                function.sig.ident
            ));
        }
    }
    calls.push_str("}\n");
    if modules.contains("use filament_exact as rt;") {
        modules.push_str("\nfn live_meter() -> filament_exact::Meter {\n    filament_exact::Meter::new(filament_exact::ScalarLimits {\n        integer_bits: u64::MAX, decimal_digits: u64::MAX, scale_expansion: u64::MAX,\n        text_input_bytes: u64::MAX, text_scalars: u64::MAX, normalized_scalars: u64::MAX,\n        unit_edges: u64::MAX, value_occurrences: u64::MAX, work_units: u64::MAX,\n        result_units: u64::MAX, projection_bytes: u64::MAX,\n    })\n}\n");
    }
    modules.push_str(&calls);
    Ok(modules)
}

enum CampaignArgument {
    Boolean(usize),
    Integer,
    Meter(usize),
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

fn association_artifact<'a>(
    artifacts: &'a [OwnedArtifact],
    path: &str,
) -> Option<ArtifactAssociation<'a>> {
    artifacts
        .iter()
        .find(|artifact| artifact.path == path)
        .map(|artifact| ArtifactAssociation {
            path: &artifact.path,
            bytes: &artifact.bytes,
        })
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
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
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

#[cfg(test)]
mod tests {
    use super::*;

    #[ix_trace_rs::trace("TC-006", "FR-267-AC-6")]
    #[test]
    fn replacement_result_with_same_package_id_refuses_and_retains_decoded_result() {
        use fsl_replay::spine::{
            read_native_run_result_bounded, write_clause_run_result, ClauseDisposition,
            ClauseRunReport, NativeRunLimits, NativeRunResult, RunBinding,
        };
        use fsl_replay::SettlementBasis;
        use serde_json::json;

        let span = json!({"start":{"source":{"document":"receipt-test","revision":1},
            "line":1,"column":1,"byte_offset":0},
            "end":{"source":{"document":"receipt-test","revision":1},
            "line":1,"column":2,"byte_offset":1}});
        let package = BoundPackage::from_json_bytes(
            &json!({
                "format": filament_contract_model::EXECUTABLE_PROJECTION_FORMAT,
                "package": {
                    "id": "receipt-test",
                    "schema_version": {"major": 1, "minor": 1},
                    "source": {"document": "receipt-test", "revision": 1},
                    "requirements": [{
                        "id": "FR-001",
                        "revision": 1,
                        "source": span.clone(),
                        "clauses": [{
                            "id": "information",
                            "kind": "information",
                            "source": span,
                            "body": {"node": "literal"}
                        }]
                    }]
                },
                "bindings": []
            })
            .to_string()
            .as_bytes(),
        )
        .expect("the checked package fixture is valid");
        let package_id = filament_contract_model::ContractSourceV1 {
            name: package.package().id().as_str().into(),
            lock: filament_contract_model::CheckedPackageLockV2 {
                sources: Vec::new(),
                edition: filament_contract_model::CheckedSelection {
                    role: filament_contract_model::CheckedSelectionRole::Edition,
                    definition: filament_contract_model::CheckedArtifactRef {
                        authority: "test".into(),
                        identity: "edition".into(),
                    },
                },
                profile_selections: Vec::new(),
                definition_selections: Vec::new(),
                required_features: Vec::new(),
                dependency_selections: Vec::new(),
                dependency_clock_selections: None,
                refinement_internals: None,
            },
        };
        let make_result = |name: &str| {
            write_clause_run_result(&ClauseRunReport {
                binding: Some(Box::new(RunBinding {
                    package_id: package_id.clone(),
                    claim: None,
                })),
                disposition: ClauseDisposition::MissingName {
                    name: name.to_owned(),
                },
                usage: Default::default(),
                basis: SettlementBasis::Unavailable,
                witness: None,
                state_clause_counterexample: None,
                frame_field_values: None,
                consequent_source_events: Default::default(),
                finite_window: None,
                counterexample: None,
                decisive: None,
                authenticated_temporal_selection: None,
                refused_at: None,
                ledger: None,
            })
            .expect("the typed clause result is valid")
        };
        let original_wire = make_result("Absent");
        let replacement_wire = make_result("Other");
        assert_ne!(original_wire, replacement_wire);

        let decoded = read_native_run_result_bounded(
            &original_wire,
            NativeRunLimits {
                max_input_bytes: 16 * 1024,
                max_working_bytes: 64 * 1024,
            },
        )
        .expect("the original strict /2 document is valid");
        let replacement = read_native_run_result_bounded(
            &replacement_wire,
            NativeRunLimits {
                max_input_bytes: 16 * 1024,
                max_working_bytes: 64 * 1024,
            },
        )
        .expect("the replacement is also a valid /2 document");
        let (NativeRunResult::Clause(original), NativeRunResult::Clause(replacement)) =
            (&decoded, &replacement)
        else {
            panic!("both documents are clause results");
        };
        assert_eq!(original.package_id(), replacement.package_id());
        assert_eq!(original.code(), Some("missing_declaration"));
        assert_eq!(replacement.code(), Some("missing_declaration"));

        let error = validate_result_document_binding(&original_wire, &replacement_wire)
            .expect_err("the replaced result association is refused");
        assert!(matches!(
            &error,
            LiveBoundCoverageError::Producer {
                association: "FSL result",
                ..
            }
        ));
        let retained_run = failed_run(decoded, error);
        let NativeRunResult::Clause(retained) = retained_run.fsl_result() else {
            panic!("the originally decoded result remains available");
        };
        assert_eq!(retained.package_id(), Some(&package_id));
        assert_eq!(retained.code(), Some("missing_declaration"));
        assert_eq!(retained.cause(), Some("missing-name"));
        assert_eq!(retained.basis(), "unavailable");
        assert!(!retained.has_witness());
        assert!(!retained_run.has_qualified_measurements());
        assert!(retained_run.analysis().is_none());
    }

    #[ix_trace_rs::trace("TC-006", "FR-267-AC-5", "FR-267-AC-6", "FR-267-AC-7")]
    #[test]
    fn producer_refusal_is_terminal_before_consumer_callback() {
        let error = LiveBoundCoverageError::Producer {
            association: "generated source",
            detail: "source bytes differ from generation".to_owned(),
        };
        let called = std::cell::Cell::new(false);

        let consumed = consume_after_binding(Some(&error), || {
            called.set(true);
        });

        assert!(consumed.is_none());
        assert!(!called.get());
        assert_eq!(
            error.to_string(),
            "generated source producer failed: source bytes differ from generation"
        );
    }

    #[ix_trace_rs::trace("TC-006", "FR-004-AC-10", "FR-267-AC-5", "FR-267-AC-6", "FR-267-AC-7")]
    #[test]
    fn producer_binding_refuses_replaced_or_missing_associations_before_analysis() {
        let run_root = PathBuf::from("/private/run");
        let package_root = run_root.join("package");
        let campaign_executable = run_root.join("target/debug/live_campaign");
        let profile_root = run_root.join("profiles");
        let profiles = vec![profile_root.join("123.profraw")];
        let foreign_profiles = vec![PathBuf::from("/foreign/123.profraw")];
        let merged_profile = run_root.join("merged.profdata");
        let llvm_cov = PathBuf::from("/toolchain/bin/llvm-cov");
        let source_path = "src/generated/clause.rs";
        let source_bytes = b"generated source";
        let map_path = "src/generated/clause.map.json";
        let map_bytes = b"generated map";
        let matched = || ProducerBinding {
            run_root: &run_root,
            package_root: &package_root,
            campaign_executable: Some(&campaign_executable),
            campaign: ProcessAssociation {
                child_present: true,
                succeeded: true,
            },
            source: Some(ArtifactAssociation {
                path: source_path,
                bytes: source_bytes,
            }),
            expected_source: ArtifactAssociation {
                path: source_path,
                bytes: source_bytes,
            },
            map: Some(ArtifactAssociation {
                path: map_path,
                bytes: map_bytes,
            }),
            expected_map: ArtifactAssociation {
                path: map_path,
                bytes: map_bytes,
            },
            profile_root: Some(&profile_root),
            profiles: Some(&profiles),
            merged_profile: Some(&merged_profile),
            merge: ProcessAssociation {
                child_present: true,
                succeeded: true,
            },
            export_executable: Some(&llvm_cov),
            export: ProcessAssociation {
                child_present: true,
                succeeded: true,
            },
            export_bytes: Some(b"llvm export"),
            version_executable: Some(&llvm_cov),
            tool_version: Some("LLVM version 19"),
        };
        let assert_refuses =
            |binding, expected_association| match validate_producer_binding(binding) {
                Err(LiveBoundCoverageError::Producer { association, .. }) => {
                    assert_eq!(association, expected_association);
                }
                result => panic!("expected refusal for {expected_association}, got {result:?}"),
            };

        assert!(validate_producer_binding(matched()).is_ok());

        let mut replaced_run = matched();
        replaced_run.package_root = Path::new("/foreign/package");
        assert_refuses(replaced_run, "campaign run");
        let mut omitted_run = matched();
        omitted_run.campaign.child_present = false;
        assert_refuses(omitted_run, "campaign run");

        let mut replaced_source = matched();
        replaced_source.source = Some(ArtifactAssociation {
            path: "src/generated/other.rs",
            bytes: source_bytes,
        });
        assert_refuses(replaced_source, "generated source");
        let mut replaced_source_bytes = matched();
        replaced_source_bytes.source = Some(ArtifactAssociation {
            path: source_path,
            bytes: b"replacement source",
        });
        assert_refuses(replaced_source_bytes, "generated source");
        let mut omitted_source = matched();
        omitted_source.source = None;
        assert_refuses(omitted_source, "generated source");

        let mut replaced_map = matched();
        replaced_map.map = Some(ArtifactAssociation {
            path: map_path,
            bytes: b"foreign map",
        });
        assert_refuses(replaced_map, "generated source map");
        let mut omitted_map = matched();
        omitted_map.map = None;
        assert_refuses(omitted_map, "generated source map");

        let mut replaced_profile = matched();
        replaced_profile.profiles = Some(&foreign_profiles);
        assert_refuses(replaced_profile, "campaign profile");
        let mut omitted_profile = matched();
        omitted_profile.profiles = None;
        assert_refuses(omitted_profile, "campaign profile");

        let mut omitted_export_child = matched();
        omitted_export_child.export.child_present = false;
        assert_refuses(omitted_export_child, "LLVM export child");
        let mut omitted_export_stream = matched();
        omitted_export_stream.export_bytes = None;
        assert_refuses(omitted_export_stream, "LLVM export child stdout");

        let mut replaced_tool = matched();
        replaced_tool.version_executable = Some(Path::new("/foreign/llvm-cov"));
        assert_refuses(replaced_tool, "LLVM tool/version");
        let mut omitted_version = matched();
        omitted_version.tool_version = None;
        assert_refuses(omitted_version, "LLVM tool/version");
    }
}
