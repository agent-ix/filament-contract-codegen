//! IR-1244 S1: the emitted Kani function harness rebuilds its prepared function from
//! host-emitted descriptors under `cfg(kani)`, compiled and run as a real scratch crate.
//!
//! `cfg(kani)` and `cfg(host_kani_stub)` are applied to the emitted crate alone for the
//! host compile, so the dependencies are the normally built ones. The stub cfg is never
//! enabled for Kani instrumentation. The rebuilt environment, parameters, result
//! and location are compared by `Debug` with a host re-implementation of the genuine path: the
//! test assembles the environment from the same owner views itself. It does not run the emitted
//! `PreparedFunction::new`; that real host run is the embedded differential of FR-021-AC-45 (S2).
//! The environment limits are consumed by construction and are asserted on the emitted text in
//! the `kani_harness` unit tests.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use filament_contract_codegen::oracle::function::kani_harness::{
    KaniBodyResources, KaniFunctionSource, KaniLibraryInput, KaniReaderDependency,
    KaniReaderEvidence, KaniSourceUnit,
};
use filament_contract_codegen::{
    checked_composite_declarations, checked_function_declarations, generate_kani_function_harness,
    select_checked_callable, CheckedFunctionErrorCode, KaniFunctionHarness, KaniFunctionRequest,
    OracleGenerationError,
};
use filament_contract_model::{
    CheckedNodeId, CheckedPackageEvidence, CheckedPackageReadLimits, CheckedPackageRefusalCode,
    CheckedPackageV2, CheckedPackageV2BudgetedReadResult, CheckedPackageV2ReadResult,
};
use fsl_replay::{
    acquire_checked_closure, CompileUnit, DependencyInput, ReplayLimits, SourceIdentity,
    StageLimits, SuppliedLibrary,
};
use ix_trace_rs::trace;

fn generate(request: &KaniFunctionRequest) -> Result<KaniFunctionHarness, OracleGenerationError> {
    let bounds = filament_exact::Bounds::new(
        filament_contract_codegen::oracle::function::kani_harness::BODY_VALUE_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage = filament_exact::StorageBudget::new(
        filament_exact::StorageClass::Workspace,
        filament_contract_codegen::oracle::function::kani_harness::BODY_STORAGE_BYTES,
    );
    generate_kani_function_harness(request, &bounds, &storage)
}

const SAME: &str = concat!(
    "language \"ix:native\" edition \"1-draft\";\n",
    "profile v = \"filament.value.complete/v1\";\n",
    "function same using v(left: Int[0, 0], right: Int[0, 0]): Boolean pure { left = right }\n",
);

const COMPOSITE: &str = concat!(
    "language \"ix:native\" edition \"1-draft\";\n",
    "profile v = \"filament.value.complete/v1\";\n",
    "tuple Pair(Boolean, Integer);\n",
    "union Choice { Empty, Some(Pair) }\n",
    "record Holder { pair: Pair; shape: Choice; flag: Boolean?; }\n",
    "function eq using v(x: Holder, y: Holder): Boolean pure { x = y }\n",
    "function add using v(holder: Holder, left: Int[0, 9], right: Int[0, 9]): Integer pure { left + right }\n",
);

/// The host has no `kani` crate; this stands in for the function the emitted rebuild helper
/// calls, with an abort where Kani reports a failed assertion.
const HOST_KANI_STUB: &str = r#"
#[cfg(host_kani_stub)]
mod kani {
    pub fn assert(condition: bool, _message: &'static str) {
        if !condition { std::process::abort() }
    }
}
"#;

const SECOND: &str = concat!(
    "language \"ix:native\" edition \"1-draft\";\n",
    "profile v = \"filament.value.complete/v1\";\n",
    "function alpha using v(left: Int[0, 0], right: Int[0, 0]): Boolean pure { left = right }\n",
    "function beta using v(left: Int[0, 0], right: Int[0, 0]): Boolean pure { left = right }\n",
);

const PATH: &str = "function-owner.native";

fn identity() -> SourceIdentity {
    SourceIdentity::new("agent-ix", "function-owner")
}

/// `Debug` for a value type names only its kind, so the integer bounds are spelled out. The same
/// source runs on the host and, appended to the harness, on the rebuilt parameters.
macro_rules! host_and_harness {
    ($($item:tt)*) => {
        $($item)*
        const INT_BOUNDS_SOURCE: &str = stringify!($($item)*);
    };
}

host_and_harness! {
    fn int_bounds(value_type: &filament_exact::ValueType) -> Option<(String, String)> {
        let filament_exact::ValueType::Int(interval) = value_type else {
            return None;
        };
        let bounds = filament_exact::Bounds::new(
            fsl_foundation::setting::default_value_limits(),
            filament_exact::Cancel::new(),
        );
        let storage = filament_exact::StorageBudget::new(
            filament_exact::StorageClass::Workspace,
            u64::MAX,
        );
        let spell = |value: &filament_exact::Integer| {
            value
                .to_decimal_text(&bounds, &storage)
                .map(|text| text.as_str().to_owned())
                .ok()
        };
        Some((spell(interval.lower())?, spell(interval.upper())?))
    }
}

/// What the genuine host path yields for `name`, as `Debug` text: environment, parameters, result.
fn host_prepared(
    source: &str,
    name: &str,
) -> (String, CheckedNodeId, Vec<u8>, CheckedPackageEvidence) {
    let bounds = filament_exact::Bounds::new(
        filament_contract_codegen::oracle::function::kani_harness::BODY_VALUE_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage = filament_exact::StorageBudget::new(
        filament_exact::StorageClass::Workspace,
        filament_contract_codegen::oracle::function::kani_harness::BODY_STORAGE_BYTES,
    );
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage, "test.kani_function_harness.host"),
    );
    let compiled = acquire_checked_closure(
        CompileUnit {
            source: identity(),
            package_name: "function-owner".to_owned(),
            path: PATH,
            bytes: source.as_bytes(),
        },
        &crate::empty_model_packages(),
        &DependencyInput::default(),
        StageLimits::default(),
        ReplayLimits::default(),
        &exec,
    )
    .expect("genuine checked source");
    let bytes = compiled.package().package().bytes().to_vec();
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    let CheckedPackageV2ReadResult::Admitted(package) =
        CheckedPackageV2::read(&bytes, CheckedPackageReadLimits::bounded(), &evidence)
    else {
        panic!("Contract IR admits the FSL emission");
    };
    let function = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            node.node_tag.as_ref() == "function"
                && node
                    .declaration
                    .as_ref()
                    .is_some_and(|d| d.qualified_name == [Box::<str>::from(name)])
        })
        .expect("named function")
        .node_id
        .clone();
    let selection = select_checked_callable(
        &package,
        &package,
        &function,
        &compiled,
        &bounds,
        exec.storage().budget(),
    )
    .expect("selection");
    let owner = checked_function_declarations(
        &package,
        &compiled,
        &selection,
        &bounds,
        exec.storage().budget(),
    )
    .expect("owner");
    let environment = filament_semantic_value::declaration::TypeEnvironment::bounded(
        checked_composite_declarations(&owner, &bounds, exec.storage().budget())
            .expect("declarations"),
        [],
        filament_semantic_value::declaration::TypeEnvironmentLimits::default(),
        &bounds,
        exec.storage().budget(),
    )
    .and_then(|mut environment| {
        for view in &owner {
            if view.form() == fsl_replay::NominalDeclarationForm::Union {
                let bindings = view
                    .members()
                    .iter()
                    .filter_map(|member| match member {
                        fsl_replay::NominalDeclarationMember::UnionMember { member, .. } => {
                            Some(member.clone())
                        }
                        _ => None,
                    })
                    .collect();
                environment.seal_union_verified(
                    view.key().clone(),
                    view.node().clone(),
                    bindings,
                    &bounds,
                    exec.storage().budget(),
                )?;
            }
        }
        Ok(environment)
    });
    // The index is the function's position among the source's `function` declarations, read
    // from the text independently of the entry under test.
    let index = source
        .lines()
        .filter(|line| line.starts_with("function "))
        .position(|line| line.starts_with(&format!("function {name} ")))
        .expect("the named function is declared in the source");
    let location = filament_semantic_value::location::ExpressionLocation::root(
        filament_semantic_value::location::ExpressionOwner::Body {
            function: name.to_owned(),
            index,
        },
    );
    let text = format!(
        "{environment:?}|{:?}|{:?}|{location:?}|{:?}",
        selection.signature().parameters(),
        selection.signature().result(),
        selection
            .signature()
            .parameters()
            .iter()
            .map(int_bounds)
            .collect::<Vec<_>>()
    );
    (text, function, bytes, evidence)
}

fn request(source: &str, function: CheckedNodeId, package_bytes: Vec<u8>) -> KaniFunctionRequest {
    KaniFunctionRequest {
        package_bytes,
        read_limits: CheckedPackageReadLimits::bounded(),
        evidence: KaniReaderEvidence {
            supported_features: vec!["filament.value.complete/v1".to_owned()],
            ..KaniReaderEvidence::default()
        },
        source: KaniFunctionSource {
            unit: KaniSourceUnit {
                authority: identity().authority,
                identity: identity().identity,
                path: PATH.to_owned(),
                bytes: source.as_bytes().to_vec(),
            },
            packages: Vec::new(),
            dependencies: Vec::new(),
            limits: Default::default(),
            replay_input_bytes: ReplayLimits::default().input_bytes,
            body_resources: KaniBodyResources::default(),
        },
        function,
    }
}

fn write_harness(label: &str, harness: &KaniFunctionHarness, supplement: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(label);
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("src")).expect("scratch directory");
    for artifact in &harness.artifacts {
        let contents = if artifact.path == "Cargo.toml" {
            // One package name per label, so a shared target never reuses a sibling's artifact.
            artifact.contents.replacen(
                &format!(
                    "name = \"{}\"",
                    filament_contract_codegen::EXACT_FUNCTION_CRATE_NAME
                ),
                &format!("name = \"{label}\""),
                1,
            )
        } else if artifact.path == "src/lib.rs" {
            format!("{}\n{supplement}\n", artifact.contents)
        } else {
            artifact.contents.clone()
        };
        fs::write(root.join(&artifact.path), contents).expect("write the scratch file");
    }
    super::scratch_crate::resolve_seeded_lock(&root);
    root
}

/// Compile the emitted harness crate with `cfg(kani)` and return what its probe prints.
fn run_probe(label: &str, source: &str, name: &str, probe: &str) -> (String, String) {
    let (expected, function, bytes, _) = host_prepared(source, name);
    let harness = generate(&request(source, function, bytes)).expect("the harness generates");
    let root = write_harness(
        label,
        &harness,
        &format!("{HOST_KANI_STUB}\n#[cfg(kani)]\n{INT_BOUNDS_SOURCE}\n{probe}"),
    );
    let build = super::scratch_crate::lock_agreement_build();
    let compiled = Command::new(env!("CARGO"))
        .args([
            "rustc",
            "--lib",
            "--profile",
            "test",
            "--locked",
            "--offline",
            "--message-format=json",
            "--",
            "--cfg",
            "kani",
            "--cfg",
            "host_kani_stub",
            "--check-cfg",
            "cfg(kani)",
            "--check-cfg",
            "cfg(host_kani_stub)",
        ])
        .env("CARGO_TARGET_DIR", super::scratch_crate::agreement_target())
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .current_dir(&root)
        .output()
        .expect("spawn cargo");
    assert!(
        compiled.status.success(),
        "the emitted harness must compile under cfg(kani):\n{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let executable = String::from_utf8_lossy(&compiled.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|message| message["reason"] == "compiler-artifact")
        .filter(|message| message["profile"]["test"] == true)
        .find_map(|message| message["executable"].as_str().map(str::to_owned))
        .expect("the test executable");
    let run = Command::new(executable)
        .args(["--nocapture", "--test-threads=1", "kani_probe"])
        .output()
        .expect("run the probe");
    drop(build);
    assert!(
        run.status.success(),
        "probe failed:\n{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    let stdout = String::from_utf8_lossy(&run.stdout).into_owned();
    let observed = stdout
        .lines()
        .find_map(|line| line.split_once("PROBE:").map(|(_, rest)| rest))
        .unwrap_or_else(|| panic!("the probe prints its observation:\n{stdout}"))
        .to_owned();
    (expected, observed)
}

/// FR-021-AC-44: the `cfg(kani)` items compile, rebuild the environment, parameters and result
/// the genuine path yields for a scalar equality case, and the rebuilt body runs.
#[trace("TC-031", "FR-021-AC-44")]
#[test]
fn rebuilt_scalar_equality_matches_the_genuine_path_and_runs() {
    let probe = r#"
#[cfg(kani)]
#[test]
fn kani_probe() {
    use filament_exact::Integer;
    let factory = kani_factory_same();
    let prepared = factory.0.clone();
    assert!(prepared.ready().expect("ready").is_none());
    println!("PROBE:{:?}|{:?}|{:?}|{:?}|{:?}", prepared.environment, prepared.parameters, prepared.result, prepared.location, prepared.parameters.iter().map(int_bounds).collect::<Vec<_>>());
    let mut live = eval::LiveContext::new(u64::from(u32::MAX));
    let bounds = exact::Bounds::new(fsl_foundation::setting::default_value_limits(), exact::Cancel::new());
    let origins = eval::origins::CheckedOriginMaps { units: &[], expression: None };
    let mut exec = eval::Exec::new(&bounds, &origins, eval::StorageLimits::default());
    let transition = factory.begin()
        .resume(Resume::Start(vec![Value::Integer(Integer::from(0_i64)), Value::Integer(Integer::from(0_i64))]), &mut live, &mut exec)
        .expect("the rebuilt body runs");
    let Transition::Done(evaluation) = transition else { panic!("one step") };
    assert!(matches!(evaluation.outcome, FamilyOutcome::Evaluated(Outcome::Completed(Value::Boolean(true)))));
}
"#;
    let (expected, observed) = run_probe("kani-harness-same", SAME, "same", probe);
    assert_eq!(observed, expected);
    assert!(
        expected.contains(r#"Some(("0", "0"))"#),
        "the case has bounded parameters: {expected}"
    );
}

/// FR-021-AC-44: record, tuple and union declarations, with presence and the union seal, rebuild
/// to the environment the genuine path yields.
#[trace("TC-031", "FR-021-AC-44")]
#[test]
fn rebuilt_composite_environment_matches_the_genuine_path() {
    let probe = r#"
#[cfg(kani)]
#[test]
fn kani_probe() {
    let factory = kani_factory_add();
    let prepared = factory.0.clone();
    assert!(prepared.ready().expect("ready").is_none());
    println!("PROBE:{:?}|{:?}|{:?}|{:?}|{:?}", prepared.environment, prepared.parameters, prepared.result, prepared.location, prepared.parameters.iter().map(int_bounds).collect::<Vec<_>>());
}
"#;
    let (expected, observed) = run_probe("kani-harness-composite", COMPOSITE, "add", probe);
    assert_eq!(observed, expected);
    assert!(
        expected.contains("Holder"),
        "the environment holds the declarations: {expected}"
    );
}

/// FR-021-AC-44: a function that is not first in its source is located at its own non-zero body
/// index; the comparison fails if the emitted index is wrong.
#[trace("TC-031", "FR-021-AC-44")]
#[test]
fn a_later_function_rebuilds_with_its_own_body_index() {
    let probe = r#"
#[cfg(kani)]
#[test]
fn kani_probe() {
    let prepared = kani_factory_beta().0.clone();
    println!("PROBE:{:?}|{:?}|{:?}|{:?}|{:?}", prepared.environment, prepared.parameters, prepared.result, prepared.location, prepared.parameters.iter().map(int_bounds).collect::<Vec<_>>());
}
"#;
    let (expected, observed) = run_probe("kani-harness-second", SECOND, "beta", probe);
    assert!(
        expected.contains("index: 1"),
        "the fixture's function is at index 1: {expected}"
    );
    assert_eq!(observed, expected);
    assert_ne!(observed, expected.replace("index: 1", "index: 0"));
}

fn linked_request() -> KaniFunctionRequest {
    const LIBRARY: &str = "test/function-library";
    const LIBRARY_PATH: &str = "function-library.native";
    const MODEL: &str = "acme/colors";
    let model_document = filament_specification::ACME_COLORS_DOMAIN_PACKAGE.as_bytes();
    let bounds = filament_exact::Bounds::new(
        filament_contract_codegen::oracle::function::kani_harness::BODY_VALUE_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage = filament_exact::StorageBudget::new(
        filament_exact::StorageClass::Workspace,
        filament_contract_codegen::oracle::function::kani_harness::BODY_STORAGE_BYTES,
    );
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage, "test.kani_function_harness.linked"),
    );
    let model_packages = fsl_model_intake::package_input_from_documents(
        [model_document],
        &bounds,
        exec.storage().budget(),
    )
    .expect("genuine domain package document");
    let library_source = SourceIdentity::new("agent-ix", "function-library");
    let library = acquire_checked_closure(
        CompileUnit {
            source: library_source.clone(),
            package_name: LIBRARY.to_owned(),
            path: LIBRARY_PATH,
            bytes: SAME.as_bytes(),
        },
        &crate::empty_model_packages(),
        &DependencyInput::default(),
        StageLimits::default(),
        ReplayLimits::default(),
        &exec,
    )
    .expect("genuine library package");
    let dependencies = DependencyInput::new([SuppliedLibrary {
        identity: LIBRARY.to_owned(),
        source: library_source.clone(),
        path: LIBRARY_PATH.to_owned(),
        bytes: SAME.as_bytes().to_vec(),
    }])
    .expect("genuine source library");
    let source = SECOND.replacen(
        "function alpha",
        "import \"test/function-library\" as lib;\nmodel M = \"acme/colors\";\nfunction alpha",
        1,
    ) + "function uses_library using v(x: Int[0, 0], y: Int[0, 0]): Boolean pure { lib::same(x, y) }\n";
    let compiled = acquire_checked_closure(
        CompileUnit {
            source: identity(),
            package_name: "function-owner".to_owned(),
            path: PATH,
            bytes: source.as_bytes(),
        },
        &model_packages,
        &dependencies,
        StageLimits::default(),
        ReplayLimits::default(),
        &exec,
    )
    .expect("genuine checked source with a library import and selected model");

    let library_bytes = library.package().package().bytes();
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    let CheckedPackageV2ReadResult::Admitted(library_package) = CheckedPackageV2::read(
        library_bytes,
        CheckedPackageReadLimits::bounded(),
        &evidence,
    ) else {
        panic!("the strict reader admits the library");
    };
    evidence
        .insert_dependency_package(
            LIBRARY,
            std::sync::Arc::<CheckedPackageV2>::from(library_package),
        )
        .expect("retain the admitted library as reader evidence");
    evidence
        .insert_domain_package_document(MODEL, model_document)
        .expect("retain the original model document as reader evidence");
    let bytes = compiled.package().package().bytes();
    let CheckedPackageV2ReadResult::Admitted(package) =
        CheckedPackageV2::read(bytes, CheckedPackageReadLimits::bounded(), &evidence)
    else {
        panic!("the strict reader admits the importing unit");
    };
    let function = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            node.node_tag.as_ref() == "function"
                && node.declaration.as_ref().is_some_and(|declaration| {
                    declaration.qualified_name == [Box::<str>::from("beta")]
                })
        })
        .expect("the selected local declaration")
        .node_id
        .clone();
    let mut request = request(&source, function, bytes.to_vec());
    request.source.packages.push(model_document.to_vec());
    request
        .evidence
        .domain_packages
        .push((MODEL.to_owned(), model_document.to_vec()));
    request
        .evidence
        .dependency_packages
        .push(KaniReaderDependency {
            identity: LIBRARY.to_owned(),
            package_bytes: library_bytes.to_vec(),
            read_limits: CheckedPackageReadLimits::bounded(),
            evidence: KaniReaderEvidence {
                supported_features: vec!["filament.value.complete/v1".to_owned()],
                ..KaniReaderEvidence::default()
            },
        });
    request.source.dependencies.push(KaniLibraryInput {
        identity: LIBRARY.to_owned(),
        units: vec![KaniSourceUnit {
            authority: library_source.authority,
            identity: library_source.identity,
            path: LIBRARY_PATH.to_owned(),
            bytes: SAME.as_bytes().to_vec(),
        }],
        refinement_internals: None,
        integer_division: None,
    });
    request
}

#[trace("TC-031", "FR-021-AC-45")]
#[test]
fn generated_harness_preserves_retained_inputs() {
    let mut request = linked_request();
    request.read_limits.bytes = 2_000_000;
    request.source.limits.insert("s1.tokens".to_owned(), 12_345);
    request.source.replay_input_bytes = 900_000;
    request.source.body_resources.ancestor_steps = 7;
    request.source.body_resources.cancelled = Some(filament_exact::CancelCause::Deadline);
    let harness = generate(&request).expect("the harness generates");
    let copy = harness
        .artifacts
        .iter()
        .find(|artifact| artifact.path == "src/function-inputs.json")
        .expect("emitted host request");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&copy.contents).expect("request JSON"),
        serde_json::to_value(&request).expect("request serializes"),
    );
    let support = harness
        .artifacts
        .iter()
        .find(|artifact| artifact.path == "src/application_support.rs")
        .expect("the generated harness carries application support");
    assert_eq!(
        support.contents,
        include_str!("../../crates/oracle/src/oracle/function/application_support.rs")
    );
    let source = harness
        .artifacts
        .iter()
        .find(|artifact| artifact.path == "src/lib.rs")
        .expect("generated library");
    assert!(!source.contents.contains("filament_contract_codegen"));
    assert!(!source.contents.contains("host_differential"));

    let mut missing_evidence = request.clone();
    missing_evidence.evidence.dependency_packages.clear();
    assert!(matches!(
        generate(&missing_evidence),
        Err(OracleGenerationError::KaniReaderRefused(refusal))
            if refusal.code == CheckedPackageRefusalCode::MissingImport
    ));

    let mut missing_model_evidence = request.clone();
    missing_model_evidence.evidence.domain_packages.clear();
    assert!(matches!(
        generate(&missing_model_evidence),
        Err(OracleGenerationError::KaniReaderRefused(refusal))
            if refusal.code == CheckedPackageRefusalCode::MissingImport
    ));

    let mut missing_library_source = request.clone();
    missing_library_source.source.dependencies.clear();
    assert!(matches!(
        generate(&missing_library_source),
        Err(OracleGenerationError::KaniOwnerPathRefused {
            code: CheckedFunctionErrorCode::Acquisition
        })
    ));

    request.source.packages.clear();
    assert!(matches!(
        generate(&request),
        Err(OracleGenerationError::KaniOwnerPathRefused {
            code: CheckedFunctionErrorCode::Acquisition
        })
    ));
}

#[trace("TC-031", "FR-021-AC-45")]
#[test]
fn generated_harness_declines_undecodable_nested_evidence() {
    let (_, function, bytes, _) = host_prepared(SAME, "same");
    let mut request = request(SAME, function, bytes);
    for depth in 0..43 {
        request.evidence = KaniReaderEvidence {
            supported_features: vec!["filament.value.complete/v1".to_owned()],
            dependency_packages: vec![KaniReaderDependency {
                identity: format!("unused-evidence-{depth}"),
                package_bytes: request.package_bytes.clone(),
                read_limits: request.read_limits,
                evidence: request.evidence,
            }],
            ..KaniReaderEvidence::default()
        };
    }

    let payload = serde_json::to_string(&request).expect("serialization supports the depth");
    assert!(KaniFunctionRequest::from_embedded(&payload)
        .expect_err("the host decoder limits nesting")
        .to_string()
        .contains("recursion limit exceeded"));
    let bounds = filament_exact::Bounds::new(
        filament_contract_codegen::oracle::function::kani_harness::BODY_VALUE_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage = filament_exact::StorageBudget::new(
        filament_exact::StorageClass::Workspace,
        filament_contract_codegen::oracle::function::kani_harness::BODY_STORAGE_BYTES,
    );
    assert!(matches!(
        request.read(&bounds, &storage),
        Ok(CheckedPackageV2BudgetedReadResult::Admitted(_))
    ));
    assert!(matches!(
        generate(&request),
        Err(OracleGenerationError::KaniInputDecoding)
    ));
}

#[trace("TC-031", "FR-021-AC-47")]
#[test]
fn generated_harness_carries_the_standalone_support_module() {
    let (_, node, package, _) = host_prepared(COMPOSITE, "add");
    let harness = generate(&request(COMPOSITE, node, package)).expect("supported scalar harness");
    let source = &harness
        .artifacts
        .iter()
        .find(|item| item.path == "src/lib.rs")
        .expect("emitted library")
        .contents;
    assert!(source.contains("mod application_support;"));
    assert!(!source.contains("filament_contract_codegen"));
    assert!(!source.contains("host_differential"));
    let support = harness
        .artifacts
        .iter()
        .find(|item| item.path == "src/application_support.rs")
        .expect("emitted application support");
    assert_eq!(
        support.contents,
        include_str!("../../crates/oracle/src/oracle/function/application_support.rs")
    );
}
