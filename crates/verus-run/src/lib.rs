//! Bounded execution and fail-closed interpretation of Verus results.

use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    num::{NonZeroU64, NonZeroUsize},
    ops::RangeInclusive,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use filament_codegen_core::core::artifact::MAX_GENERATED_SOURCE_BYTES;
use filament_codegen_verus_gen::VerusArtifact;
use filament_exact::Cancel;
use filament_process_runner::process::{
    run_bounded_process_with_env_removed, ProcessLimits, ProcessOutcome, ProcessRequest,
};
use filament_process_runner::version::{
    confirm_selected_version, select_supported_version, ToolVersion, ToolVersionSet,
    VersionCheckError,
};
use ix_trace_rs::implements;
#[cfg(test)]
use ix_trace_rs::trace;
use proc_macro2::{TokenStream, TokenTree};
use sha2::{Digest, Sha256};
use syn::visit::Visit;

#[cfg(target_os = "linux")]
mod confined;
#[cfg(target_os = "linux")]
pub use confined::{run_confined_verus, ConfinedVerusFailure, ConfinedVerusRequest, VerusPremise};

/// Verus release accepted by this runner.
pub const SUPPORTED_VERUS_VERSION: &str = "0.2026.11.02.8bf68ee";
/// Rust toolchain selected by this Verus release.
pub const SUPPORTED_VERUS_RUST_TOOLCHAIN: &str = "1.99.1-x86_64-unknown-linux-gnu";

/// Finite resource ceilings applied to both the version probe and verification run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RunLimits {
    pub wall_clock: Duration,
    pub memory_bytes: NonZeroU64,
    pub output_bytes: NonZeroUsize,
}

/// A Verus invocation over one opaque, generator-owned artifact.
#[derive(Debug)]
pub struct VerusRunRequest<'a> {
    pub executable: PathBuf,
    /// The generator-owned artifact supplies the source, target and original source identity.
    pub artifact: &'a VerusArtifact,
    pub limits: RunLimits,
    pub cancel: Cancel,
}

#[derive(Clone, Copy)]
struct ArtifactSource<'a> {
    source_path: &'a Path,
    source_sha256: &'a [u8; 32],
    function: &'a [String],
    generated_source: &'a str,
}

/// A tool completion whose transport owns the bounded capture until the
/// version or verification parser finishes borrowing its streams.
trait PhaseCompletion {
    fn streams(&self) -> Result<(Option<i32>, &[u8], &[u8]), VerusRunOutcome>;
}

impl PhaseCompletion for (Option<i32>, Vec<u8>, Vec<u8>) {
    fn streams(&self) -> Result<(Option<i32>, &[u8], &[u8]), VerusRunOutcome> {
        Ok((self.0, &self.1, &self.2))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum VerifyModuleSelection {
    CrateRoot,
    InlineModule(String),
}

impl VerifyModuleSelection {
    fn from_function(function: &[String]) -> Option<Self> {
        if function.len() < 2 {
            return None;
        }
        Some(if function.len() == 2 {
            Self::CrateRoot
        } else {
            Self::InlineModule(function[..function.len() - 2].join("::"))
        })
    }

    fn result_scope(&self) -> &str {
        match self {
            Self::CrateRoot => "root",
            Self::InlineModule(module) => module,
        }
    }
}

/// The exact command and tool identity are retained with every result.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerusRunRecord {
    pub version: String,
    pub rust_toolchain: String,
    pub executable: PathBuf,
    pub arguments: Vec<OsString>,
    pub selected_function: String,
    pub original_source_path: PathBuf,
    pub original_source_sha256: [u8; 32],
    pub generated_source_sha256: [u8; 32],
}

/// Terminal result. Only `Proved` represents successful proof evidence.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VerusRunOutcome {
    Proved,
    ObligationFailed {
        obligation: String,
    },
    /// Verus's internal SMT resource limit stopped the selected proof.
    Incomplete {
        cause: VerusIncompleteCause,
    },
    /// The pre-run version probe found a different installed verifier version.
    UnsupportedVersion {
        expected_version: String,
        observed_version: String,
    },
    /// Version probes disagreed or named an untested Verus/toolchain pair.
    ToolUnavailable {
        expected: Vec<ToolVersionSet>,
        observed: Vec<ToolVersionSet>,
    },
    /// Verus reported a Rust compilation error before proof obligations ran.
    CompilationFailed {
        diagnostic: String,
    },
    TimedOut,
    /// Execution stopped for cancellation or a bounded-resource cause.
    Stopped {
        cause: VerusStopCause,
    },
    Refused {
        reason: String,
    },
    MissingTool,
}

/// Verifier-internal causes that leave a selected proof incomplete.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VerusIncompleteCause {
    SolverResourceLimit { diagnostic: String },
}

/// Typed process stop causes that cannot establish proof evidence.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VerusStopCause {
    Cancelled { source: filament_exact::CancelCause },
    OutputOverLimit,
    MemoryLimitExceeded,
    MemoryEnforcementUnavailable { detail: String },
    MemoryObservationFailed { detail: String },
    OutputUnread { detail: String },
    InputOverLimit,
    InputUnread { detail: String },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerusRunResult {
    pub record: Option<VerusRunRecord>,
    pub outcome: VerusRunOutcome,
}

/// Verify only the generated bytes and target carried by the selected artifact.
#[implements("FR-059-AC-9")]
#[implements("FR-059-AC-10")]
pub fn run_verus(request: VerusRunRequest<'_>) -> VerusRunResult {
    let artifact = request.artifact;
    run_source_with(
        request.executable,
        ArtifactSource {
            source_path: artifact.library_root(),
            source_sha256: artifact.source_sha256(),
            function: artifact.function(),
            generated_source: &artifact.rust().contents,
        },
        request.limits,
        request.cancel,
        execute,
        Instant::now,
    )
}

#[implements("FR-059-AC-10")]
fn run_source_with(
    executable: PathBuf,
    artifact: ArtifactSource<'_>,
    limits: RunLimits,
    cancel: Cancel,
    execute: impl FnMut(
        &Path,
        Vec<OsString>,
        RunLimits,
        Cancel,
    ) -> Result<(Option<i32>, Vec<u8>, Vec<u8>), VerusRunOutcome>,
    mut now: impl FnMut() -> Instant,
) -> VerusRunResult {
    let Some(deadline) = now().checked_add(limits.wall_clock) else {
        return refused("caller wall-clock duration cannot be represented as a deadline");
    };
    run_source_until(
        executable,
        artifact,
        limits,
        cancel,
        deadline,
        LegacyExecutor(execute),
        now,
    )
}

trait VerusExecutor {
    type Source;
    type Completion: PhaseCompletion;

    fn stage_before_probes(&self) -> bool {
        false
    }
    fn stage(&mut self, bytes: &[u8]) -> Result<Self::Source, VerusRunOutcome>;
    fn source_arguments(&self, source: &Self::Source) -> Vec<OsString>;
    fn execute(
        &mut self,
        executable: &Path,
        arguments: Vec<OsString>,
        limits: RunLimits,
        cancel: Cancel,
        source: Option<&Self::Source>,
    ) -> Result<Self::Completion, VerusRunOutcome>;
}

struct LegacyExecutor<F>(F);

impl<F> VerusExecutor for LegacyExecutor<F>
where
    F: FnMut(
        &Path,
        Vec<OsString>,
        RunLimits,
        Cancel,
    ) -> Result<(Option<i32>, Vec<u8>, Vec<u8>), VerusRunOutcome>,
{
    type Source = tempfile::TempDir;
    type Completion = (Option<i32>, Vec<u8>, Vec<u8>);

    fn stage_before_probes(&self) -> bool {
        true
    }

    fn stage(&mut self, bytes: &[u8]) -> Result<Self::Source, VerusRunOutcome> {
        stage_artifact(bytes).map_err(|error| VerusRunOutcome::Refused {
            reason: format!("could not stage generated artifact: {error}"),
        })
    }

    fn source_arguments(&self, source: &Self::Source) -> Vec<OsString> {
        vec![source.path().join("lib.rs").into_os_string()]
    }

    fn execute(
        &mut self,
        executable: &Path,
        arguments: Vec<OsString>,
        limits: RunLimits,
        cancel: Cancel,
        _: Option<&Self::Source>,
    ) -> Result<Self::Completion, VerusRunOutcome> {
        (self.0)(executable, arguments, limits, cancel)
    }
}

/// All installed phases share the deadline selected by their caller.
#[implements("FR-059-AC-10")]
fn run_source_until(
    executable: PathBuf,
    artifact: ArtifactSource<'_>,
    limits: RunLimits,
    cancel: Cancel,
    deadline: Instant,
    mut executor: impl VerusExecutor,
    mut now: impl FnMut() -> Instant,
) -> VerusRunResult {
    let function = artifact.function;
    let Some(verify_module) = VerifyModuleSelection::from_function(function) else {
        return refused("generator artifact has an invalid Rust target");
    };
    let target = function.join("::");
    let source = match read_bounded_source(artifact.source_path) {
        Ok(source) => source,
        Err(reason) => {
            return refused(format!(
                "artifact original library source is stale: {reason}"
            ))
        }
    };
    let source_sha256: [u8; 32] = Sha256::digest(&source).into();
    if &source_sha256 != artifact.source_sha256 {
        return refused("stale artifact: original library source digest changed");
    }
    let Ok(source) = std::str::from_utf8(&source) else {
        return refused("artifact original library source is not UTF-8");
    };
    if let Err(reason) = validate_user_source(source) {
        return refused(reason);
    }
    let staged = if executor.stage_before_probes() {
        match executor.stage(artifact.generated_source.as_bytes()) {
            Ok(source) => Some(source),
            Err(outcome) => {
                return VerusRunResult {
                    record: None,
                    outcome,
                }
            }
        }
    } else {
        None
    };
    let generated_source_sha256: [u8; 32] =
        Sha256::digest(artifact.generated_source.as_bytes()).into();
    let supported = supported_verus_versions();
    let mut observation = || {
        let completion = executor.execute(
            &executable,
            vec![OsString::from("--version")],
            with_remaining_at(limits, deadline, now()),
            cancel.clone(),
            None,
        )?;
        let (probe_code, probe_out, probe_err) = completion.streams()?;
        if probe_code != Some(0) {
            return Err(VerusRunOutcome::Refused {
                reason: "Verus version probe did not exit successfully".into(),
            });
        }
        parse_verus_versions(probe_out).ok_or_else(|| VerusRunOutcome::Refused {
            reason: format!(
                "unrecognized Verus version response: stdout={:?}, stderr={:?}",
                String::from_utf8_lossy(probe_out),
                String::from_utf8_lossy(probe_err)
            ),
        })
    };
    let selection = match select_supported_version(&supported, observation()) {
        Ok(selection) => selection,
        Err(VersionCheckError::Probe { source, .. }) => {
            return VerusRunResult {
                record: None,
                outcome: source,
            }
        }
        Err(VersionCheckError::Unsupported {
            supported,
            observed,
        }) => {
            return VerusRunResult {
                record: None,
                outcome: VerusRunOutcome::ToolUnavailable {
                    expected: supported,
                    observed,
                },
            }
        }
        Err(VersionCheckError::Disagree {
            supported,
            selected,
            final_observation,
        }) => {
            return VerusRunResult {
                record: None,
                outcome: VerusRunOutcome::ToolUnavailable {
                    expected: supported,
                    observed: vec![selected, final_observation],
                },
            }
        }
    };
    let (Some(version), Some(rust_toolchain)) = (
        version_component(selection.observed(), "Verus").map(str::to_owned),
        version_component(selection.observed(), "Rust toolchain").map(str::to_owned),
    ) else {
        return VerusRunResult {
            record: None,
            outcome: VerusRunOutcome::ToolUnavailable {
                expected: supported.to_vec(),
                observed: vec![selection.observed().clone()],
            },
        };
    };
    let source_after_probe = match read_bounded_source(artifact.source_path) {
        Ok(source) => source,
        Err(reason) => {
            return refused(format!(
                "artifact source changed or became unreadable during the version probe: {reason}"
            ))
        }
    };
    if <[u8; 32]>::from(Sha256::digest(&source_after_probe)) != *artifact.source_sha256 {
        return refused("artifact source changed during the version probe");
    }

    match confirm_selected_version(selection, observation()) {
        Ok(_versions) => {}
        Err(VersionCheckError::Probe { source, .. }) => {
            return VerusRunResult {
                record: None,
                outcome: source,
            }
        }
        Err(VersionCheckError::Unsupported {
            supported,
            observed,
        }) => {
            return VerusRunResult {
                record: None,
                outcome: VerusRunOutcome::ToolUnavailable {
                    expected: supported,
                    observed,
                },
            }
        }
        Err(VersionCheckError::Disagree {
            supported,
            selected,
            final_observation,
        }) => {
            return VerusRunResult {
                record: None,
                outcome: VerusRunOutcome::ToolUnavailable {
                    expected: supported,
                    observed: vec![selected, final_observation],
                },
            }
        }
    }
    let source_after_final_probe = match read_bounded_source(artifact.source_path) {
        Ok(source) => source,
        Err(reason) => {
            return refused(format!(
                "artifact source changed or became unreadable during final version probe: {reason}"
            ))
        }
    };
    if <[u8; 32]>::from(Sha256::digest(&source_after_final_probe)) != *artifact.source_sha256 {
        return refused("artifact source changed during final version probe");
    }
    let staged =
        match staged.map_or_else(|| executor.stage(artifact.generated_source.as_bytes()), Ok) {
            Ok(staged) => staged,
            Err(outcome) => {
                return VerusRunResult {
                    record: None,
                    outcome,
                }
            }
        };
    let mut arguments = executor.source_arguments(&staged);
    let lib = PathBuf::from(&arguments[0]);
    arguments
        .extend(["--crate-type=lib", "--edition=2021", "--num-threads", "1"].map(OsString::from));
    match &verify_module {
        VerifyModuleSelection::CrateRoot => arguments.push(OsString::from("--verify-root")),
        VerifyModuleSelection::InlineModule(module) => {
            arguments.push(OsString::from("--verify-only-module"));
            arguments.push(OsString::from(module));
        }
    }
    arguments.extend([
        OsString::from("--verify-function"),
        OsString::from(target.rsplit("::").next().unwrap_or_default()),
        OsString::from("--output-json"),
    ]);
    let record = VerusRunRecord {
        version,
        rust_toolchain,
        executable: executable.clone(),
        arguments: arguments.clone(),
        selected_function: target.clone(),
        original_source_path: artifact.source_path.to_owned(),
        original_source_sha256: *artifact.source_sha256,
        generated_source_sha256,
    };
    let run = executor.execute(
        &executable,
        arguments,
        with_remaining_at(limits, deadline, now()),
        cancel,
        Some(&staged),
    );
    let outcome = match run {
        Ok(completion) => match completion.streams() {
            Ok((exit_code, stdout, stderr)) => classify_verification_completion(
                exit_code,
                stdout,
                stderr,
                &verify_module,
                &target,
                &lib,
                artifact.generated_source,
            ),
            Err(outcome) => outcome,
        },
        Err(outcome) => outcome,
    };
    VerusRunResult {
        record: Some(record),
        outcome,
    }
}

fn recognized_verus_release(version: &str) -> bool {
    let parts = version.split('.').collect::<Vec<_>>();
    let ["0", year, month, day, revision] = parts.as_slice() else {
        return false;
    };
    year.len() == 4
        && year.chars().all(|character| character.is_ascii_digit())
        && month.len() == 2
        && month.chars().all(|character| character.is_ascii_digit())
        && month
            .parse::<u8>()
            .is_ok_and(|month| (1..=12).contains(&month))
        && day.len() == 2
        && day.chars().all(|character| character.is_ascii_digit())
        && day.parse::<u8>().is_ok_and(|day| (1..=31).contains(&day))
        && revision.len() == 7
        && revision
            .chars()
            .all(|character| character.is_ascii_hexdigit())
}

fn supported_verus_versions() -> Vec<ToolVersionSet> {
    vec![ToolVersionSet::new([
        ToolVersion::new("Verus", SUPPORTED_VERUS_VERSION),
        ToolVersion::new("Rust toolchain", SUPPORTED_VERUS_RUST_TOOLCHAIN),
    ])]
}

fn parse_verus_versions(stdout: &[u8]) -> Option<ToolVersionSet> {
    let stdout = std::str::from_utf8(stdout).ok()?;
    let component = |prefix: &str, name: &str, validate: fn(&str) -> bool| {
        let values = stdout
            .lines()
            .map(str::trim)
            .filter_map(|line| line.strip_prefix(prefix))
            .map(str::trim)
            .collect::<Vec<_>>();
        let [value] = values.as_slice() else {
            return None;
        };
        let mut fields = value.split_whitespace();
        let release = fields.next()?;
        let annotation = fields.collect::<Vec<_>>().join(" ");
        if (!annotation.is_empty()
            && annotation != "(overridden by environment variable RUSTUP_TOOLCHAIN)")
            || !validate(release)
        {
            return None;
        }
        Some(ToolVersion::new(name, release))
    };
    Some(ToolVersionSet::new([
        component("Version:", "Verus", recognized_verus_release)?,
        component("Toolchain:", "Rust toolchain", recognized_rust_toolchain)?,
    ]))
}

fn recognized_rust_toolchain(value: &str) -> bool {
    let Some((version, target)) = value.split_once('-') else {
        return false;
    };
    let version_parts = version.split('.').collect::<Vec<_>>();
    version_parts.len() >= 3
        && version_parts.iter().all(|part| {
            !part.is_empty() && part.chars().all(|character| character.is_ascii_digit())
        })
        && !target.is_empty()
        && target
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
}

fn version_component<'a>(versions: &'a ToolVersionSet, component: &str) -> Option<&'a str> {
    versions
        .versions()
        .iter()
        .find(|version| version.component() == component)
        .map(ToolVersion::release)
}

fn stage_artifact(contents: &[u8]) -> std::io::Result<tempfile::TempDir> {
    let directory = tempfile::Builder::new()
        .prefix("verus-artifact-")
        .tempdir()?;
    let path = directory.path().join("lib.rs");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    file.write_all(contents)?;
    file.sync_all()?;
    drop(file);
    let mut permissions = fs::metadata(&path)?.permissions();
    permissions.set_readonly(true);
    fs::set_permissions(path, permissions)?;
    Ok(directory)
}

fn read_bounded_source(path: &Path) -> Result<Vec<u8>, &'static str> {
    if !path.is_absolute() {
        return Err("source path is not absolute");
    }
    let path_metadata =
        fs::symlink_metadata(path).map_err(|_| "source metadata could not be read")?;
    if !path_metadata.file_type().is_file() {
        return Err("source is not a regular file");
    }
    if path_metadata.len() > MAX_GENERATED_SOURCE_BYTES as u64 {
        return Err("source exceeds the generator byte limit");
    }
    let file = open_regular_source(path).map_err(|_| "source file could not be opened")?;
    let metadata = file
        .metadata()
        .map_err(|_| "source metadata could not be read")?;
    if !metadata.is_file() {
        return Err("source is not a regular file");
    }
    if metadata.len() > MAX_GENERATED_SOURCE_BYTES as u64 {
        return Err("source exceeds the generator byte limit");
    }
    let capacity = usize::try_from(metadata.len()).unwrap_or(MAX_GENERATED_SOURCE_BYTES);
    let mut bytes = Vec::with_capacity(capacity);
    file.take((MAX_GENERATED_SOURCE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "source bytes could not be read")?;
    if bytes.len() > MAX_GENERATED_SOURCE_BYTES {
        return Err("source exceeds the generator byte limit");
    }
    Ok(bytes)
}

#[cfg(unix)]
fn open_regular_source(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;

    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)
}

#[cfg(not(unix))]
fn open_regular_source(path: &Path) -> std::io::Result<File> {
    File::open(path)
}

fn validate_user_source(source: &str) -> Result<(), String> {
    let parsed = syn::parse_file(source).map_err(|_| {
        "unsupported user source: Rust source does not parse as a closed file".to_owned()
    })?;
    let mut collector = LocalSymbolCollector::default();
    collector.visit_file(&parsed);
    let mut audit = SourceAudit {
        refusal: None,
        symbols: collector.symbols,
        modules: Vec::new(),
        current_impl: None,
        function_bindings: Vec::new(),
        constant_context_depth: 0,
    };
    audit.visit_file(&parsed);
    match audit.refusal {
        Some(reason) => Err(reason.to_owned()),
        None => Ok(()),
    }
}

#[derive(Default)]
struct LocalSymbols {
    functions: HashMap<(Vec<String>, String), usize>,
    methods: HashMap<(Vec<String>, String, String), usize>,
    constructors: HashSet<(Vec<String>, String)>,
}

#[derive(Default)]
struct LocalSymbolCollector {
    symbols: LocalSymbols,
    modules: Vec<String>,
    current_impl: Option<String>,
    function_depth: usize,
}

fn type_path_segments(ty: &syn::Type) -> Option<Vec<String>> {
    let syn::Type::Path(path) = ty else {
        return None;
    };
    (path.qself.is_none()).then(|| {
        path.path
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect()
    })
}

impl LocalSymbolCollector {
    fn add_function(&mut self, name: String) {
        *self
            .symbols
            .functions
            .entry((self.modules.clone(), name))
            .or_default() += 1;
    }

    fn add_constructor(&mut self, name: String) {
        self.symbols
            .constructors
            .insert((self.modules.clone(), name));
    }
}

impl<'ast> Visit<'ast> for LocalSymbolCollector {
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if let Some((_, items)) = &item.content {
            self.modules.push(item.ident.to_string());
            for item in items {
                self.visit_item(item);
            }
            self.modules.pop();
        }
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        if self.function_depth == 0 && self.current_impl.is_none() {
            self.add_function(item.sig.ident.to_string());
        }
        self.function_depth += 1;
        syn::visit::visit_item_fn(self, item);
        self.function_depth -= 1;
    }

    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        if item.trait_.is_some() {
            return;
        }
        let Some(type_name) =
            type_path_segments(item.self_ty.as_ref()).and_then(|p| p.last().cloned())
        else {
            return;
        };
        let previous = self.current_impl.replace(type_name);
        syn::visit::visit_item_impl(self, item);
        self.current_impl = previous;
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        if self.function_depth == 0 {
            if let Some(type_name) = &self.current_impl {
                *self
                    .symbols
                    .methods
                    .entry((
                        self.modules.clone(),
                        type_name.clone(),
                        item.sig.ident.to_string(),
                    ))
                    .or_default() += 1;
            }
        }
        self.function_depth += 1;
        syn::visit::visit_impl_item_fn(self, item);
        self.function_depth -= 1;
    }

    fn visit_item_struct(&mut self, item: &'ast syn::ItemStruct) {
        if matches!(item.fields, syn::Fields::Unnamed(_)) {
            self.add_constructor(item.ident.to_string());
        }
        syn::visit::visit_item_struct(self, item);
    }

    fn visit_item_enum(&mut self, item: &'ast syn::ItemEnum) {
        for variant in &item.variants {
            if matches!(variant.fields, syn::Fields::Unnamed(_)) {
                let mut path = self.modules.clone();
                path.push(item.ident.to_string());
                path.push(variant.ident.to_string());
                self.symbols.constructors.insert((path, String::new()));
            }
        }
        syn::visit::visit_item_enum(self, item);
    }
}

struct SourceAudit {
    refusal: Option<&'static str>,
    symbols: LocalSymbols,
    modules: Vec<String>,
    current_impl: Option<String>,
    function_bindings: Vec<HashSet<String>>,
    constant_context_depth: usize,
}

impl SourceAudit {
    #[implements("FR-059-AC-9")]
    fn callable_is_local(&self, path: &syn::Path) -> bool {
        if path.segments.is_empty() || path.leading_colon.is_some() {
            return false;
        }
        let mut parts = path
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect::<Vec<_>>();
        let self_qualified = parts.first().is_some_and(|part| part == "Self");
        if self_qualified {
            let Some(type_name) = &self.current_impl else {
                return false;
            };
            parts[0] = type_name.clone();
        }
        let base = if parts.first().is_some_and(|part| part == "crate") {
            parts.remove(0);
            Vec::new()
        } else if parts.first().is_some_and(|part| part == "self") {
            parts.remove(0);
            self.modules.clone()
        } else if parts.first().is_some_and(|part| part == "super") {
            parts.remove(0);
            self.modules
                .get(..self.modules.len().saturating_sub(1))
                .unwrap_or_default()
                .to_vec()
        } else {
            self.modules.clone()
        };
        if parts.is_empty() {
            return false;
        }
        let mut path = base;
        path.extend(parts.iter().cloned());
        let function_name = path.last().cloned().unwrap_or_default();
        let function_owner = path[..path.len().saturating_sub(1)].to_vec();
        let function_key = (function_owner.clone(), function_name.clone());
        if self.symbols.functions.get(&function_key) == Some(&1)
            || self.symbols.constructors.contains(&function_key)
        {
            return true;
        }
        let mut variant_owner = function_owner.clone();
        if variant_owner.is_empty() {
            variant_owner = self.modules.clone();
        }
        variant_owner.push(function_name.clone());
        if self
            .symbols
            .constructors
            .contains(&(variant_owner, String::new()))
        {
            return true;
        }
        if self_qualified && parts.len() == 2 {
            let method_name = parts.last().cloned().unwrap_or_default();
            let type_name = parts[parts.len() - 2].clone();
            return self
                .symbols
                .methods
                .get(&(self.modules.clone(), type_name, method_name))
                == Some(&1);
        }
        false
    }

    fn shadowed_first_path_segment(&self, path: &syn::Path) -> bool {
        let Some(first) = path.segments.first() else {
            return false;
        };
        let name = first.ident.to_string();
        self.function_bindings
            .iter()
            .any(|bindings| bindings.contains(&name))
    }
}

#[derive(Default)]
struct FunctionBindings {
    names: HashSet<String>,
}

impl FunctionBindings {
    fn for_signature_and_body(signature: &syn::Signature, body: &syn::Block) -> HashSet<String> {
        let mut bindings = Self::default();
        for input in &signature.inputs {
            bindings.visit_fn_arg(input);
        }
        bindings.visit_block(body);
        bindings.names
    }
}

impl<'ast> Visit<'ast> for FunctionBindings {
    fn visit_pat_ident(&mut self, pattern: &'ast syn::PatIdent) {
        self.names.insert(pattern.ident.to_string());
        syn::visit::visit_pat_ident(self, pattern);
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        self.names.insert(item.sig.ident.to_string());
        syn::visit::visit_item_fn(self, item);
    }

    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        self.names.insert(item.ident.to_string());
        syn::visit::visit_item_mod(self, item);
    }

    fn visit_item_const(&mut self, item: &'ast syn::ItemConst) {
        self.names.insert(item.ident.to_string());
        syn::visit::visit_item_const(self, item);
    }

    fn visit_item_static(&mut self, item: &'ast syn::ItemStatic) {
        self.names.insert(item.ident.to_string());
        syn::visit::visit_item_static(self, item);
    }

    fn visit_item_type(&mut self, item: &'ast syn::ItemType) {
        self.names.insert(item.ident.to_string());
        syn::visit::visit_item_type(self, item);
    }

    fn visit_item_struct(&mut self, item: &'ast syn::ItemStruct) {
        self.names.insert(item.ident.to_string());
        syn::visit::visit_item_struct(self, item);
    }

    fn visit_item_enum(&mut self, item: &'ast syn::ItemEnum) {
        self.names.insert(item.ident.to_string());
        syn::visit::visit_item_enum(self, item);
    }

    fn visit_item_union(&mut self, item: &'ast syn::ItemUnion) {
        self.names.insert(item.ident.to_string());
        syn::visit::visit_item_union(self, item);
    }

    fn visit_item_trait(&mut self, item: &'ast syn::ItemTrait) {
        self.names.insert(item.ident.to_string());
        syn::visit::visit_item_trait(self, item);
    }
}

impl<'ast> Visit<'ast> for SourceAudit {
    fn visit_attribute(&mut self, attribute: &'ast syn::Attribute) {
        if attribute.path().segments.len() == 2
            && attribute.path().segments[0].ident == "verifier"
            && attribute.path().segments[1].ident == "external_body"
        {
            self.refusal = Some("refused user assumption: verifier::external_body");
            return;
        }
        if !attribute.path().is_ident("doc") && self.refusal.is_none() {
            self.refusal =
                Some("unsupported user source: attributes are outside the closed source boundary");
        }
        syn::visit::visit_attribute(self, attribute);
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if (self.function_bindings.is_empty() || self.constant_context_depth > 0)
            && self.refusal.is_none()
        {
            self.refusal =
                Some("unsupported user source: call is outside an audited function body");
        }
        if self.function_bindings.is_empty() || self.constant_context_depth > 0 {
            syn::visit::visit_expr_call(self, call);
            return;
        }
        let target = match call.func.as_ref() {
            syn::Expr::Path(path) if path.qself.is_none() => Some(&path.path),
            _ => None,
        };
        if let Some(path) = target {
            if path.leading_colon.is_some() {
                if self.refusal.is_none() {
                    self.refusal =
                        Some("unsupported user source: absolute callable paths are unresolved");
                }
                syn::visit::visit_expr_call(self, call);
                return;
            }
            if self.shadowed_first_path_segment(path) {
                if self.refusal.is_none() {
                    self.refusal = Some(
                        "unsupported user source: callable path is shadowed by a lexical binding",
                    );
                }
                syn::visit::visit_expr_call(self, call);
                return;
            }
            if self.callable_is_local(path) {
                syn::visit::visit_expr_call(self, call);
                return;
            }
            if path.segments.len() == 1 {
                let name = path.segments[0].ident.to_string();
                if name == "assume" {
                    self.refusal = Some("refused user assumption: assume call");
                    syn::visit::visit_expr_call(self, call);
                    return;
                }
                if name == "admit" {
                    self.refusal = Some("refused user assumption: admit call");
                    syn::visit::visit_expr_call(self, call);
                    return;
                }
            }
        }
        if self.refusal.is_none() {
            self.refusal = Some("unsupported user source: callable target has no local owner");
        }
        syn::visit::visit_expr_call(self, call);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if (self.function_bindings.is_empty() || self.constant_context_depth > 0)
            && self.refusal.is_none()
        {
            self.refusal =
                Some("unsupported user source: call is outside an audited function body");
        }
        if self.function_bindings.is_empty() || self.constant_context_depth > 0 {
            syn::visit::visit_expr_method_call(self, call);
            return;
        }
        let is_self = matches!(call.receiver.as_ref(), syn::Expr::Path(path) if path.qself.is_none() && path.path.is_ident("self"));
        let owned = is_self
            && self.current_impl.as_ref().is_some_and(|type_name| {
                self.symbols.methods.get(&(
                    self.modules.clone(),
                    type_name.clone(),
                    call.method.to_string(),
                )) == Some(&1)
            });
        if !owned && self.refusal.is_none() {
            self.refusal =
                Some("unsupported user source: method-call target has no established local owner");
        }
        syn::visit::visit_expr_method_call(self, call);
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        for attribute in &item.attrs {
            self.visit_attribute(attribute);
        }
        self.visit_visibility(&item.vis);
        self.visit_signature(&item.sig);
        self.function_bindings
            .push(FunctionBindings::for_signature_and_body(
                &item.sig,
                &item.block,
            ));
        self.visit_block(&item.block);
        self.function_bindings.pop();
    }

    fn visit_item_const(&mut self, item: &'ast syn::ItemConst) {
        self.constant_context_depth += 1;
        syn::visit::visit_item_const(self, item);
        self.constant_context_depth -= 1;
    }

    fn visit_item_static(&mut self, item: &'ast syn::ItemStatic) {
        self.constant_context_depth += 1;
        syn::visit::visit_item_static(self, item);
        self.constant_context_depth -= 1;
    }

    fn visit_impl_item_const(&mut self, item: &'ast syn::ImplItemConst) {
        self.constant_context_depth += 1;
        syn::visit::visit_impl_item_const(self, item);
        self.constant_context_depth -= 1;
    }

    fn visit_item_enum(&mut self, item: &'ast syn::ItemEnum) {
        self.constant_context_depth += 1;
        syn::visit::visit_item_enum(self, item);
        self.constant_context_depth -= 1;
    }

    fn visit_expr_const(&mut self, expression: &'ast syn::ExprConst) {
        self.constant_context_depth += 1;
        syn::visit::visit_expr_const(self, expression);
        self.constant_context_depth -= 1;
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if mac
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "assume_specification")
            && mac.path.segments.len() == 1
        {
            self.refusal = Some("refused user assumption: assume_specification macro");
        } else if self.refusal.is_none() {
            self.refusal = Some(
                "unsupported user source: macro invocation is outside the closed source boundary",
            );
        }
        syn::visit::visit_macro(self, mac);
    }

    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        for attribute in &item.attrs {
            self.visit_attribute(attribute);
        }
        if item.content.is_none() && self.refusal.is_none() {
            self.refusal = Some("unsupported user source: out-of-line modules are not allowed");
        }
        if let Some((_, items)) = &item.content {
            self.modules.push(item.ident.to_string());
            for item in items {
                self.visit_item(item);
            }
            self.modules.pop();
        }
    }

    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        if item.trait_.is_some() {
            if self.refusal.is_none() {
                self.refusal = Some("unsupported user source: trait implementations are outside the closed source boundary");
            }
            return;
        }
        let Some(type_segments) = type_path_segments(item.self_ty.as_ref()) else {
            if self.refusal.is_none() {
                self.refusal =
                    Some("unsupported user source: implementation owner is not a local type path");
            }
            return;
        };
        if type_segments.len() != 1 {
            if self.refusal.is_none() {
                self.refusal = Some(
                    "unsupported user source: qualified inherent implementation owner is unresolved",
                );
            }
            return;
        }
        let type_name = type_segments[0].clone();
        let previous = self.current_impl.replace(type_name);
        syn::visit::visit_item_impl(self, item);
        self.current_impl = previous;
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        for attribute in &item.attrs {
            self.visit_attribute(attribute);
        }
        self.visit_visibility(&item.vis);
        self.visit_signature(&item.sig);
        self.function_bindings
            .push(FunctionBindings::for_signature_and_body(
                &item.sig,
                &item.block,
            ));
        self.visit_block(&item.block);
        self.function_bindings.pop();
    }

    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        if self.refusal.is_none() {
            self.refusal =
                Some("unsupported user source: imports are outside the closed source boundary");
        }
        syn::visit::visit_item_use(self, item);
    }

    fn visit_item_extern_crate(&mut self, item: &'ast syn::ItemExternCrate) {
        if self.refusal.is_none() {
            self.refusal = Some(
                "unsupported user source: external crates are outside the closed source boundary",
            );
        }
        syn::visit::visit_item_extern_crate(self, item);
    }

    fn visit_item_foreign_mod(&mut self, item: &'ast syn::ItemForeignMod) {
        if self.refusal.is_none() {
            self.refusal = Some("unsupported user source: foreign declarations are outside the closed source boundary");
        }
        syn::visit::visit_item_foreign_mod(self, item);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use filament_codegen_verus_gen::{
        generate_verus_operation_contract, VerusEmissionKind, VerusGenerationRequest,
    };
    use filament_exact::{Bounds, Cancel, StorageBudget, StorageClass, ValueLimits};
    use filament_semantic_value::{
        checking::{CheckMode, CheckingLimits},
        provenance::OccurrenceKey,
    };
    use fsl_foundation::SourceIdentity;
    use fsl_package::{export_bindings, CheckedPackage};
    use fsl_semantics::check::PackageDeclarations;
    use std::{
        fs,
        sync::atomic::{AtomicUsize, Ordering},
        sync::OnceLock,
    };

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    const MODEL_PATH: &str =
        "proposals/conformance-corpus-v1/fixtures/frame-replay-structural/model.semantic-ir.json";
    const RELATION: &str = r#"
abstraction A using v {
    type Config::ConfigVersion to "store::Version" { versionNumber to "number" means Int[0, 1000]; };
    population Config::config_history to "store::history";
    operation Config::ConfigVersion::attemptUpdate to "store::Version::attempt_update" receiver "self" ();
}
"#;
    const CLAUSE: &str = "(result implies convert<Integer>(self.versionNumber) = pre(self.versionNumber) + 1) and (not result implies self.versionNumber = pre(self.versionNumber))";

    fn request_owners() -> (Bounds, StorageBudget) {
        (
            Bounds::new(
                ValueLimits {
                    integer_bits: 4096,
                    decimal_digits: 4096,
                    scale_expansion: 4096,
                    text_input_bytes: 1 << 20,
                    text_scalars: 1 << 20,
                    normalized_scalars: 1 << 20,
                    unit_edges: 1 << 20,
                    value_occurrences: 1 << 20,
                },
                Cancel::default(),
            ),
            StorageBudget::new(StorageClass::Workspace, 1 << 24),
        )
    }

    #[test]
    fn summary_accepts_only_the_selected_function_detail() {
        let exact = output_json(1, 0, false);
        let target = "store::Version::attempt_update";
        assert!(recognized_success(&exact, "store", target));
        assert!(!recognized_success(
            &output_json(0, 0, false),
            "other",
            target
        ));
        assert!(!recognized_success(
            &exact,
            "other",
            "other::Other::attempt_update"
        ));
        assert!(!recognized_success(
            &output_json(0, 1, false),
            "store",
            "store::Version::unrelated"
        ));
        assert!(!recognized_success(
            &output_json(2, 0, false),
            "store",
            target
        ));
        assert!(!recognized_success(
            &output_json(1, 2, false),
            "store",
            target
        ));
        assert!(!recognized_success(
            &output_json(1, 0, true),
            "store",
            target
        ));
        assert!(!recognized_success(b"not json", "store", target));
        assert!(!recognized_success(&exact, "", target));
        assert!(!recognized_success(&exact, "store", ""));
    }

    #[test]
    #[trace("FR-059-AC-9", "FSpec-FR-350-AC-11", "TC-072")]
    fn source_audit_refuses_each_assumption_form_and_closed_boundary_escape() {
        for (source, expected) in [
            ("fn f() { assume(true); }", "assume call"),
            ("fn f() { admit(); }", "admit call"),
            (
                "#[verifier::external_body] fn f() {}",
                "verifier::external_body",
            ),
            (
                "assume_specification! { fn f() {} }",
                "assume_specification macro",
            ),
        ] {
            assert!(validate_user_source(source).unwrap_err().contains(expected));
        }
        for source in [
            "mod external;",
            "include!(\"other.rs\");",
            "#[cfg(test)] fn f() {}",
            "use verifier::*;",
            "extern crate verifier;",
            "extern \"C\" { fn hidden(); }",
            "other::assume_specification!();",
            "fn f() { unowned_assumption(); }",
            "fn f() { value.unknown_method(); }",
            "struct Thing; impl crate::Thing { fn method() {} }",
            "struct Thing; impl Thing { fn method() {} } fn call() { Thing::method(); }",
        ] {
            assert!(validate_user_source(source)
                .unwrap_err()
                .contains("unsupported user source"));
        }
        assert!(validate_user_source(
            "// assume(true)\nconst TEXT: &str = \"admit()\"; mod helper { fn assume() {} fn calls() { assume(); } } fn assume() {} fn admit() {} fn assume_value() {} fn f() { assume(); admit(); assume_value(); helper::assume(); helper::calls(); }"
        )
        .is_ok());
    }

    fn output_json(verified: u64, errors: u64, entire_crate: bool) -> Vec<u8> {
        serde_json::json!({
            "verification-results": {
                "is-verifying-entire-crate": entire_crate,
                "encountered-error": errors > 0,
                "encountered-vir-error": false,
                "verified": verified,
                "errors": errors,
            },
            "func-details": {
                "lib::store::Version::attempt_update": {
                    "obligation_proof_notes": [],
                    "failed_proof_notes": []
                },
                "vstd::helper": {
                    "obligation_proof_notes": [],
                    "failed_proof_notes": []
                }
            }
        })
        .to_string()
        .into_bytes()
    }

    fn completion_json(errors: u64, encountered_error: bool, include_target: bool) -> Vec<u8> {
        let mut details = serde_json::Map::new();
        if include_target {
            details.insert(
                "lib::store::Version::attempt_update".into(),
                serde_json::json!({
                    "obligation_proof_notes": [],
                    "failed_proof_notes": []
                }),
            );
        }
        serde_json::json!({
            "verification-results": {
                "is-verifying-entire-crate": false,
                "encountered-vir-error": false,
                "verified": 0,
                "errors": errors,
                "encountered-error": encountered_error
            },
            "func-details": details,
            "verus": {"version": SUPPORTED_VERUS_VERSION}
        })
        .to_string()
        .into_bytes()
    }

    fn run_completion_at_runner_seam(stdout: Vec<u8>, stderr: &str) -> VerusRunResult {
        let original = "pub mod store { pub struct Version { pub number: i64 } impl Version { pub fn attempt_update(&mut self) -> bool { true } } }\n";
        let generated = "use ::vstd::prelude::*;\n::vstd::prelude::verus! {\npub mod store {\n    pub struct Version { pub number: i64 }\n    impl Version {\n        pub fn attempt_update(&mut self) -> bool { true }\n    }\n}\n}\n";
        let function = vec!["store".into(), "Version".into(), "attempt_update".into()];
        let selection = VerifyModuleSelection::from_function(&function).unwrap();
        let target_line =
            selected_function_lines(generated, &selection, "store::Version::attempt_update")
                .map(|lines| *lines.start())
                .unwrap_or(1);
        let (path, digest) = fixture(original);
        let generated = generated.to_owned();
        let stderr = stderr.to_owned();
        let start = Instant::now();
        let result = run_source_with(
            executable(),
            ArtifactSource {
                source_path: &path,
                source_sha256: &digest,
                function: &function,
                generated_source: &generated,
            },
            limits(Duration::from_secs(10)),
            Cancel::new(),
            move |_, args, _, _| {
                if args == [OsString::from("--version")] {
                    Ok((
                        Some(0),
                        format!("Verus\n  Version: {SUPPORTED_VERUS_VERSION}\n  Toolchain: {SUPPORTED_VERUS_RUST_TOOLCHAIN} (overridden by environment variable RUSTUP_TOOLCHAIN)\n").into_bytes(),
                        vec![],
                    ))
                } else {
                    let staged_path = PathBuf::from(&args[0]);
                    let stderr = stderr
                        .replace("$STAGED", &staged_path.display().to_string())
                        .replace("$LINE", &target_line.to_string())
                        .into_bytes();
                    Ok((Some(1), stdout.clone(), stderr))
                }
            },
            || start,
        );
        fs::remove_file(path).unwrap();
        result
    }

    #[test]
    fn caller_deadline_is_shared_across_probe_and_proof() {
        use std::cell::Cell;

        let (path, digest) = fixture("mod store { struct Version; impl Version { fn attempt_update() {} fn unrelated() {} } }\n");
        let function = vec!["store".into(), "Version".into(), "attempt_update".into()];
        let generated =
            "pub mod store { pub struct Version; impl Version { fn attempt_update() {} } }";
        let start = Instant::now();
        let elapsed = Cell::new(Duration::from_secs(10));
        let mut observed = Vec::new();
        let result = run_source_until(
            executable(),
            ArtifactSource {
                source_path: &path,
                source_sha256: &digest,
                function: &function,
                generated_source: generated,
            },
            limits(Duration::from_secs(60)),
            Cancel::new(),
            start + Duration::from_secs(60),
            LegacyExecutor(
                |_: &Path, args: Vec<OsString>, limits: RunLimits, _: Cancel| {
                    observed.push((args.clone(), limits.wall_clock));
                    if args == [OsString::from("--version")] {
                        elapsed.set(Duration::from_secs(30));
                        Ok((
                        Some(0),
                        format!("Version: {SUPPORTED_VERUS_VERSION}\nToolchain: {SUPPORTED_VERUS_RUST_TOOLCHAIN}").into_bytes(),
                        vec![],
                    ))
                    } else {
                        let staged = PathBuf::from(&args[0]);
                        assert_ne!(staged, path);
                        assert_eq!(fs::read(&staged).unwrap(), generated.as_bytes());
                        assert!(args.windows(2).any(|w| {
                            w == [
                                OsString::from("--verify-only-module"),
                                OsString::from("store"),
                            ]
                        }));
                        assert!(args.windows(2).any(|w| w
                            == [
                                OsString::from("--verify-function"),
                                OsString::from("attempt_update")
                            ]));
                        Ok((Some(0), output_json(1, 0, false), vec![]))
                    }
                },
            ),
            || start + elapsed.get(),
        );
        assert_eq!(result.outcome, VerusRunOutcome::Proved);
        assert_eq!(observed[0].1, Duration::from_secs(50));
        assert_eq!(observed[1].1, Duration::from_secs(30));
        assert_eq!(observed[2].1, Duration::from_secs(30));
        assert_eq!(observed.len(), 3, "two version probes precede proof launch");
        assert_eq!(
            result.record.as_ref().unwrap().rust_toolchain,
            SUPPORTED_VERUS_RUST_TOOLCHAIN
        );
        let _ = fs::remove_file(path);
    }

    #[test]
    #[trace("FR-059-AC-9", "TC-072")]
    fn source_changed_during_final_version_probe_skips_proof_and_record() {
        let (path, digest) = fixture("fn f() {}\n");
        let function = vec!["root".into(), "f".into()];
        let mut version_probes = 0;
        let result = run_source_with(
            executable(),
            ArtifactSource {
                source_path: &path,
                source_sha256: &digest,
                function: &function,
                generated_source: "fn f() {}",
            },
            limits(Duration::from_secs(10)),
            Cancel::new(),
            |_, args, _, _| {
                if args == [OsString::from("--version")] {
                    version_probes += 1;
                    if version_probes == 2 {
                        fs::write(&path, "fn f() { /* changed */ }\n").unwrap();
                    }
                    Ok((Some(0), format!("Version: {SUPPORTED_VERUS_VERSION}\nToolchain: {SUPPORTED_VERUS_RUST_TOOLCHAIN}").into_bytes(), vec![]))
                } else {
                    panic!("source changed during final probe; proof must not launch")
                }
            },
            Instant::now,
        );
        assert!(result.record.is_none());
        assert!(
            matches!(result.outcome, VerusRunOutcome::Refused { reason } if reason.contains("final version probe"))
        );
        assert_eq!(version_probes, 2);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn verifier_stages_only_after_both_version_observations() {
        struct StageWitness {
            probes: u8,
        }
        impl VerusExecutor for StageWitness {
            type Source = Vec<u8>;
            type Completion = (Option<i32>, Vec<u8>, Vec<u8>);

            fn stage(&mut self, generated: &[u8]) -> Result<Self::Source, VerusRunOutcome> {
                assert_eq!(self.probes, 2);
                Ok(generated.to_vec())
            }

            fn source_arguments(&self, _: &Self::Source) -> Vec<OsString> {
                vec![
                    "/proc/self/fd/39".into(),
                    "--crate-name".into(),
                    "lib".into(),
                ]
            }

            fn execute(
                &mut self,
                _: &Path,
                args: Vec<OsString>,
                _: RunLimits,
                _: Cancel,
                source: Option<&Self::Source>,
            ) -> Result<Self::Completion, VerusRunOutcome> {
                if args == [OsString::from("--version")] {
                    assert!(source.is_none());
                    self.probes += 1;
                    return Ok((Some(0), format!("Version: {SUPPORTED_VERUS_VERSION}\nToolchain: {SUPPORTED_VERUS_RUST_TOOLCHAIN}").into_bytes(), vec![]));
                }
                assert_eq!(args[0], "/proc/self/fd/39");
                assert_eq!(args[1], "--crate-name");
                assert_eq!(args[2], "lib");
                assert_eq!(source.unwrap(), b"fn f() {}");
                let mut result: serde_json::Value =
                    serde_json::from_slice(&output_json(1, 0, false)).unwrap();
                result["func-details"]["lib::root::f"] = serde_json::json!({
                    "obligation_proof_notes": [],
                    "failed_proof_notes": []
                });
                Ok((Some(0), serde_json::to_vec(&result).unwrap(), vec![]))
            }
        }

        let (path, digest) = fixture("fn f() {}\n");
        let function = vec!["root".into(), "f".into()];
        let started = Instant::now();
        let result = run_source_until(
            executable(),
            ArtifactSource {
                source_path: &path,
                source_sha256: &digest,
                function: &function,
                generated_source: "fn f() {}",
            },
            limits(Duration::from_secs(10)),
            Cancel::new(),
            started + Duration::from_secs(10),
            StageWitness { probes: 0 },
            || started,
        );
        assert_eq!(result.outcome, VerusRunOutcome::Proved);
        assert_eq!(result.record.unwrap().arguments[0], "/proc/self/fd/39");
        fs::remove_file(path).unwrap();
    }

    #[test]
    #[trace("FR-059-AC-9", "TC-072")]
    fn inline_module_named_root_uses_module_selection_not_crate_root() {
        let (path, digest) =
            fixture("mod root { struct Version; impl Version { fn attempt_update() {} } }\n");
        let function = vec!["root".into(), "Version".into(), "attempt_update".into()];
        let proof_args = std::cell::RefCell::new(None);
        let result = run_source_with(
            executable(),
            ArtifactSource {
                source_path: &path,
                source_sha256: &digest,
                function: &function,
                generated_source:
                    "mod root { struct Version; impl Version { fn attempt_update() {} } }",
            },
            limits(Duration::from_secs(10)),
            Cancel::new(),
            |_, args, _, _| {
                if args == [OsString::from("--version")] {
                    Ok((
                        Some(0),
                        format!("Version: {SUPPORTED_VERUS_VERSION}\nToolchain: {SUPPORTED_VERUS_RUST_TOOLCHAIN}").into_bytes(),
                        vec![],
                    ))
                } else {
                    proof_args.replace(Some(args.clone()));
                    Ok((Some(0), serde_json::json!({
                        "verification-results": {"is-verifying-entire-crate": false, "verified": 1, "errors": 0},
                        "func-details": {"lib::root::Version::attempt_update": {"obligation_proof_notes": [], "failed_proof_notes": []}}
                    }).to_string().into_bytes(), vec![]))
                }
            },
            Instant::now,
        );
        assert_eq!(result.outcome, VerusRunOutcome::Proved);
        let args = proof_args.into_inner().unwrap();
        assert!(args.windows(2).any(|w| w
            == [
                OsString::from("--verify-only-module"),
                OsString::from("root")
            ]));
        assert!(!args.contains(&OsString::from("--verify-root")));
        let _ = fs::remove_file(path);
    }

    #[test]
    #[trace("FR-059-AC-9", "TC-072")]
    fn bounded_source_reads_refuse_oversized_initial_and_post_probe_files() {
        let (path, digest) = fixture("fn f() {}\n");
        OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len((MAX_GENERATED_SOURCE_BYTES + 1) as u64)
            .unwrap();
        let function = vec!["root".into(), "f".into()];
        let calls = std::cell::Cell::new(0);
        let result = run_source_with(
            executable(),
            ArtifactSource {
                source_path: &path,
                source_sha256: &digest,
                function: &function,
                generated_source: "fn f() {}",
            },
            limits(Duration::from_secs(1)),
            Cancel::new(),
            |_, _, _, _| {
                calls.set(calls.get() + 1);
                Err(VerusRunOutcome::MissingTool)
            },
            Instant::now,
        );
        assert!(
            matches!(result.outcome, VerusRunOutcome::Refused { reason } if reason.contains("byte limit"))
        );
        assert_eq!(calls.get(), 0);
        let _ = fs::remove_file(path);

        let (path, digest) = fixture("fn f() {}\n");
        let calls = std::cell::Cell::new(0);
        let result = run_source_with(
            executable(),
            ArtifactSource {
                source_path: &path,
                source_sha256: &digest,
                function: &function,
                generated_source: "fn f() {}",
            },
            limits(Duration::from_secs(10)),
            Cancel::new(),
            |_, args, _, _| {
                calls.set(calls.get() + 1);
                assert_eq!(args, [OsString::from("--version")]);
                OpenOptions::new()
                    .write(true)
                    .open(&path)
                    .unwrap()
                    .set_len((MAX_GENERATED_SOURCE_BYTES + 1) as u64)
                    .unwrap();
                Ok((
                    Some(0),
                    format!("Version: {SUPPORTED_VERUS_VERSION}\nToolchain: {SUPPORTED_VERUS_RUST_TOOLCHAIN}").into_bytes(),
                    vec![],
                ))
            },
            Instant::now,
        );
        assert!(
            matches!(result.outcome, VerusRunOutcome::Refused { reason } if reason.contains("during the version probe") && reason.contains("byte limit"))
        );
        assert_eq!(calls.get(), 1);
        let _ = fs::remove_file(path);
    }

    #[test]
    #[trace("FR-059-AC-9", "TC-072")]
    fn assumption_and_stale_source_refusals_precede_process_launch() {
        for (source, expected) in [
            ("fn f() { assume(true); }", "assume call"),
            ("fn f() { admit(); }", "admit call"),
            (
                "#[verifier::external_body] fn f() {}",
                "verifier::external_body",
            ),
            (
                "assume_specification! { fn f() {} }",
                "assume_specification macro",
            ),
        ] {
            let (path, digest) = fixture(source);
            let function = vec!["root".into(), "f".into()];
            let calls = std::cell::Cell::new(0);
            let result = run_source_with(
                executable(),
                ArtifactSource {
                    source_path: &path,
                    source_sha256: &digest,
                    function: &function,
                    generated_source: source,
                },
                limits(Duration::from_secs(1)),
                Cancel::new(),
                |_, _, _, _| {
                    calls.set(calls.get() + 1);
                    Err(VerusRunOutcome::MissingTool)
                },
                Instant::now,
            );
            assert!(matches!(
                result.outcome,
                VerusRunOutcome::Refused { ref reason } if reason.contains(expected)
            ));
            assert_eq!(calls.get(), 0);
            let _ = fs::remove_file(path);
        }

        let (path, digest) = fixture("fn f() {}\n");
        fs::write(&path, "fn f() { assume(true); }\n").unwrap();
        let function = vec!["root".into(), "f".into()];
        let calls = std::cell::Cell::new(0);
        let result = run_source_with(
            executable(),
            ArtifactSource {
                source_path: &path,
                source_sha256: &digest,
                function: &function,
                generated_source: "fn f() {}",
            },
            limits(Duration::from_secs(1)),
            Cancel::new(),
            |_, _, _, _| {
                calls.set(calls.get() + 1);
                Err(VerusRunOutcome::MissingTool)
            },
            Instant::now,
        );
        assert!(
            matches!(result.outcome, VerusRunOutcome::Refused { reason } if reason.contains("stale artifact"))
        );
        assert_eq!(calls.get(), 0);
        let _ = fs::remove_file(path);
    }

    #[test]
    #[trace("FR-059-AC-9", "TC-072")]
    fn source_change_during_version_probe_prevents_proof_launch() {
        let (path, digest) = fixture("fn f() {}\n");
        let function = vec!["root".into(), "f".into()];
        let calls = std::cell::Cell::new(0);
        let result = run_source_with(
            executable(),
            ArtifactSource {
                source_path: &path,
                source_sha256: &digest,
                function: &function,
                generated_source: "fn f() {}",
            },
            limits(Duration::from_secs(10)),
            Cancel::new(),
            |_, args, _, _| {
                calls.set(calls.get() + 1);
                assert_eq!(args, [OsString::from("--version")]);
                fs::write(&path, "fn f() { } // changed\n").unwrap();
                Ok((
                    Some(0),
                    format!("Version: {SUPPORTED_VERUS_VERSION}\nToolchain: {SUPPORTED_VERUS_RUST_TOOLCHAIN}").into_bytes(),
                    vec![],
                ))
            },
            Instant::now,
        );
        assert!(
            matches!(result.outcome, VerusRunOutcome::Refused { reason } if reason.contains("changed during"))
        );
        assert_eq!(calls.get(), 1);
        let _ = fs::remove_file(path);
    }

    #[test]
    #[trace("FR-059-AC-9", "TC-072")]
    fn public_runner_refuses_checked_artifact_assumptions_and_unowned_calls() {
        for (extra, expected) in [
            ("fn untrusted() { assume(true); }", "assume call"),
            ("fn untrusted() { admit(); }", "admit call"),
            (
                "#[verifier::external_body] fn untrusted() {}",
                "verifier::external_body",
            ),
            (
                "assume_specification! { fn untrusted() {} }",
                "assume_specification macro",
            ),
            (
                "fn untrusted() { unknown_assumption(); }",
                "callable target has no local owner",
            ),
            (
                "fn untrusted() { unknown::assume(true); }",
                "callable target has no local owner",
            ),
            (
                "fn untrusted(value: i64) { value.withdraw(); }",
                "method-call target has no established local owner",
            ),
        ] {
            let directory = tempfile::tempdir().unwrap();
            let library = directory.path().join("lib.rs");
            let source = implementation_with_extra(
                "if self.number < 1000 { self.number += 1; true } else { false }",
                extra,
            );
            let artifact = generate_artifact(&library, &source);
            let result = run_verus(VerusRunRequest {
                executable: directory.path().join("missing-verus"),
                artifact: &artifact,
                limits: limits(Duration::from_secs(1)),
                cancel: Cancel::new(),
            });
            assert!(
                matches!(
                    result.outcome,
                    VerusRunOutcome::Refused { ref reason } if reason.contains(expected)
                ),
                "{extra}: {result:?}"
            );
            assert!(result.record.is_none(), "{extra}: {result:?}");
        }

        let directory = tempfile::tempdir().unwrap();
        let library = directory.path().join("lib.rs");
        let source =
            implementation("if self.number < 1000 { self.number += 1; true } else { false }");
        let artifact = generate_artifact(&library, &source);
        fs::write(&library, "// changed after checked generation\n").unwrap();
        let result = run_verus(VerusRunRequest {
            executable: directory.path().join("missing-verus"),
            artifact: &artifact,
            limits: limits(Duration::from_secs(1)),
            cancel: Cancel::new(),
        });
        assert!(matches!(
            result.outcome,
            VerusRunOutcome::Refused { reason } if reason.contains("stale")
        ));
        assert!(result.record.is_none());
    }

    #[test]
    #[trace("FR-059-AC-9", "TC-072", "FR-059-AC-10", "TC-073")]
    fn public_runner_resolves_local_calls_and_rejects_shadowed_targets() {
        let directory = tempfile::tempdir().unwrap();
        let library = directory.path().join("lib.rs");
        let resolved_source = r#"
            pub mod store {
                pub struct Version { pub number: i64 }
                pub static history: [Version; 0] = [];
                fn helper() {}
                impl Version {
                    pub fn attempt_update(&mut self) -> bool {
                        helper();
                        if self.number < 1000 { self.number += 1; true } else { false }
                    }
                }
            }
        "#;
        let artifact = generate_artifact(&library, resolved_source);
        let result = run_verus(VerusRunRequest {
            executable: directory.path().join("missing-verus"),
            artifact: &artifact,
            limits: limits(Duration::from_secs(1)),
            cancel: Cancel::new(),
        });
        assert_eq!(result.outcome, VerusRunOutcome::MissingTool);

        let shadowed_source = r#"
            pub mod store {
                pub struct Version { pub number: i64 }
                pub static history: [Version; 0] = [];
                fn helper() {}
                impl Version {
                    pub fn attempt_update(&mut self) -> bool {
                        let helper = || {};
                        helper();
                        if self.number < 1000 { self.number += 1; true } else { false }
                    }
                }
            }
        "#;
        let artifact = generate_artifact(&library, shadowed_source);
        let result = run_verus(VerusRunRequest {
            executable: directory.path().join("missing-verus"),
            artifact: &artifact,
            limits: limits(Duration::from_secs(1)),
            cancel: Cancel::new(),
        });
        assert!(matches!(
            result.outcome,
            VerusRunOutcome::Refused { reason }
                if reason.contains("shadowed by a lexical binding")
        ));
        assert!(result.record.is_none());
    }

    #[test]
    #[trace("FR-059-AC-9", "TC-072")]
    fn public_runner_refuses_block_items_and_absolute_call_paths() {
        for (body, expected) in [
            (
                "mod helper { fn run() {} } helper::run(); if self.number < 1000 { self.number += 1; true } else { false }",
                "shadowed by a lexical binding",
            ),
            (
                "const helper: fn() = crate::outside_helper; helper(); if self.number < 1000 { self.number += 1; true } else { false }",
                "shadowed by a lexical binding",
            ),
            (
                "static helper: fn() = crate::outside_helper; helper(); if self.number < 1000 { self.number += 1; true } else { false }",
                "shadowed by a lexical binding",
            ),
            (
                "::store::helper(); if self.number < 1000 { self.number += 1; true } else { false }",
                "absolute callable paths are unresolved",
            ),
        ] {
            let directory = tempfile::tempdir().unwrap();
            let library = directory.path().join("lib.rs");
            let source = format!(
                "pub mod store {{ pub struct Version {{ pub number: i64 }} pub static history: [Version; 0] = []; fn helper() {{}} impl Version {{ pub fn attempt_update(&mut self) -> bool {{ {body} }} }} }} fn outside_helper() {{}}"
            );
            let artifact = generate_artifact(&library, &source);
            let result = run_verus(VerusRunRequest {
                executable: directory.path().join("missing-verus"),
                artifact: &artifact,
                limits: limits(Duration::from_secs(1)),
                cancel: Cancel::new(),
            });
            assert!(
                matches!(
                    result.outcome,
                    VerusRunOutcome::Refused { ref reason } if reason.contains(expected)
                ),
                "{body}: {result:?}"
            );
            assert!(result.record.is_none(), "{body}: {result:?}");
        }
    }

    #[test]
    #[trace("FR-059-AC-9", "TC-072")]
    fn public_runner_refuses_nested_shadowing_and_calling_initializers() {
        for (items, body, expected) in [
            (
                "",
                "mod helper { fn run() {} } fn nested() { helper::run(); } if self.number < 1000 { self.number += 1; true } else { false }",
                "shadowed by a lexical binding",
            ),
            (
                "",
                "const fn helper() {} fn nested() { helper(); } if self.number < 1000 { self.number += 1; true } else { false }",
                "shadowed by a lexical binding",
            ),
            (
                "const fn compute() -> bool { true } const VALUE: bool = compute();",
                "if self.number < 1000 { self.number += 1; true } else { false }",
                "outside an audited function body",
            ),
            (
                "const fn compute() -> bool { true } static VALUE: bool = compute();",
                "if self.number < 1000 { self.number += 1; true } else { false }",
                "outside an audited function body",
            ),
            (
                "const fn compute() -> bool { true } impl Version { const VALUE: bool = compute(); }",
                "if self.number < 1000 { self.number += 1; true } else { false }",
                "outside an audited function body",
            ),
            (
                "const fn compute() -> isize { 1 } enum Values { One = compute() }",
                "if self.number < 1000 { self.number += 1; true } else { false }",
                "outside an audited function body",
            ),
            (
                "const fn compute() -> isize { 1 }",
                "enum Values { One = compute() } if self.number < 1000 { self.number += 1; true } else { false }",
                "outside an audited function body",
            ),
            (
                "",
                "let _ = const { helper() }; if self.number < 1000 { self.number += 1; true } else { false }",
                "outside an audited function body",
            ),
        ] {
            let directory = tempfile::tempdir().unwrap();
            let library = directory.path().join("lib.rs");
            let source = format!(
                "pub mod store {{ pub struct Version {{ pub number: i64 }} pub static history: [Version; 0] = []; fn helper() {{}} {items} impl Version {{ pub fn attempt_update(&mut self) -> bool {{ {body} }} }} }}"
            );
            let artifact = generate_artifact(&library, &source);
            let result = run_verus(VerusRunRequest {
                executable: directory.path().join("missing-verus"),
                artifact: &artifact,
                limits: limits(Duration::from_secs(1)),
                cancel: Cancel::new(),
            });
            assert!(
                matches!(
                    result.outcome,
                    VerusRunOutcome::Refused { ref reason } if reason.contains(expected)
                ),
                "{items} {body}: {result:?}"
            );
            assert!(result.record.is_none(), "{items} {body}: {result:?}");
        }
    }

    #[test]
    #[ignore = "requires selected installed Verus executable via CODEGEN_TEST_VERUS"]
    #[trace("FR-059-AC-9", "TC-072")]
    fn real_verus_proves_checked_generator_artifact_from_private_staging() {
        let directory = tempfile::tempdir().unwrap();
        let library = directory.path().join("lib.rs");
        let artifact = generate_artifact(
            &library,
            &implementation("if self.number < 1000 { self.number += 1; true } else { false }"),
        );
        let executable = std::env::var_os("CODEGEN_TEST_VERUS")
            .expect("CODEGEN_TEST_VERUS points to the selected absolute Verus executable");
        let result = run_verus(VerusRunRequest {
            executable: executable.into(),
            artifact: &artifact,
            limits: limits(Duration::from_secs(30)),
            cancel: Cancel::new(),
        });
        assert_eq!(result.outcome, VerusRunOutcome::Proved, "{result:?}");
        let record = result.record.unwrap();
        assert_eq!(record.selected_function, artifact.function().join("::"));
        assert_eq!(record.original_source_path, artifact.library_root());
        assert_eq!(record.original_source_sha256, *artifact.source_sha256());
        let expected_digest: [u8; 32] = Sha256::digest(artifact.rust().contents.as_bytes()).into();
        assert_eq!(record.generated_source_sha256, expected_digest);
        let staged = PathBuf::from(&record.arguments[0]);
        assert_ne!(staged, artifact.library_root());
        assert!(staged.starts_with(std::env::temp_dir()));
    }

    #[test]
    #[ignore = "requires selected installed Verus executable via CODEGEN_TEST_VERUS"]
    #[trace("FR-059-AC-10", "TC-073")]
    fn real_verus_failure_is_attributed_to_selected_function_location() {
        let original = "pub mod store { pub struct Version { pub number: i64 } impl Version { pub fn attempt_update(&mut self) -> bool { true } } }\n";
        let (path, digest) = fixture(original);
        let generated = "use ::vstd::prelude::*;\n::vstd::prelude::verus! {\npub mod store {\n    pub struct Version { pub number: i64 }\n    impl Version {\n        pub fn attempt_update(&mut self) -> bool\n            ensures(false)\n        {\n            true\n        }\n    }\n}\n}\n";
        let function = vec!["store".into(), "Version".into(), "attempt_update".into()];
        let executable = std::env::var_os("CODEGEN_TEST_VERUS")
            .expect("CODEGEN_TEST_VERUS points to the selected absolute Verus executable");
        let result = run_source_with(
            executable.into(),
            ArtifactSource {
                source_path: &path,
                source_sha256: &digest,
                function: &function,
                generated_source: generated,
            },
            limits(Duration::from_secs(30)),
            Cancel::new(),
            execute,
            Instant::now,
        );
        assert!(
            matches!(result.outcome, VerusRunOutcome::ObligationFailed { .. }),
            "{result:?}"
        );
        assert!(result.record.is_some());
        fs::remove_file(path).unwrap();
    }

    #[test]
    #[ignore = "requires selected installed Verus executable via CODEGEN_TEST_VERUS"]
    #[trace("FR-059-AC-10", "TC-073")]
    fn real_verus_inline_root_failure_keeps_module_selection() {
        let original = "pub mod root { pub struct Version { pub number: i64 } impl Version { pub fn attempt_update(&mut self) -> bool { true } } }\n";
        let (path, digest) = fixture(original);
        let generated = "use ::vstd::prelude::*;\n::vstd::prelude::verus! {\npub mod root {\n    pub struct Version { pub number: i64 }\n    impl Version {\n        pub fn attempt_update(&mut self) -> bool\n            ensures(false)\n        {\n            true\n        }\n    }\n}\n}\n";
        let function = vec!["root".into(), "Version".into(), "attempt_update".into()];
        assert_eq!(
            VerifyModuleSelection::from_function(&function),
            Some(VerifyModuleSelection::InlineModule("root".to_owned()))
        );
        let executable = std::env::var_os("CODEGEN_TEST_VERUS")
            .expect("CODEGEN_TEST_VERUS points to the selected absolute Verus executable");
        let result = run_source_with(
            executable.into(),
            ArtifactSource {
                source_path: &path,
                source_sha256: &digest,
                function: &function,
                generated_source: generated,
            },
            limits(Duration::from_secs(30)),
            Cancel::new(),
            execute,
            Instant::now,
        );
        assert!(
            matches!(result.outcome, VerusRunOutcome::ObligationFailed { .. }),
            "{result:?}"
        );
        assert!(result.record.is_some());
        fs::remove_file(path).unwrap();
    }

    #[test]
    #[ignore = "requires selected installed Verus executable via CODEGEN_TEST_VERUS"]
    #[trace("FR-059-AC-10", "TC-073")]
    fn real_verus_compiler_error_has_explicit_rustc_metadata() {
        let original = "pub mod store { pub struct Version { pub number: i64 } impl Version { pub fn attempt_update(&mut self) -> bool { true } } }\n";
        let (path, digest) = fixture(original);
        let generated = "use ::vstd::prelude::*;\n::vstd::prelude::verus! {\npub mod store {\n    pub struct Version { pub number: i64 }\n    impl Version {\n        pub fn attempt_update(&mut self) -> bool {\n            let _: bool = 1;\n            true\n        }\n    }\n}\n}\n";
        let function = vec!["store".into(), "Version".into(), "attempt_update".into()];
        let executable = std::env::var_os("CODEGEN_TEST_VERUS")
            .expect("CODEGEN_TEST_VERUS points to the selected absolute Verus executable");
        let result = run_source_with(
            executable.into(),
            ArtifactSource {
                source_path: &path,
                source_sha256: &digest,
                function: &function,
                generated_source: generated,
            },
            limits(Duration::from_secs(30)),
            Cancel::new(),
            execute,
            Instant::now,
        );
        assert!(
            matches!(result.outcome, VerusRunOutcome::CompilationFailed { ref diagnostic } if diagnostic.starts_with("error[E0308]:")),
            "{result:?}"
        );
        assert!(result.record.is_some());
        fs::remove_file(path).unwrap();
    }

    #[test]
    #[ignore = "requires selected installed Verus executable via CODEGEN_TEST_VERUS"]
    #[trace("FR-059-AC-10", "TC-073")]
    fn real_verus_solver_limit_is_bound_to_selected_source_location() {
        let generated = "use ::vstd::prelude::*;\n::vstd::prelude::verus! {\npub mod store {\n    pub fn attempt_update() -> bool {\n        assert(false);\n        true\n    }\n}\n}\n";
        let staged = stage_artifact(generated.as_bytes()).unwrap();
        let source_path = staged.path().join("lib.rs");
        let function = "store::attempt_update";
        let executable = std::env::var_os("CODEGEN_TEST_VERUS")
            .expect("CODEGEN_TEST_VERUS points to the selected absolute Verus executable");
        let arguments = vec![
            source_path.clone().into_os_string(),
            "--crate-type=lib".into(),
            "--edition=2021".into(),
            "--num-threads".into(),
            "1".into(),
            "--rlimit".into(),
            "0.000001".into(),
            "--verify-only-module".into(),
            "store".into(),
            "--verify-function".into(),
            "attempt_update".into(),
            "--output-json".into(),
        ];
        let (exit_code, stdout, stderr) = execute(
            Path::new(&executable),
            arguments,
            limits(Duration::from_secs(30)),
            Cancel::new(),
        )
        .expect("the pinned verifier process completes");
        let outcome = classify_verification_completion(
            exit_code,
            &stdout,
            &stderr,
            &VerifyModuleSelection::InlineModule("store".to_owned()),
            function,
            &source_path,
            generated,
        );
        assert!(
            matches!(
                outcome,
                VerusRunOutcome::Incomplete {
                    cause: VerusIncompleteCause::SolverResourceLimit { .. }
                }
            ),
            "stdout={:?}\nstderr={}\noutcome={outcome:?}",
            String::from_utf8_lossy(&stdout),
            String::from_utf8_lossy(&stderr)
        );
    }

    #[test]
    #[trace("FR-059-AC-10", "TC-073")]
    fn version_mismatch_refuses_before_proof() {
        use std::cell::Cell;

        let (path, digest) = fixture("fn identity() {}\n");
        let function = vec!["root".into(), "identity".into()];
        let started_proof = Cell::new(false);
        let probes = Cell::new(0);
        let start = Instant::now();
        let result = run_source_with(
            executable(),
            ArtifactSource {
                source_path: &path,
                source_sha256: &digest,
                function: &function,
                generated_source: "fn identity() {}",
            },
            limits(Duration::from_secs(10)),
            Cancel::new(),
            |_, args, _, _| {
                if args == [OsString::from("--version")] {
                    probes.set(probes.get() + 1);
                    Ok((
                        Some(0),
                        format!("Verus\n  Version: 0.2026.11.03.deadbee\nToolchain: {SUPPORTED_VERUS_RUST_TOOLCHAIN}\n").into_bytes(),
                        vec![],
                    ))
                } else {
                    started_proof.set(true);
                    Ok((Some(0), output_json(1, 0, false), vec![]))
                }
            },
            || start,
        );
        assert_eq!(
            result.outcome,
            VerusRunOutcome::ToolUnavailable {
                expected: supported_verus_versions(),
                observed: vec![
                    ToolVersionSet::new([
                        ToolVersion::new("Verus", "0.2026.11.03.deadbee"),
                        ToolVersion::new("Rust toolchain", SUPPORTED_VERUS_RUST_TOOLCHAIN),
                    ]),
                    ToolVersionSet::new([
                        ToolVersion::new("Verus", "0.2026.11.03.deadbee"),
                        ToolVersion::new("Rust toolchain", SUPPORTED_VERUS_RUST_TOOLCHAIN),
                    ]),
                ],
            }
        );
        assert!(result.record.is_none());
        assert_eq!(probes.get(), 2);
        assert!(!started_proof.get());
    }

    #[test]
    #[trace("FR-059-AC-10", "TC-073")]
    fn disagreeing_version_probes_refuse_with_both_observations() {
        use std::cell::Cell;

        let (path, digest) = fixture("fn identity() {}\n");
        let function = vec!["root".into(), "identity".into()];
        let probes = Cell::new(0);
        let started_proof = Cell::new(false);
        let result = run_source_with(
            executable(),
            ArtifactSource {
                source_path: &path,
                source_sha256: &digest,
                function: &function,
                generated_source: "fn identity() {}",
            },
            limits(Duration::from_secs(10)),
            Cancel::new(),
            |_, args, _, _| {
                if args == [OsString::from("--version")] {
                    probes.set(probes.get() + 1);
                    let toolchain = if probes.get() == 1 {
                        SUPPORTED_VERUS_RUST_TOOLCHAIN
                    } else {
                        "1.98.1-x86_64-unknown-linux-gnu"
                    };
                    Ok((
                        Some(0),
                        format!("Version: {SUPPORTED_VERUS_VERSION}\nToolchain: {toolchain}")
                            .into_bytes(),
                        vec![],
                    ))
                } else {
                    started_proof.set(true);
                    Ok((Some(0), output_json(1, 0, false), vec![]))
                }
            },
            Instant::now,
        );
        assert!(matches!(
            result.outcome,
            VerusRunOutcome::ToolUnavailable { expected, observed }
                if expected == supported_verus_versions()
                    && observed == vec![
                        ToolVersionSet::new([
                            ToolVersion::new("Verus", SUPPORTED_VERUS_VERSION),
                            ToolVersion::new("Rust toolchain", SUPPORTED_VERUS_RUST_TOOLCHAIN),
                        ]),
                        ToolVersionSet::new([
                            ToolVersion::new("Verus", SUPPORTED_VERUS_VERSION),
                            ToolVersion::new("Rust toolchain", "1.98.1-x86_64-unknown-linux-gnu"),
                        ]),
                    ]
        ));
        assert_eq!(probes.get(), 2);
        assert!(result.record.is_none());
        assert!(!started_proof.get());
        fs::remove_file(path).unwrap();
    }

    #[test]
    #[trace("FR-059-AC-10", "TC-073")]
    fn unrecognized_version_token_refuses_before_proof() {
        use std::cell::Cell;

        for invalid_version in ["nightly", "0.2026.+1.03.deadbee"] {
            let (path, digest) = fixture("fn identity() {}\n");
            let function = vec!["root".into(), "identity".into()];
            let started_proof = Cell::new(false);
            let start = Instant::now();
            let result = run_source_with(
                executable(),
                ArtifactSource {
                    source_path: &path,
                    source_sha256: &digest,
                    function: &function,
                    generated_source: "fn identity() {}",
                },
                limits(Duration::from_secs(10)),
                Cancel::new(),
                |_, args, _, _| {
                    if args == [OsString::from("--version")] {
                        Ok((
                            Some(0),
                            format!("Version: {invalid_version}\nToolchain: {SUPPORTED_VERUS_RUST_TOOLCHAIN}").into_bytes(),
                            vec![],
                        ))
                    } else {
                        started_proof.set(true);
                        Ok((Some(0), output_json(1, 0, false), vec![]))
                    }
                },
                || start,
            );
            assert!(matches!(result.outcome, VerusRunOutcome::Refused { .. }));
            assert!(result.record.is_none());
            assert!(!started_proof.get());
            fs::remove_file(path).unwrap();
        }
    }

    #[test]
    #[trace("FR-059-AC-10", "TC-073")]
    fn completed_verus_results_keep_solver_compile_and_obligation_causes_distinct() {
        let solver_json = completion_json(1, true, true);
        let solver_diagnostic = "error: resource limit (rlimit) exceeded\n --> $STAGED:$LINE:20\n";
        assert!(matches!(
            run_completion_at_runner_seam(solver_json.clone(), solver_diagnostic).outcome,
            VerusRunOutcome::Incomplete {
                cause: VerusIncompleteCause::SolverResourceLimit { .. }
            }
        ));

        let obligation_json = completion_json(1, true, true);
        let crossed_diagnostic = "error: postcondition not satisfied\n --> $STAGED:$LINE:20\nwarning: resource limit (rlimit) exceeded\n";
        assert!(matches!(
            run_completion_at_runner_seam(obligation_json.clone(), crossed_diagnostic).outcome,
            VerusRunOutcome::ObligationFailed { obligation }
                if obligation == "error: postcondition not satisfied"
        ));

        let borrowed_span = "error: resource limit (rlimit) exceeded\nwarning: separate diagnostic\n --> $STAGED:$LINE:20\n";
        assert!(matches!(
            run_completion_at_runner_seam(obligation_json.clone(), borrowed_span).outcome,
            VerusRunOutcome::Refused { .. }
        ));

        let missing_target = completion_json(1, true, false);
        assert!(matches!(
            run_completion_at_runner_seam(missing_target, solver_diagnostic).outcome,
            VerusRunOutcome::Refused { .. }
        ));

        let mut malformed_target: serde_json::Value =
            serde_json::from_slice(&obligation_json).unwrap();
        malformed_target["func-details"]["lib::store::Version::attempt_update"]
            ["failed_proof_notes"] = serde_json::json!("not an array");
        assert!(matches!(
            run_completion_at_runner_seam(
                malformed_target.to_string().into_bytes(),
                crossed_diagnostic
            )
            .outcome,
            VerusRunOutcome::Refused { .. }
        ));

        let compile_json = completion_json(0, true, false);
        let compiler_diagnostic = "error[E0308]: mismatched types\n --> $STAGED:5:20\n";
        assert!(matches!(
            run_completion_at_runner_seam(compile_json.clone(), compiler_diagnostic).outcome,
            VerusRunOutcome::CompilationFailed { diagnostic }
                if diagnostic == "error[E0308]: mismatched types"
        ));

        let generic_error = b"error: verifier rejected the input\n";
        assert!(matches!(
            run_completion_at_runner_seam(
                compile_json.clone(),
                std::str::from_utf8(generic_error).unwrap()
            )
            .outcome,
            VerusRunOutcome::Refused { .. }
        ));

        let mut missing_version: serde_json::Value = serde_json::from_slice(&compile_json).unwrap();
        missing_version.as_object_mut().unwrap().remove("verus");
        assert!(matches!(
            run_completion_at_runner_seam(
                missing_version.to_string().into_bytes(),
                compiler_diagnostic
            )
            .outcome,
            VerusRunOutcome::Refused { .. }
        ));

        assert!(matches!(
            run_completion_at_runner_seam(
                compile_json,
                "error: generic diagnostic without a Rust error code\n"
            )
            .outcome,
            VerusRunOutcome::Refused { .. }
        ));

        assert!(matches!(
            run_completion_at_runner_seam(completion_json(0, true, false), "error[E0308]:\n")
                .outcome,
            VerusRunOutcome::Refused { .. }
        ));
    }

    #[test]
    #[trace("FR-059-AC-10", "TC-073")]
    fn generated_span_lookup_distinguishes_crate_root_from_inline_root() {
        let source = "::vstd::prelude::verus! {\npub fn attempt_update() {}\npub mod root {\n    impl Version {\n        pub fn attempt_update() {}\n    }\n}\n}";
        let crate_root = VerifyModuleSelection::CrateRoot;
        let inline_root = VerifyModuleSelection::InlineModule("root".to_owned());
        let crate_span = selected_function_lines(source, &crate_root, "root::attempt_update")
            .expect("crate-root target uses the sentinel path");
        let inline_span =
            selected_function_lines(source, &inline_root, "root::Version::attempt_update")
                .expect("inline module named root remains in the target path");
        assert_ne!(crate_span, inline_span);
        assert_eq!(crate_span, 2..=2);
        assert_eq!(inline_span, 5..=5);
    }

    #[test]
    fn unrepresentable_wall_clock_deadline_is_refused_without_panicking() {
        use std::cell::Cell;

        let (path, digest) = fixture("fn identity() {}\n");
        let function = vec!["root".into(), "identity".into()];
        let calls = Cell::new(0);
        let result = run_source_with(
            executable(),
            ArtifactSource {
                source_path: &path,
                source_sha256: &digest,
                function: &function,
                generated_source: "fn identity() {}",
            },
            limits(Duration::MAX),
            Cancel::new(),
            |_, _, _, _| {
                calls.set(calls.get() + 1);
                Err(VerusRunOutcome::MissingTool)
            },
            Instant::now,
        );
        assert!(
            matches!(result.outcome, VerusRunOutcome::Refused { reason } if reason.contains("cannot be represented"))
        );
        assert_eq!(calls.get(), 0);
    }

    #[test]
    #[trace("FR-059-AC-10", "TC-073")]
    fn unavailable_memory_enforcement_on_version_probe_stops_before_verification() {
        use std::cell::RefCell;

        let (path, digest) = fixture("fn identity() {}\n");
        let function = vec!["root".into(), "identity".into()];
        let calls = RefCell::new(Vec::new());
        let detail = "host has no hard process-group memory scope";
        let result = run_source_with(
            executable(),
            ArtifactSource {
                source_path: &path,
                source_sha256: &digest,
                function: &function,
                generated_source: "fn identity() {}",
            },
            limits(Duration::from_secs(10)),
            Cancel::new(),
            |_, arguments, _, _| {
                calls.borrow_mut().push(arguments);
                Err(VerusRunOutcome::Stopped {
                    cause: VerusStopCause::MemoryEnforcementUnavailable {
                        detail: detail.to_owned(),
                    },
                })
            },
            Instant::now,
        );

        assert_eq!(
            result.outcome,
            VerusRunOutcome::Stopped {
                cause: VerusStopCause::MemoryEnforcementUnavailable {
                    detail: detail.to_owned(),
                }
            }
        );
        assert!(result.record.is_none());
        assert_eq!(
            *calls.borrow(),
            vec![vec![OsString::from("--version")]],
            "the valid artifact reaches one version probe and never launches proof"
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    #[trace("FR-059-AC-10", "TC-073")]
    fn process_stops_preserve_cancel_and_resource_causes() {
        use filament_process_runner::launch::CaptureStream;

        assert_eq!(
            map_process_stop(ProcessOutcome::MissingTool).unwrap(),
            VerusRunOutcome::MissingTool
        );
        assert_eq!(
            map_process_stop(ProcessOutcome::TimedOut).unwrap(),
            VerusRunOutcome::TimedOut
        );

        let source = filament_exact::CancelCause::Requested;
        assert_eq!(
            map_stop(ProcessOutcome::Cancelled { source }).unwrap(),
            VerusRunOutcome::Stopped {
                cause: VerusStopCause::Cancelled { source }
            }
        );
        assert_eq!(
            map_stop(ProcessOutcome::OutputOverLimit {
                stream: CaptureStream::Stdout
            })
            .unwrap(),
            VerusRunOutcome::Stopped {
                cause: VerusStopCause::OutputOverLimit
            }
        );
        assert_eq!(
            map_stop(ProcessOutcome::MemoryLimitExceeded).unwrap(),
            VerusRunOutcome::Stopped {
                cause: VerusStopCause::MemoryLimitExceeded
            }
        );
        assert_eq!(
            map_stop(ProcessOutcome::MemoryEnforcementUnavailable {
                detail: "no hard process-group memory scope".into()
            })
            .unwrap(),
            VerusRunOutcome::Stopped {
                cause: VerusStopCause::MemoryEnforcementUnavailable {
                    detail: "no hard process-group memory scope".into()
                }
            }
        );
        assert_eq!(
            map_stop(ProcessOutcome::MemoryObservationFailed {
                detail: "rss".into()
            })
            .unwrap(),
            VerusRunOutcome::Stopped {
                cause: VerusStopCause::MemoryObservationFailed {
                    detail: "rss".into()
                }
            }
        );
        assert_eq!(
            map_stop(ProcessOutcome::OutputUnread {
                stream: CaptureStream::Stderr,
                detail: "pipe".into()
            })
            .unwrap(),
            VerusRunOutcome::Stopped {
                cause: VerusStopCause::OutputUnread {
                    detail: "pipe".into()
                }
            }
        );
        assert_eq!(
            map_stop(ProcessOutcome::InputOverLimit).unwrap(),
            VerusRunOutcome::Stopped {
                cause: VerusStopCause::InputOverLimit
            }
        );
        assert_eq!(
            map_stop(ProcessOutcome::InputUnread {
                detail: "stdin".into()
            })
            .unwrap(),
            VerusRunOutcome::Stopped {
                cause: VerusStopCause::InputUnread {
                    detail: "stdin".into()
                }
            }
        );
    }

    fn fixture(source: &str) -> (PathBuf, [u8; 32]) {
        let path = std::env::temp_dir()
            .join(format!(
                "verus-run-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ))
            .with_extension("rs");
        fs::write(&path, source).unwrap();
        let digest = Sha256::digest(source.as_bytes()).into();
        (path, digest)
    }

    fn checked_package() -> &'static CheckedPackage {
        static PACKAGE: OnceLock<CheckedPackage> = OnceLock::new();
        PACKAGE.get_or_init(checked_package_value)
    }

    fn checked_package_value() -> CheckedPackage {
        let source = format!(
            r#"language "ix:native" edition "1-draft";
profile v = "filament.model.complete/v1";
model Config = "example/config-version";
invariant ParentOrder using v on Config::ConfigVersion at current {{
    present(self.parent) implies deref(value(self.parent)).versionNumber < self.versionNumber
}}
invariant NoCycle using v on Config::ConfigVersion at current {{ not reaches(self, self, parent) }}
post VersionAdvances using v on Config::ConfigVersion::attemptUpdate {{ {CLAUSE} }}
function sameIdentity using v(a: Config::ConfigVersion, b: Config::ConfigVersion): Boolean pure {{ a = b }}
function bump using v(c: Config::ConfigVersion): Integer pure {{ deref(c).versionNumber + 1 }}
{RELATION}"#
        );
        let model = filament_specification::published_file(MODEL_PATH)
            .expect("published ConfigVersion SemanticIR");
        let (bounds, storage) = request_owners();
        let packages = fsl_model_intake::package_input([model.as_ref()], &bounds, &storage)
            .expect("admitted published model");
        let parsed = fsl_cst::parse(
            &fsl_cst::ParserContext::new(),
            SourceIdentity::new("verus-run", "trust-fixture"),
            "trust-fixture.native",
            source.as_bytes(),
            fsl_cst::SyntaxLimits::default(),
        )
        .expect("parse checked fixture");
        assert!(
            parsed.diagnostics().is_empty(),
            "{:?}",
            parsed.diagnostics()
        );
        let built = fsl_forms::build_unit(&parsed).expect("build checked fixture");
        let models = fsl_semantics::model::intake::admit_unit(
            &built.selections().models,
            &packages,
            fsl_semantics::model::accounting::ModelNormalizationLimits::default(),
            &bounds,
            &storage,
        )
        .expect("admit checked fixture model");
        let graph = PackageDeclarations::assemble(
            parsed.source().reference().clone(),
            "verus-run-trust-fixture".to_owned(),
            built,
            models,
            Vec::new(),
            &bounds,
            &storage,
        )
        .expect("assemble checked fixture")
        .check(
            CheckMode::Linked,
            CheckingLimits::default(),
            &fsl_eval::value::S6aRewardEvaluator,
        )
        .expect("check fixture");
        CheckedPackage::link(graph)
    }

    fn occurrence(package: &CheckedPackage, name: &str) -> OccurrenceKey {
        let clause = package
            .checked()
            .state_clause(name)
            .expect("selected checked clause");
        OccurrenceKey::new(clause.identity().clone(), clause.claim().clone())
    }

    fn generate_artifact(library: &Path, source: &str) -> VerusArtifact {
        fs::write(library, source).unwrap();
        let package = checked_package();
        let occurrence = occurrence(package, "VersionAdvances");
        let (bounds, storage) = request_owners();
        let bindings = export_bindings(
            package,
            std::slice::from_ref(&occurrence),
            &bounds,
            &storage,
        )
        .expect("owner-bounded binding export")
        .pop()
        .unwrap()
        .expect("complete owner binding export");
        generate_verus_operation_contract(
            VerusGenerationRequest {
                package,
                occurrence: &occurrence,
                emission: VerusEmissionKind::Postcondition {
                    bindings: &bindings,
                },
                requires: None,
                library_root: library,
            },
            &bounds,
            &storage,
        )
        .expect("normal checked Verus artifact generation")
    }

    fn implementation(body: &str) -> String {
        format!(
            "pub mod store {{ pub struct Version {{ pub number: i64 }} pub static history: [Version; 0] = []; impl Version {{ pub fn attempt_update(&mut self) -> bool {{ {body} }} }} }} mod unrelated {{ pub fn attempt_update() -> bool {{ true }} }}"
        )
    }

    fn implementation_with_extra(body: &str, extra: &str) -> String {
        format!("{}\n{extra}", implementation(body))
    }

    fn executable() -> PathBuf {
        std::env::var_os("VERUS_BIN")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(
                    "/home/peter/.local/opt/verus/0.2026.11.02.8bf68ee/verus-x86-linux/verus",
                )
            })
    }

    fn limits(wall_clock: Duration) -> RunLimits {
        RunLimits {
            wall_clock,
            memory_bytes: NonZeroU64::new(4 * 1024 * 1024 * 1024).unwrap(),
            output_bytes: NonZeroUsize::new(1024 * 1024).unwrap(),
        }
    }
}

fn execute(
    executable: &Path,
    arguments: Vec<OsString>,
    limits: RunLimits,
    cancel: Cancel,
) -> Result<(Option<i32>, Vec<u8>, Vec<u8>), VerusRunOutcome> {
    let request = ProcessRequest {
        executable: executable.to_owned(),
        arguments,
        stdin: Vec::new(),
        limits: ProcessLimits {
            input_bytes: NonZeroUsize::MIN,
            wall_clock: limits.wall_clock,
            output_bytes: limits.output_bytes,
            memory_bytes: Some(limits.memory_bytes),
        },
        cancel,
    };
    let run =
        run_bounded_process_with_env_removed(request, &[std::ffi::OsStr::new("RUSTUP_TOOLCHAIN")])
            .map_err(|error| VerusRunOutcome::Refused {
                reason: format!("bounded process failed: {error}"),
            })?;
    classify_installed_phase(run.outcome, run.stdout, run.stderr)
}

fn classify_installed_phase(
    outcome: ProcessOutcome,
    stdout: Option<Vec<u8>>,
    stderr: Option<Vec<u8>>,
) -> Result<(Option<i32>, Vec<u8>, Vec<u8>), VerusRunOutcome> {
    match outcome {
        ProcessOutcome::Completed { exit_code, .. } => match (stdout, stderr) {
            (Some(stdout), Some(stderr)) => Ok((exit_code, stdout, stderr)),
            _ => Err(VerusRunOutcome::Stopped {
                cause: VerusStopCause::OutputUnread {
                    detail: "stdout or stderr was unread".into(),
                },
            }),
        },
        other => match map_process_stop(other) {
            Some(outcome) => Err(outcome),
            None => Err(VerusRunOutcome::Refused {
                reason: "unrecognized bounded process outcome".into(),
            }),
        },
    }
}

#[implements("FR-059-AC-10")]
fn map_process_stop(outcome: ProcessOutcome) -> Option<VerusRunOutcome> {
    match outcome {
        ProcessOutcome::MissingTool => Some(VerusRunOutcome::MissingTool),
        ProcessOutcome::TimedOut => Some(VerusRunOutcome::TimedOut),
        other => map_stop(other),
    }
}

fn map_stop(outcome: ProcessOutcome) -> Option<VerusRunOutcome> {
    let cause = match outcome {
        ProcessOutcome::Cancelled { source } => VerusStopCause::Cancelled { source },
        ProcessOutcome::OutputOverLimit { .. } => VerusStopCause::OutputOverLimit,
        ProcessOutcome::MemoryLimitExceeded => VerusStopCause::MemoryLimitExceeded,
        ProcessOutcome::MemoryEnforcementUnavailable { detail } => {
            VerusStopCause::MemoryEnforcementUnavailable { detail }
        }
        ProcessOutcome::MemoryObservationFailed { detail } => {
            VerusStopCause::MemoryObservationFailed { detail }
        }
        ProcessOutcome::OutputUnread { detail, .. } => VerusStopCause::OutputUnread { detail },
        ProcessOutcome::InputOverLimit => VerusStopCause::InputOverLimit,
        ProcessOutcome::InputUnread { detail } => VerusStopCause::InputUnread { detail },
        _ => return None,
    };
    Some(VerusRunOutcome::Stopped { cause })
}

fn recognized_success(stdout: &[u8], verify_module: &str, selected_function: &str) -> bool {
    if verify_module.is_empty()
        || verify_module.chars().any(char::is_whitespace)
        || selected_function.is_empty()
        || selected_function.chars().any(char::is_whitespace)
    {
        return false;
    }
    let Ok(summary) = serde_json::from_slice::<serde_json::Value>(stdout) else {
        return false;
    };
    let results = &summary["verification-results"];
    let qualified = format!("lib::{selected_function}");
    let Some(details) = summary["func-details"].as_object() else {
        return false;
    };
    let Some(target) = details.get(&qualified) else {
        return false;
    };
    let notes_clear = target["obligation_proof_notes"]
        .as_array()
        .is_some_and(Vec::is_empty)
        && target["failed_proof_notes"]
            .as_array()
            .is_some_and(Vec::is_empty);
    results["is-verifying-entire-crate"] == false
        && results["verified"].as_u64() == Some(1)
        && results["errors"].as_u64() == Some(0)
        && notes_clear
}

#[implements("FR-059-AC-10")]
fn classify_verification_completion(
    exit_code: Option<i32>,
    stdout: &[u8],
    stderr: &[u8],
    verify_module: &VerifyModuleSelection,
    selected_function: &str,
    staged_source_path: &Path,
    generated_source: &str,
) -> VerusRunOutcome {
    if exit_code == Some(0)
        && recognized_success(stdout, verify_module.result_scope(), selected_function)
    {
        return VerusRunOutcome::Proved;
    }

    let Some(summary) = serde_json::from_slice::<serde_json::Value>(stdout).ok() else {
        return unrecognized_completion();
    };
    let result = &summary["verification-results"];
    if exit_code.is_some_and(|code| code != 0)
        && selected_proof_result(&summary, selected_function)
        && summary["verus"]["version"] == SUPPORTED_VERUS_VERSION
    {
        let target_lines =
            selected_function_lines(generated_source, verify_module, selected_function);
        if let Some(target_lines) = target_lines {
            let diagnostics = selected_error_diagnostics(stderr, staged_source_path, &target_lines);
            if let Some(diagnostic) = diagnostics
                .iter()
                .find_map(|diagnostic| solver_resource_limit_diagnostic(diagnostic))
            {
                return VerusRunOutcome::Incomplete {
                    cause: VerusIncompleteCause::SolverResourceLimit { diagnostic },
                };
            }
            if let Some(obligation) = diagnostics
                .iter()
                .find_map(|diagnostic| obligation_diagnostic(diagnostic))
            {
                return VerusRunOutcome::ObligationFailed { obligation };
            }
        }
    }

    if exit_code.is_some_and(|code| code != 0)
        && result["encountered-error"] == true
        && result["encountered-vir-error"] == false
        && result["errors"].as_u64() == Some(0)
        && result["verified"].as_u64() == Some(0)
        && result["is-verifying-entire-crate"] == false
        && summary["verus"]["version"] == SUPPORTED_VERUS_VERSION
    {
        if let Some(diagnostic) = compiler_diagnostic(stderr) {
            return VerusRunOutcome::CompilationFailed { diagnostic };
        }
    }

    unrecognized_completion()
}

fn selected_proof_result(summary: &serde_json::Value, selected_function: &str) -> bool {
    let results = &summary["verification-results"];
    let qualified = format!("lib::{selected_function}");
    let Some(target) = summary["func-details"].get(&qualified) else {
        return false;
    };
    results["is-verifying-entire-crate"] == false
        && results["encountered-error"] == true
        && results["encountered-vir-error"] == false
        && results["verified"].as_u64() == Some(0)
        && results["errors"].as_u64().is_some_and(|errors| errors > 0)
        && target["obligation_proof_notes"].as_array().is_some()
        && target["failed_proof_notes"].as_array().is_some()
}

fn selected_function_lines(
    generated_source: &str,
    verify_module: &VerifyModuleSelection,
    selected_function: &str,
) -> Option<RangeInclusive<usize>> {
    let target = selected_function.split("::").collect::<Vec<_>>();
    let target = match verify_module {
        VerifyModuleSelection::CrateRoot if target.first() == Some(&"root") => target.get(1..)?,
        VerifyModuleSelection::CrateRoot | VerifyModuleSelection::InlineModule(_) => {
            target.as_slice()
        }
    };
    let function = *target.last()?;
    let owners = &target[..target.len().checked_sub(1)?];
    let tokens = generated_source.parse::<TokenStream>().ok()?;
    let mut matches = Vec::new();
    find_selected_function(tokens, &[], owners, function, &mut matches);
    if matches.len() == 1 {
        matches.pop()
    } else {
        None
    }
}

fn find_selected_function(
    tokens: TokenStream,
    owner_path: &[String],
    target_owners: &[&str],
    target_function: &str,
    matches: &mut Vec<RangeInclusive<usize>>,
) {
    let tokens = tokens.into_iter().collect::<Vec<_>>();
    for (index, token) in tokens.iter().enumerate() {
        match token {
            TokenTree::Ident(ident) if ident == "mod" => {
                let Some(TokenTree::Ident(name)) = tokens.get(index + 1) else {
                    continue;
                };
                let Some(TokenTree::Group(body)) = tokens[index + 2..]
                    .iter()
                    .find(|token| matches!(token, TokenTree::Group(group) if group.delimiter() == proc_macro2::Delimiter::Brace))
                else {
                    continue;
                };
                let name = name.to_string();
                if target_owners.get(owner_path.len()).copied() == Some(name.as_str()) {
                    let mut nested = owner_path.to_vec();
                    nested.push(name);
                    find_selected_function(
                        body.stream(),
                        &nested,
                        target_owners,
                        target_function,
                        matches,
                    );
                }
            }
            TokenTree::Ident(ident) if ident == "impl" => {
                let Some(body_index) = tokens[index + 1..].iter().position(|token| {
                    matches!(token, TokenTree::Group(group) if group.delimiter() == proc_macro2::Delimiter::Brace)
                }).map(|offset| index + 1 + offset) else {
                    continue;
                };
                let Some(TokenTree::Group(body)) = tokens.get(body_index) else {
                    continue;
                };
                let impl_names = tokens[index + 1..body_index]
                    .iter()
                    .filter_map(|token| match token {
                        TokenTree::Group(group)
                            if group.delimiter() == proc_macro2::Delimiter::Brace =>
                        {
                            None
                        }
                        TokenTree::Ident(ident) => Some(ident.to_string()),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                if let [name] = impl_names.as_slice() {
                    if target_owners.get(owner_path.len()).copied() == Some(name.as_str()) {
                        let mut nested = owner_path.to_vec();
                        nested.push(name.clone());
                        find_selected_function(
                            body.stream(),
                            &nested,
                            target_owners,
                            target_function,
                            matches,
                        );
                    }
                }
            }
            TokenTree::Ident(ident) if ident == "fn" => {
                let Some(TokenTree::Ident(name)) = tokens.get(index + 1) else {
                    continue;
                };
                if owner_path
                    .iter()
                    .map(String::as_str)
                    .eq(target_owners.iter().copied())
                    && name == target_function
                {
                    if let Some(body) = tokens[index + 2..].iter().find_map(|token| match token {
                        TokenTree::Group(group)
                            if group.delimiter() == proc_macro2::Delimiter::Brace =>
                        {
                            Some(group)
                        }
                        _ => None,
                    }) {
                        let start = ident.span().start().line;
                        let end = body.span().end().line.max(start);
                        if start > 0 && end > 0 {
                            matches.push(start..=end);
                        }
                    }
                }
            }
            TokenTree::Group(group)
                if group.delimiter() == proc_macro2::Delimiter::Brace
                    && index > 0
                    && matches!(&tokens[index - 1], TokenTree::Punct(punct) if punct.as_char() == '!')
                    && tokens[..index.saturating_sub(1)].iter().rev().take(4).any(
                        |token| matches!(token, TokenTree::Ident(name) if name == "verus"),
                    ) =>
            {
                find_selected_function(
                    group.stream(),
                    owner_path,
                    target_owners,
                    target_function,
                    matches,
                );
            }
            _ => {}
        }
    }
}

fn selected_error_diagnostics(
    stderr: &[u8],
    staged_source_path: &Path,
    target_lines: &RangeInclusive<usize>,
) -> Vec<String> {
    let Ok(stderr) = std::str::from_utf8(stderr) else {
        return Vec::new();
    };
    let mut blocks = Vec::new();
    let mut current = None::<(String, bool)>;
    for line in stderr.lines() {
        let trimmed = line.trim();
        let is_error = trimmed.starts_with("error:") || trimmed.starts_with("error[");
        let is_peer_diagnostic = trimmed.starts_with("warning:")
            || trimmed.starts_with("note:")
            || trimmed.starts_with("help:");
        if is_error || is_peer_diagnostic {
            if let Some((text, selected)) = current.take() {
                if selected {
                    blocks.push(text);
                }
            }
            if is_error {
                current = Some((trimmed.to_owned(), false));
            }
        } else if let Some((text, selected)) = current.as_mut() {
            text.push('\n');
            text.push_str(line);
            if let Some(line_number) = diagnostic_source_line(trimmed, staged_source_path) {
                *selected |= target_lines.contains(&line_number);
            }
        }
    }
    if let Some((text, selected)) = current {
        if selected {
            blocks.push(text);
        }
    }
    blocks
}

fn diagnostic_source_line(line: &str, expected_path: &Path) -> Option<usize> {
    let location = line.strip_prefix("-->")?.trim();
    let mut parts = location.rsplitn(3, ':');
    let _column = parts.next()?.parse::<usize>().ok()?;
    let line_number = parts.next()?.parse::<usize>().ok()?;
    let path = parts.next()?;
    (Path::new(path) == expected_path).then_some(line_number)
}

fn obligation_diagnostic(diagnostic: &str) -> Option<String> {
    let line = diagnostic.lines().next()?.trim();
    [
        "assertion failed",
        "precondition not satisfied",
        "postcondition not satisfied",
        "loop invariant",
        "invariant not maintained",
        "cannot prove",
    ]
    .iter()
    .any(|recognized| line.contains(recognized))
    .then(|| line.to_owned())
}

fn solver_resource_limit_diagnostic(diagnostic: &str) -> Option<String> {
    let headline = diagnostic.lines().next()?.trim();
    (headline.starts_with("error:") && headline.contains("resource limit (rlimit) exceeded"))
        .then(|| headline.to_owned())
}

fn compiler_diagnostic(stderr: &[u8]) -> Option<String> {
    std::str::from_utf8(stderr)
        .ok()?
        .lines()
        .map(str::trim)
        .find(|line| {
            let Some((code, message)) = line
                .strip_prefix("error[E")
                .and_then(|rest| rest.split_once("]:"))
            else {
                return false;
            };
            !code.is_empty()
                && code.chars().all(|character| character.is_ascii_digit())
                && !message.trim().is_empty()
        })
        .map(str::to_owned)
}

fn unrecognized_completion() -> VerusRunOutcome {
    VerusRunOutcome::Refused {
        reason:
            "Verus completion did not match a recognized proof, compiler, or solver-limit result"
                .into(),
    }
}

fn with_remaining_at(limits: RunLimits, deadline: Instant, now: Instant) -> RunLimits {
    RunLimits {
        wall_clock: deadline.saturating_duration_since(now),
        ..limits
    }
}

fn refused(reason: impl Into<String>) -> VerusRunResult {
    VerusRunResult {
        record: None,
        outcome: VerusRunOutcome::Refused {
            reason: reason.into(),
        },
    }
}
