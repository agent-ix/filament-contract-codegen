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
    select_checked_callable, CheckedFunctionErrorCode, CheckedFunctionResources,
    KaniFunctionHarness, KaniFunctionRequest, OracleGenerationError,
};
use filament_contract_model::{
    CheckedNodeId, CheckedPackageEvidence, CheckedPackageReadLimits, CheckedPackageRefusalCode,
    CheckedPackageV2, CheckedPackageV2ReadResult,
};
use fsl_replay::{
    acquire_checked_closure, CompileUnit, DependencyInput, ReplayLimits, SourceIdentity,
    StageLimits, SuppliedLibrary,
};
use ix_trace_rs::trace;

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

/// What the genuine host path yields for `name`, as `Debug` text: environment, parameters, result.
fn host_prepared(
    source: &str,
    name: &str,
) -> (String, CheckedNodeId, Vec<u8>, CheckedPackageEvidence) {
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
    let selection =
        select_checked_callable(&package, &package, &function, &compiled).expect("selection");
    let owner = checked_function_declarations(&package, &compiled, &selection).expect("owner");
    let resources = CheckedFunctionResources::default();
    let environment = filament_semantic_value::declaration::TypeEnvironment::bounded_with_cancel(
        checked_composite_declarations(&owner).expect("declarations"),
        [],
        resources.environment_limits,
        &resources.cancel,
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
        "{environment:?}|{:?}|{:?}|{location:?}",
        selection.signature().parameters(),
        selection.signature().result()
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
            let manifest = artifact.contents.replacen(
                &format!(
                    "name = \"{}\"",
                    filament_contract_codegen::EXACT_FUNCTION_CRATE_NAME
                ),
                &format!("name = \"{label}\""),
                1,
            );
            manifest.replace(
                "filament-contract-codegen = { git = \"https://github.com/agent-ix/filament-contract-codegen\", branch = \"main\" }",
                &format!(
                    "filament-contract-codegen = {{ path = {:?} }}",
                    env!("CARGO_MANIFEST_DIR")
                ),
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
    let harness = generate_kani_function_harness(&request(source, function, bytes))
        .expect("the harness generates");
    let root = write_harness(label, &harness, &format!("{HOST_KANI_STUB}\n{probe}"));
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
    use filament_exact::{Integer, Meter, ScalarLimits};
    let factory = kani_factory_same();
    let prepared = factory.0.clone();
    assert!(prepared.ready().expect("ready").is_none());
    println!("PROBE:{:?}|{:?}|{:?}|{:?}", prepared.environment, prepared.parameters, prepared.result, prepared.location);
    let large = u64::from(u32::MAX);
    let mut meter = Meter::new(ScalarLimits {
        integer_bits: large, decimal_digits: large, scale_expansion: large, text_input_bytes: large,
        text_scalars: large, normalized_scalars: large, unit_edges: large, value_occurrences: large,
        work_units: large, result_units: large, projection_bytes: u64::MAX,
    });
    let transition = factory.begin()
        .resume(Resume::Start(vec![Value::Integer(Integer::from(0_i64)), Value::Integer(Integer::from(0_i64))]), &mut eval::LiveContext::new(u64::from(u32::MAX)), &mut meter)
        .expect("the rebuilt body runs");
    let Transition::Done(evaluation) = transition else { panic!("one step") };
    assert!(matches!(evaluation.outcome, FamilyOutcome::Evaluated(Outcome::Completed(Value::Boolean(true)))));
}
"#;
    let (expected, observed) = run_probe("kani-harness-same", SAME, "same", probe);
    assert_eq!(observed, expected);
    assert!(
        expected.contains("Int("),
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
    println!("PROBE:{:?}|{:?}|{:?}|{:?}", prepared.environment, prepared.parameters, prepared.result, prepared.location);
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
    println!("PROBE:{:?}|{:?}|{:?}|{:?}", prepared.environment, prepared.parameters, prepared.result, prepared.location);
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

fn run_host_harness(label: &str, harness: &KaniFunctionHarness, extra: &str, passed: usize) {
    let _build = super::scratch_crate::lock_agreement_build();
    let root = write_harness(label, harness, extra);
    let output = Command::new(env!("CARGO"))
        .args([
            "test",
            "--lib",
            "--locked",
            "--offline",
            "-j",
            "4",
            "--",
            "--test-threads=4",
        ])
        .env("CARGO_TARGET_DIR", super::scratch_crate::agreement_target())
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .current_dir(root)
        .output()
        .expect("run the emitted host tests");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains(&format!("ok. {passed} passed; 0 failed")),
        "expected {passed} passing tests:\n{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn linked_request() -> KaniFunctionRequest {
    const LIBRARY: &str = "test/function-library";
    const LIBRARY_PATH: &str = "function-library.native";
    const MODEL: &str = "acme/colors";
    let model_document = filament_specification::ACME_COLORS_DOMAIN_PACKAGE.as_bytes();
    let model_packages = fsl_model_intake::package_input_from_documents([model_document])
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
fn emitted_host_differential_uses_the_retained_inputs() {
    let mut request = linked_request();
    request.read_limits.work = 2_000_000;
    request.source.limits.insert("s1.tokens".to_owned(), 12_345);
    request.source.replay_input_bytes = 900_000;
    request.source.body_resources.ancestor_steps = 7;
    request.source.body_resources.work_units = 11;
    request.source.body_resources.cancelled = Some(filament_exact::CancelCause::Deadline);
    let harness = generate_kani_function_harness(&request).expect("the harness generates");
    let copy = harness
        .artifacts
        .iter()
        .find(|artifact| artifact.path == "src/function-inputs.json")
        .expect("emitted host request");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&copy.contents).expect("request JSON"),
        serde_json::to_value(&request).expect("request serializes"),
    );
    run_host_harness("function-host-retained", &harness, "", 1);

    let mut missing_evidence = request.clone();
    missing_evidence.evidence.dependency_packages.clear();
    assert!(matches!(
        generate_kani_function_harness(&missing_evidence),
        Err(OracleGenerationError::KaniReaderRefused(refusal))
            if refusal.code == CheckedPackageRefusalCode::MissingImport
    ));

    let mut missing_model_evidence = request.clone();
    missing_model_evidence.evidence.domain_packages.clear();
    assert!(matches!(
        generate_kani_function_harness(&missing_model_evidence),
        Err(OracleGenerationError::KaniReaderRefused(refusal))
            if refusal.code == CheckedPackageRefusalCode::MissingImport
    ));

    let mut missing_library_source = request.clone();
    missing_library_source.source.dependencies.clear();
    assert!(matches!(
        generate_kani_function_harness(&missing_library_source),
        Err(OracleGenerationError::KaniOwnerPathRefused {
            code: CheckedFunctionErrorCode::Acquisition
        })
    ));

    request.source.packages.clear();
    assert!(matches!(
        generate_kani_function_harness(&request),
        Err(OracleGenerationError::KaniOwnerPathRefused {
            code: CheckedFunctionErrorCode::Acquisition
        })
    ));
}

#[trace("TC-031", "FR-021-AC-45")]
#[test]
fn emitted_host_differential_declines_undecodable_nested_evidence() {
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
    assert!(matches!(
        request.read(),
        Ok(CheckedPackageV2ReadResult::Admitted(_))
    ));
    assert!(matches!(
        generate_kani_function_harness(&request),
        Err(OracleGenerationError::KaniInputDecoding)
    ));
}

fn mutated_descriptors(source: &str) -> String {
    use quote::ToTokens;
    use syn::{parse::Parser, punctuated::Punctuated, Expr, Item, Stmt, Token};

    let parsed = syn::parse_file(source).expect("the emitted Rust parses");
    let descriptor = parsed
        .items
        .into_iter()
        .find_map(|item| match item {
            Item::Fn(function) if function.sig.ident == "descriptor_prepared" => Some(function),
            _ => None,
        })
        .expect("the emitted descriptor constructor");
    let mutate = |name: &str, position: usize, expr: Expr| {
        let mut new = descriptor.clone();
        new.sig.ident = syn::Ident::new(name, new.sig.ident.span());
        let [Stmt::Expr(Expr::Call(call), None)] = new.block.stmts.as_mut_slice() else {
            panic!("one call constructs the emitted descriptors");
        };
        call.args[position] = expr;
        new.into_token_stream().to_string()
    };
    let [Stmt::Expr(Expr::Call(call), None)] = descriptor.block.stmts.as_slice() else {
        panic!("one call constructs the emitted descriptors");
    };
    let original = call.args[0].to_token_stream().to_string();
    assert_eq!(original.matches("Presence :: Optional").count(), 1);
    let member = mutate(
        "changed_member_presence",
        0,
        syn::parse_str(&original.replacen("Presence :: Optional", "Presence :: Required", 1))
            .expect("record presence mutation parses"),
    );
    let field_name = "\"flag\"";
    assert_eq!(original.matches(field_name).count(), 1);
    let identifier = mutate(
        "changed_member_identifier",
        0,
        syn::parse_str(&original.replacen(field_name, "\"changed_flag\"", 1))
            .expect("record identifier mutation parses"),
    );
    let field_type = "\"flag\" , exact :: ValueType :: Boolean";
    assert_eq!(original.matches(field_type).count(), 1);
    let value_type = mutate(
        "changed_member_type",
        0,
        syn::parse_str(&original.replacen(
            field_type,
            "\"flag\" , exact :: ValueType :: Integer",
            1,
        ))
        .expect("record member type mutation parses"),
    );
    let Expr::Macro(parameters) = &call.args[1] else {
        panic!("parameters use an emitted vector");
    };
    let mut parameters = Punctuated::<Expr, Token![,]>::parse_terminated
        .parse2(parameters.mac.tokens.clone())
        .expect("parameter expressions");
    assert_eq!(parameters.len(), 3);
    parameters[0] = syn::parse_quote!(exact::ValueType::Boolean);
    let parameters = mutate("changed_parameter", 1, syn::parse_quote!(vec![#parameters]));
    let result = mutate(
        "changed_result",
        2,
        syn::parse_quote!(exact::ValueType::Boolean),
    );
    let origin = mutate(
        "changed_location",
        3,
        syn::parse_quote!(sv::location::ExpressionLocation::root(
            sv::location::ExpressionOwner::Body {
                function: "add".to_owned(),
                index: 99
            }
        )),
    );
    [member, identifier, value_type, parameters, result, origin].join("\n")
}

#[trace("TC-031", "FR-021-AC-47")]
#[test]
fn emitted_host_differential_rejects_changed_descriptors_source_and_reader_inputs() {
    let (_, node, package, _) = host_prepared(COMPOSITE, "add");
    let first = request(COMPOSITE, node, package);
    let harness = generate_kani_function_harness(&first).expect("supported scalar harness");
    let mut missing_feature = first;
    missing_feature.evidence.supported_features.clear();
    let missing_feature = serde_json::to_string(&missing_feature).expect("mutated embedded input");
    let source = &harness
        .artifacts
        .iter()
        .find(|item| item.path == "src/lib.rs")
        .expect("emitted library")
        .contents;
    let descriptors = mutated_descriptors(source);

    let other_source = COMPOSITE.replace("flag: Boolean?", "flag: Integer?");
    assert_ne!(other_source, COMPOSITE);
    let (_, node, package, _) = host_prepared(&other_source, "add");
    let other = serde_json::to_string(&request(&other_source, node, package))
        .expect("second genuine request serializes");
    let controls = format!(
        r#"
{descriptors}

#[cfg(all(test, not(kani)))]
mod controls {{
    use super::*;
    use host_differential::{{acquire, admitted, compare, differential, embedded_request, Difference}};
    use filament_contract_codegen::oracle::function::kani_harness::KaniFunctionRequest;
    use filament_contract_codegen::CheckedFunctionErrorCode;

    fn second_request() -> KaniFunctionRequest {{
        KaniFunctionRequest::from_embedded({other:?}).expect("second genuine request")
    }}

    #[test]
    fn descriptor_mutations_disagree_with_the_genuine_prepared_function() {{
        assert_eq!(differential(&embedded_request(), changed_member_presence), Err(Difference::Environment));
        assert_eq!(differential(&embedded_request(), changed_member_identifier), Err(Difference::Environment));
        assert_eq!(differential(&embedded_request(), changed_member_type), Err(Difference::Environment));
        assert_eq!(differential(&embedded_request(), changed_result), Err(Difference::Result));
        assert_eq!(differential(&embedded_request(), changed_parameter), Err(Difference::Parameters));
        assert_eq!(differential(&embedded_request(), changed_location), Err(Difference::Location));
    }}

    #[test]
    fn second_genuine_source_changes_the_environment() {{
        assert_eq!(differential(&second_request(), descriptor_prepared), Err(Difference::Environment));
    }}

    #[test]
    fn different_owner_is_refused_after_admission() {{
        let first = embedded_request();
        let second = second_request();
        let owner = admitted(&first, &first.package_bytes).expect("first owner admitted");
        let other = admitted(&second, &second.package_bytes).expect("second owner admitted");
        let resources = first.source.body_resources.rebuild();
        let acquired = acquire(&owner, &first, &resources).expect("first genuine acquisition");
        assert_eq!(
            compare(&other, &acquired, &first.function, &resources, descriptor_prepared),
            Err(Difference::Owner(CheckedFunctionErrorCode::OwnerIdentityMismatch)),
        );
    }}

    #[test]
    fn truncated_package_is_refused_by_the_reader() {{
        let mut request = embedded_request();
        request.package_bytes.truncate(request.package_bytes.len() / 2);
        assert_eq!(differential(&request, descriptor_prepared), Err(Difference::ReaderRefused));
    }}

    #[test]
    fn missing_feature_is_refused_by_the_reader() {{
        let request = KaniFunctionRequest::from_embedded({missing_feature:?})
            .expect("the altered embedded copy decodes");
        assert_eq!(differential(&request, descriptor_prepared), Err(Difference::ReaderRefused));
    }}
}}
"#,
    );
    run_host_harness("function-host-adverse", &harness, &controls, 6);
}
