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

use filament_contract_model::BoundPackage;
use fsl_replay::spine::{read_native_run_result_bounded, NativeRunLimits, NativeRunResult};
use ix_trace_rs::implements;
use serde_json::Value;
use syn::{FnArg, Item, Type};

use crate::{
    evidence::bound_coverage::{
        analyze_live_bound_coverage, ArtifactBytes, BoundCoverageAnalysis, BoundCoverageInputs,
    },
    oracle::bound_v1::{BoundOracleGeneration, GeneratedBoundOracles},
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
    /// FSL refused the original wire document under its strict bounded reader.
    #[error("FSL native-run-result/2 refusal: {0}")]
    FslWire(String),
    /// A package had no generated executable population.
    #[error("live coverage requires a generated executable population")]
    NoExecutable,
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

/// Run one producer invocation and call an in-crate consumer before its private context expires.
///
/// The callback can inspect the typed FSL result and live observations, but cannot construct,
/// clone, serialize, or retain the private binding context.
#[implements("FR-004-AC-10")]
#[implements("FR-004-AC-14")]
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
    .map_err(|error| LiveBoundCoverageError::FslWire(error.to_string()))?;
    let generated = match generated {
        BoundOracleGeneration::Generated(generated) => generated,
        BoundOracleGeneration::NoExecutable(_) => {
            return Ok((
                failed_run(native, LiveBoundCoverageError::NoExecutable),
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
    let mut producer_error = invocation.run_producers().err();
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
    let consumed = consume(&invocation, analysis.as_ref());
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
        Some(consumed),
    ))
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
        modules.push_str("\nfn live_meter() -> filament_exact::Meter {\n    filament_exact::Meter::new(filament_exact::ScalarLimits {\n        integer_bits: u64::MAX, decimal_digits: u64::MAX, scale_expansion: u64::MAX,\n        text_input_bytes: u64::MAX, text_scalars: u64::MAX, normalized_scalars: u64::MAX,\n        unit_edges: u64::MAX, value_occurrences: u64::MAX, work_units: u64::MAX,\n        result_units: u64::MAX,\n    })\n}\n");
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
