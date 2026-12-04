//! Synthetic projections and exports are explicit; native control below uses real LLVM.
use crate::scratch_crate::{runtime_dependency, write_manifest};
use filament_contract_codegen::{
    analyze_bound_coverage, generate_bound_oracles, ArtifactBytes, BoundCoverageInputs,
    BoundOracleGeneration,
};
use filament_contract_model::{BoundPackage, EXECUTABLE_PROJECTION_FORMAT};
use ix_trace_rs::trace;
use serde_json::{json, Value};

fn span() -> Value {
    let source = json!({"document":"synthetic-coverage", "revision":1});
    json!({"start":{"source":source,"line":1,"column":1,"byte_offset":0},
        "end":{"source":source,"line":1,"column":2,"byte_offset":1}})
}

fn input(name: &str) -> Value {
    json!({"node":"value_reference","name":name,"observation":"current","source":span()})
}

fn op(operator: &str, left: Value, right: Value) -> Value {
    json!({"node":"boolean","operator":operator,"left":left,"right":right,"source":span()})
}

fn expressions() -> Vec<Value> {
    let implication = || op("implication", input("a"), input("b"));
    vec![
        implication(),
        input("a"),
        op(
            "total_and",
            implication(),
            op("implication", input("b"), input("a")),
        ),
        implication(),
        op(
            "implication",
            input("a"),
            op("implication", input("b"), input("a")),
        ),
        implication(),
        // An implication in the antecedent distinguishes left-own-right from pre-order.
        op("implication", implication(), input("a")),
    ]
}

fn projection(package: &str, expressions: &[Value], info: bool) -> Value {
    let owner = json!({"package":package,"requirement":"FR-001","revision":7});
    let anchor = json!({"kind":"pre","operation":"check"});
    let mut clauses = Vec::new();
    let mut bindings = Vec::new();
    for (index, expression) in expressions.iter().enumerate() {
        let id = format!("c{index}");
        let text = expression.to_string();
        let names: Vec<_> = ["a", "b"]
            .into_iter()
            .filter(|name| text.contains(&format!("\"name\":\"{name}\"")))
            .collect();
        let children: Vec<_> = names
            .iter()
            .map(|name| {
                json!({"node":"reference", "identity":{
            "requirement":owner,"kind":"input","path":[name],"observation":"current"}})
            })
            .collect();
        clauses.push(
            json!({"id":id,"kind":"precondition","anchor":anchor,"source":span(),
            "body":{"node":"composite","children":children}}),
        );
        let values: Vec<_> = names
            .iter()
            .map(|name| {
                json!({"name":name,"kind":"input",
            "value_type":{"kind":"boolean"},"source":span()})
            })
            .collect();
        bindings.push(
            json!({"clause":{"requirement":owner,"clause":id},"expression":{
            "owner":owner,"types":[],"values":values,"functions":[],"expression":expression,
            "expected_type":{"kind":"boolean"},"execution_point":anchor,"clause_root":true}}),
        );
    }
    if info {
        clauses.push(
            json!({"id":"info","kind":"information","source":span(),"body":{"node":"literal"}}),
        );
    }
    json!({"format":EXECUTABLE_PROJECTION_FORMAT,"package":{"id":package,
        "schema_version":{"major":1,"minor":1},"source":{"document":"synthetic-coverage","revision":1},
        "requirements":[{"id":"FR-001","revision":7,"source":span(),"clauses":clauses}]},"bindings":bindings})
}

fn generate(value: &Value) -> (BoundPackage, BoundOracleGeneration) {
    let package = BoundPackage::from_json_bytes(&serde_json::to_vec(value).unwrap()).unwrap();
    let generated = generate_bound_oracles(&package).unwrap();
    (package, generated)
}

fn inventory(generated: &BoundOracleGeneration) -> Vec<(String, Vec<u8>)> {
    match generated {
        BoundOracleGeneration::Generated(g) => g
            .bundle()
            .artifacts()
            .iter()
            .map(|a| (a.path.clone(), a.contents.as_bytes().to_vec()))
            .collect(),
        BoundOracleGeneration::NoExecutable(_) => Vec::new(),
    }
}

fn export(generated: &BoundOracleGeneration) -> Value {
    let mut files = Vec::new();
    if let BoundOracleGeneration::Generated(g) = generated {
        for clause in g.clauses() {
            let map: Vec<filament_contract_codegen::SourceRegion> =
                serde_json::from_str(&clause.bundle().source_map.contents).unwrap();
            let mut segments = Vec::new();
            for region in map {
                if let Some(p) = region.probe {
                    segments.push(json!([p.line, p.start_column, 1, true, true, false]));
                    segments.push(json!([p.line, p.end_column, 0, false, false, false]));
                }
            }
            segments.sort_by_key(|s| (s[0].as_u64().unwrap(), s[1].as_u64().unwrap()));
            files.push(json!({"filename":clause.bundle().rust.path,"segments":segments}));
        }
    }
    json!({"type":"llvm.coverage.json.export",
        "cargo_llvm_cov":{"manifest_path":"/fixture/Cargo.toml"},"data":[{"files":files}]})
}

fn analyze(
    package: &BoundPackage,
    generated: &BoundOracleGeneration,
    artifacts: &[(String, Vec<u8>)],
    coverage: Option<&[u8]>,
) -> Value {
    let borrowed: Vec<_> = artifacts
        .iter()
        .map(|(path, bytes)| ArtifactBytes { path, bytes })
        .collect();
    let report = analyze_bound_coverage(
        package,
        generated,
        BoundCoverageInputs {
            source_root: "/fixture",
            artifacts: &borrowed,
            llvm_export: coverage,
        },
    );
    let value: Value = serde_json::from_slice(&report.to_json_bytes().unwrap()).unwrap();
    validate_schema(&value);
    value
}

fn schema() -> jsonschema::JSONSchema {
    let schema: Value =
        serde_json::from_str(filament_contract_codegen::BOUND_COVERAGE_SCHEMA).unwrap();
    jsonschema::JSONSchema::options()
        .with_draft(jsonschema::Draft::Draft202012)
        .compile(&schema)
        .unwrap()
}

fn validate_schema(value: &Value) {
    let validator = schema();
    let errors: Vec<_> = match validator.validate(value) {
        Ok(()) => Vec::new(),
        Err(errors) => errors.map(|e| e.to_string()).collect(),
    };
    assert!(errors.is_empty(), "schema errors {errors:?}: {value}");
}

#[trace("TC-006", "FR-004-AC-4", "FR-004-AC-5", "FR-004-AC-9")]
#[test]
fn strict_domain_schema_refuses_qualification_and_erased_identity() {
    let (package, generated) = generate(&projection("coverage/schema", &expressions(), true));
    let bytes = serde_json::to_vec(&export(&generated)).unwrap();
    let report = analyze(&package, &generated, &inventory(&generated), Some(&bytes));
    let validator = schema();
    assert!(validator.is_valid(&report));
    for (pointer, replacement) in [
        ("/state", json!("passed")),
        ("/population", json!("not_emitted")),
        ("/clauses/0/classification", Value::Null),
        ("/clauses/0/identity/requirement/package", json!("")),
        ("/clauses/0/consequents/0/count", Value::Null),
    ] {
        let mut bad = report.clone();
        *bad.pointer_mut(pointer).unwrap() = replacement;
        assert!(!validator.is_valid(&bad), "schema accepts {pointer}");
    }
    let mut bad = report;
    bad["verified"] = json!(true);
    assert!(!validator.is_valid(&bad));
}

#[trace("TC-006", "FR-004-AC-5", "FR-004-AC-7")]
#[test]
fn resource_profile_and_path_refusals_preserve_no_classifications() {
    let (package, generated) = generate(&projection("coverage/refusals", &expressions(), true));
    let artifacts = inventory(&generated);
    let mut unsupported = export(&generated);
    unsupported["type"] = json!("other");
    let oversized = vec![b' '; filament_contract_codegen::MAX_COVERAGE_BYTES + 1];
    for bytes in [serde_json::to_vec(&unsupported).unwrap(), oversized] {
        let result = analyze(&package, &generated, &artifacts, Some(&bytes));
        assert_eq!(result["state"], "unsupported");
        assert_eq!(result["population"], "not_emitted");
        assert!(result["clauses"].as_array().unwrap().is_empty());
    }
    let mut aliased = export(&generated);
    let original = aliased["data"][0]["files"][0]["filename"]
        .as_str()
        .unwrap()
        .to_string();
    aliased["data"][0]["files"][0]["filename"] = json!(format!("/fixture//./{original}"));
    assert_eq!(
        analyze(
            &package,
            &generated,
            &artifacts,
            Some(&serde_json::to_vec(&aliased).unwrap())
        )["state"],
        "complete"
    );
    let duplicate = aliased["data"][0]["files"][0].clone();
    aliased["data"][0]["files"]
        .as_array_mut()
        .unwrap()
        .push(duplicate);
    let report = analyze(
        &package,
        &generated,
        &artifacts,
        Some(&serde_json::to_vec(&aliased).unwrap()),
    );
    assert_eq!(report["state"], "invalid_input");
    assert_eq!(report["diagnostics"][0]["code"], "duplicate_file");
    assert!(report["clauses"].as_array().unwrap().is_empty());
    let mut paths = artifacts;
    paths[0].0 = "../foreign".to_owned();
    assert_eq!(
        analyze(&package, &generated, &paths, None)["state"],
        "invalid_input"
    );
}

#[trace(
    "TC-006",
    "FR-004-AC-1",
    "FR-004-AC-2",
    "FR-004-AC-3",
    "FR-004-AC-7",
    "FR-004-AC-9"
)]
#[test]
fn complete_bound_package_is_observed_against_actual_native_llvm() {
    use crate::scratch_crate::TemporaryDirectory;
    use std::{fs, path::PathBuf, process::Command};
    let scratch = TemporaryDirectory::new("bound-coverage-native");
    let root = scratch.path.clone();
    let (package, generated) = generate(&projection("coverage/native", &expressions(), true));
    let BoundOracleGeneration::Generated(g) = &generated else {
        panic!("native expected executable")
    };
    let source_root = root.join("package");
    filament_contract_codegen::write_bundle_atomic(g.bundle(), &source_root).unwrap();
    let mut modules = String::from("#![allow(dead_code)]\n");
    let mut calls = String::from("#[test] fn native_run() {\n");
    for (index, clause) in g.clauses().iter().enumerate() {
        let rust = &clause.bundle().rust;
        let symbol = rust
            .contents
            .lines()
            .find_map(|l| l.strip_prefix("pub fn "))
            .unwrap()
            .split('(')
            .next()
            .unwrap();
        modules.push_str(&format!(
            "#[path = {:?}] mod c{index};\n",
            rust.path.strip_prefix("src/").unwrap()
        ));
        let arguments = match index {
            0 => "std::hint::black_box(false), std::hint::black_box(true)",
            1 => "std::hint::black_box(true)",
            2 | 4 | 6 => "std::hint::black_box(true), std::hint::black_box(false)",
            5 => "std::hint::black_box(true), std::hint::black_box(true)",
            _ => continue,
        };
        let negation = if index == 2 { "!" } else { "" };
        calls.push_str(&format!(
            "assert!({negation}c{index}::{symbol}({arguments}));\n"
        ));
    }
    calls.push_str("}\n");
    modules.push_str(&calls);
    fs::write(source_root.join("src/lib.rs"), modules).unwrap();
    write_manifest(
        &source_root,
        &format!(
            "[package]\nname=\"bound-coverage-native\"\nversion=\"0.0.0\"\nedition=\"2021\"\n[dependencies]\n{}\n[workspace]\n",
            runtime_dependency(&[])
        ),
    );
    let Some(toolchain) = option_env!("RUSTUP_TOOLCHAIN") else {
        panic!("native coverage requires the running test's recorded rustup toolchain");
    };
    let sysroot = Command::new("rustc")
        .args(["--print", "sysroot"])
        .env("RUSTUP_TOOLCHAIN", toolchain)
        .output()
        .unwrap();
    assert!(sysroot.status.success());
    let tools = PathBuf::from(String::from_utf8(sysroot.stdout).unwrap().trim())
        .join("lib/rustlib/x86_64-unknown-linux-gnu/bin");
    for tool in ["llvm-cov", "llvm-profdata"] {
        assert!(tools.join(tool).is_file(), "qualified tool missing");
    }
    let out = Command::new("cargo")
        .args(["llvm-cov", "--offline", "--json", "--output-path"])
        .env("RUSTUP_TOOLCHAIN", toolchain)
        .arg(source_root.join("coverage.json"))
        .current_dir(&source_root)
        .env("CARGO_TARGET_DIR", root.join("target"))
        .env("LLVM_COV", tools.join("llvm-cov"))
        .env("LLVM_PROFDATA", tools.join("llvm-profdata"))
        .env("CARGO_PROFILE_TEST_OPT_LEVEL", "0")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "native LLVM: {}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    // Re-read actual published bytes after the native producer. Digest claims from generation alone do not suffice.
    let artifacts: Vec<_> = g
        .bundle()
        .artifacts()
        .iter()
        .map(|a| (a.path.clone(), fs::read(source_root.join(&a.path)).unwrap()))
        .collect();
    let borrowed: Vec<_> = artifacts
        .iter()
        .map(|(path, bytes)| ArtifactBytes { path, bytes })
        .collect();
    let coverage = fs::read(source_root.join("coverage.json")).unwrap();
    let report = analyze_bound_coverage(
        &package,
        &generated,
        BoundCoverageInputs {
            source_root: source_root.to_str().unwrap(),
            artifacts: &borrowed,
            llvm_export: Some(&coverage),
        },
    );
    let report: Value = serde_json::from_slice(&report.to_json_bytes().unwrap()).unwrap();
    validate_schema(&report);
    assert_eq!(report["state"], "complete", "{report}");
    assert_eq!(report["informational"].as_array().unwrap().len(), 1);
    assert_eq!(report["clauses"].as_array().unwrap().len(), 7);
    for (clause, classification) in report["clauses"].as_array().unwrap().iter().zip([
        "vacuous",
        "exercised",
        "partially_exercised",
        "unexecuted",
        "partially_exercised",
        "exercised",
        "partially_exercised",
    ]) {
        assert_eq!(clause["classification"], classification, "{clause}");
    }
    assert_eq!(
        report["clauses"][6]["consequents"],
        json!([{"ordinal":0,"count":1},{"ordinal":1,"count":0}])
    );
    // Mutate the real export's healthy 1/1 observation, not a hand-authored native claim.
    assert_eq!(report["clauses"][5]["evaluation_count"], 1);
    assert_eq!(report["clauses"][5]["consequents"][0]["count"], 1);
    let mut changed: Value = serde_json::from_slice(&coverage).unwrap();
    let clause = &g.clauses()[5];
    let map: Vec<filament_contract_codegen::SourceRegion> =
        serde_json::from_str(&clause.bundle().source_map.contents).unwrap();
    let probe = map[2].probe.unwrap();
    let expected_path = source_root.join(&clause.bundle().rust.path);
    let file = changed["data"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .flat_map(|d| d["files"].as_array_mut().unwrap().iter_mut())
        .find(|f| f["filename"] == expected_path.to_str().unwrap())
        .unwrap();
    let segments = file["segments"].as_array_mut().unwrap();
    let position = |s: &Value| (s[0].as_u64().unwrap(), s[1].as_u64().unwrap());
    let index = segments
        .windows(2)
        .position(|p| {
            position(&p[0]) <= (probe.line as u64, probe.start_column as u64)
                && (probe.line as u64, probe.end_column as u64) <= position(&p[1])
                && p[0][3] == true
                && p[0][5] == false
        })
        .unwrap();
    assert_eq!(segments[index][2], 1);
    segments[index][2] = json!(2);
    let changed_bytes = serde_json::to_vec(&changed).unwrap();
    let changed = analyze_bound_coverage(
        &package,
        &generated,
        BoundCoverageInputs {
            source_root: source_root.to_str().unwrap(),
            artifacts: &borrowed,
            llvm_export: Some(&changed_bytes),
        },
    );
    let changed: Value = serde_json::from_slice(&changed.to_json_bytes().unwrap()).unwrap();
    validate_schema(&changed);
    assert_eq!(changed["state"], "incomplete");
    assert!(changed["clauses"][5]["classification"].is_null());
    assert_eq!(changed["clauses"][5]["consequents"][0]["count"], 2);
    assert_eq!(
        changed["clauses"][5]["diagnostics"][0]["code"],
        "inconsistent_observation"
    );
}

#[test]
#[trace(
    "TC-006",
    "FR-004-AC-10",
    "FR-004-AC-13",
    "FR-004-AC-14",
    "FR-267-AC-5",
    "FR-267-AC-9",
    "FR-004-AC-12"
)]
fn live_command_error_stays_typed_non_success_with_a_live_campaign() {
    use filament_canonical::Node;
    use filament_contract_codegen::{
        run_live_bound_coverage, LiveBoundCoverageLimits, LiveFslOutcomeKind,
    };
    use fsl_replay::spine::NativeRunResult;

    let (package, generated) = generate(&projection("coverage/live-binding", &expressions(), true));
    let fsl_command_error = serde_json::to_vec(&json!({
        "format": "native-run-result/2",
        "stage": "profile",
        "cause": "unsupported-selection",
        "code": "unknown_edition",
        "message": "profile command failed",
        "details": {"phase": "profile", "code": "unknown_edition", "path": "program.native"},
        "basis": "unavailable"
    }))
    .unwrap();

    let run = run_live_bound_coverage(
        &package,
        &generated,
        fsl_command_error.as_slice(),
        LiveBoundCoverageLimits {
            max_encoded_input_bytes: 4096,
            max_decoded_working_bytes: 64 * 1024,
        },
    )
    .expect("the generated campaign and LLVM export run in one invocation");

    assert_eq!(run.fsl_outcome_kind(), LiveFslOutcomeKind::CommandError);
    assert!(run.producer_was_live());
    assert!(!run.has_qualified_measurements());
    assert!(run.analysis().is_none());

    let NativeRunResult::CommandError(command_error) = run.fsl_result() else {
        panic!("the strict FSL reader's command-error variant must be retained");
    };
    assert_eq!(command_error.stage(), "profile");
    assert_eq!(command_error.code(), "unknown_edition");
    assert_eq!(command_error.cause(), Some("unsupported-selection"));
    assert_eq!(command_error.message(), "profile command failed");
    let details = command_error.details();
    assert!(matches!(
        details.get("phase").unwrap().node(),
        Node::String("profile")
    ));
    assert!(matches!(
        details.get("code").unwrap().node(),
        Node::String("unknown_edition")
    ));
    assert!(matches!(
        details.get("path").unwrap().node(),
        Node::String("program.native")
    ));
}

#[test]
#[trace(
    "TC-006",
    "FR-004-AC-10",
    "FR-004-AC-13",
    "FR-004-AC-14",
    "FR-267-AC-5",
    "FR-267-AC-9",
    "FR-004-AC-12"
)]
fn live_generated_campaign_retains_clause_result_without_fsl_identity() {
    use filament_contract_codegen::{
        run_live_bound_coverage, BoundAnalysisState, LiveBoundCoverageLimits, LiveFslOutcomeKind,
    };
    use fsl_replay::spine::{
        write_clause_run_result, ClauseDisposition, ClauseRunReport, NativeRunResult,
    };
    use fsl_replay::SettlementBasis;

    let (package, generated) = generate(&projection("coverage/live-clause", &expressions(), true));
    // This omits FSL's package_id/claim identity. It does not omit the separate
    // CG producer/artifact binding receipt created by the live runner.
    let wire = write_clause_run_result(&ClauseRunReport {
        binding: None,
        disposition: ClauseDisposition::MissingName {
            name: "Absent".to_owned(),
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
    .unwrap();

    let run = run_live_bound_coverage(
        &package,
        &generated,
        wire.as_slice(),
        LiveBoundCoverageLimits {
            max_encoded_input_bytes: 4096,
            max_decoded_working_bytes: 64 * 1024,
        },
    )
    .expect("the producer binds the exact source, profile, and export chain");

    assert_eq!(run.fsl_outcome_kind(), LiveFslOutcomeKind::Clause);
    assert!(run.producer_was_live());
    assert!(!run.has_qualified_measurements());
    let NativeRunResult::Clause(clause_run) = run.fsl_result() else {
        panic!("the strict FSL reader's clause-run variant must be retained");
    };
    assert_eq!(clause_run.stage(), "select");
    assert_eq!(clause_run.category(), "refusal");
    assert_eq!(clause_run.code(), Some("missing_declaration"));
    assert_eq!(clause_run.cause(), Some("missing-name"));
    assert_eq!(clause_run.truth(), None);
    assert_eq!(clause_run.basis(), "unavailable");
    assert!(!clause_run.has_witness());
    let analysis = run
        .analysis()
        .expect("a clause result retains observations");
    assert_eq!(
        analysis.state(),
        BoundAnalysisState::Complete,
        "{}",
        String::from_utf8_lossy(&analysis.to_json_bytes().unwrap())
    );
}

#[test]
#[trace("TC-006", "FR-267-AC-5", "FR-004-AC-12")]
fn live_campaign_retains_decisive_clause_basis_and_witness() {
    use filament_contract_codegen::{run_live_bound_coverage, LiveBoundCoverageLimits};
    use filament_exact::{Integer, Value};
    use fsl_replay::spine::{
        write_clause_run_result, ClauseDisposition, ClauseRunReport, NativeRunResult, RunBinding,
    };
    use fsl_replay::SettlementBasis;
    use fsl_replay::{
        CallOutcome, CallValue, DecidingElement, ObservationIdentity, OccurrenceKey, Origin, Role,
        RuntimeValuePath, SeparatingWitnessRecord, ValuePathStep, ValuePathSubject, WireGraph,
    };

    let (package, generated) = generate(&projection(
        "coverage/decisive-result",
        &expressions(),
        true,
    ));
    let (receipt_package, receipt_clause, receipt_occurrence) =
        super::v2_integer_comparison_admission::admitted("self.balance >= pre(self.balance)");
    let resolved = receipt_package.resolved_graph();
    let graph = WireGraph::new(resolved.nodes.iter().map(|node| &node.node_id))
        .expect("the admitted V2 receipt package graph resolves its identities");
    let occurrence = OccurrenceKey::new(
        graph
            .key(&receipt_clause)
            .expect("the witness occurrence has a package node key"),
        Origin::new(Role::new("claim"), receipt_occurrence.ordinal),
    );
    let package_id = filament_contract_model::ContractSourceV1 {
        name: receipt_package.name().to_owned().into(),
        lock: receipt_package.lock().clone(),
    };
    let wire = write_clause_run_result(&ClauseRunReport {
        binding: Some(Box::new(RunBinding {
            package_id: package_id.clone(),
            claim: Some(occurrence.clone()),
        })),
        disposition: ClauseDisposition::Evaluate(CallOutcome::Completed(CallValue::Boolean(false))),
        usage: Default::default(),
        basis: SettlementBasis::DecisiveCounterexample,
        witness: Some(SeparatingWitnessRecord {
            quantifier: Some(occurrence.clone()),
            deciding_comparison: None,
            operands: None,
            decision_path: None,
            deciding_element: DecidingElement::Value(Value::Integer(Integer::from(600_i64))),
            index: Some(1),
            value_path: RuntimeValuePath {
                observation: ObservationIdentity {
                    authority: "test".to_owned(),
                    identity: "decisive-run".to_owned(),
                },
                subject: ValuePathSubject::Built(occurrence),
                steps: vec![ValuePathStep::Index(1)],
            },
            trace_position: None,
        }),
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
    .expect("the typed decisive clause result is valid");

    let run = run_live_bound_coverage(
        &package,
        &generated,
        wire.as_slice(),
        LiveBoundCoverageLimits {
            max_encoded_input_bytes: 16 * 1024,
            max_decoded_working_bytes: 256 * 1024,
        },
    )
    .expect("the matching producer receipt retains the FSL result");

    assert!(run.producer_was_live(), "{:?}", run.producer_error());
    assert!(!run.has_qualified_measurements());
    let NativeRunResult::Clause(result) = run.fsl_result() else {
        panic!("the strict reader retains its typed clause variant");
    };
    assert_eq!(result.package_id(), Some(&package_id));
    assert_eq!(result.stage(), "evaluate");
    assert_eq!(result.category(), "violation");
    assert_eq!(result.truth(), Some(false));
    assert_eq!(result.basis(), "decisive-counterexample");
    assert!(result.has_witness());
}

#[test]
#[trace("TC-006", "FR-004-AC-12")]
fn live_reader_refuses_legacy_and_contradictory_command_error_shapes() {
    use filament_contract_codegen::{
        run_live_bound_coverage, LiveBoundCoverageError, LiveBoundCoverageLimits,
    };

    let (package, generated) = generate(&projection("coverage/strict-reader", &[], true));
    let valid = json!({
        "format": "native-run-result/2",
        "stage": "profile",
        "cause": "unsupported-selection",
        "code": "unknown_edition",
        "message": "profile command failed",
        "details": {"phase": "profile", "code": "unknown_edition", "path": "program.native"},
        "basis": "unavailable"
    });
    let limits = LiveBoundCoverageLimits {
        max_encoded_input_bytes: 4096,
        max_decoded_working_bytes: 64 * 1024,
    };

    let mut legacy = valid.clone();
    legacy["format"] = json!("native-run-result/1");
    let legacy = serde_json::to_vec(&legacy).unwrap();
    assert!(matches!(
        run_live_bound_coverage(&package, &generated, legacy.as_slice(), limits),
        Err(LiveBoundCoverageError::FslWire(_))
    ));

    let mut contradictory = valid.clone();
    contradictory["basis"] = json!("decisive-counterexample");
    let contradictory = serde_json::to_vec(&contradictory).unwrap();
    assert!(matches!(
        run_live_bound_coverage(&package, &generated, contradictory.as_slice(), limits),
        Err(LiveBoundCoverageError::FslWire(_))
    ));

    let mut missing_basis = valid.clone();
    missing_basis.as_object_mut().unwrap().remove("basis");
    let missing_basis = serde_json::to_vec(&missing_basis).unwrap();
    assert!(matches!(
        run_live_bound_coverage(&package, &generated, missing_basis.as_slice(), limits),
        Err(LiveBoundCoverageError::FslWire(_))
    ));

    let mut unknown_basis = valid;
    unknown_basis["basis"] = json!("unrecognized-basis");
    let unknown_basis = serde_json::to_vec(&unknown_basis).unwrap();
    assert!(matches!(
        run_live_bound_coverage(&package, &generated, unknown_basis.as_slice(), limits),
        Err(LiveBoundCoverageError::FslWire(_))
    ));
}

#[test]
#[trace("TC-006", "FR-004-AC-10", "FR-267-AC-4", "FR-267-AC-7")]
fn missing_campaign_receipt_retains_bound_v2_result_without_qualification() {
    use filament_contract_codegen::{
        run_live_bound_coverage, BoundOracleGeneration, LiveBoundCoverageError,
        LiveBoundCoverageLimits,
    };
    use fsl_replay::spine::{
        write_clause_run_result, ClauseDisposition, ClauseRunReport, NativeRunResult, RunBinding,
    };
    use fsl_replay::SettlementBasis;
    use fsl_replay::{OccurrenceKey, Origin, Role, WireGraph};

    let (package, clause, occurrence) =
        super::v2_integer_comparison_admission::admitted("self.balance >= pre(self.balance)");
    let graph = WireGraph::new(
        package
            .resolved_graph()
            .nodes
            .iter()
            .map(|node| &node.node_id),
    )
    .expect("the admitted package graph resolves its identities");
    let claim = OccurrenceKey::new(
        graph
            .key(&clause)
            .expect("the selected clause has a node key"),
        Origin::new(Role::new("claim"), occurrence.ordinal),
    );
    let package_id = filament_contract_model::ContractSourceV1 {
        name: package.name().to_owned().into(),
        lock: package.lock().clone(),
    };
    let wire = write_clause_run_result(&ClauseRunReport {
        binding: Some(Box::new(RunBinding {
            package_id: package_id.clone(),
            claim: Some(claim.clone()),
        })),
        disposition: ClauseDisposition::MissingName {
            name: "Absent".to_owned(),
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
    .expect("the bound /2 result is valid");
    let (consumer_package, generated) = generate(&projection("coverage/no-campaign", &[], true));
    assert!(matches!(generated, BoundOracleGeneration::NoExecutable(_)));

    let run = run_live_bound_coverage(
        &consumer_package,
        &generated,
        wire.as_slice(),
        LiveBoundCoverageLimits {
            max_encoded_input_bytes: 16 * 1024,
            max_decoded_working_bytes: 256 * 1024,
        },
    )
    .expect("the reader accepts the valid result and returns a structured campaign refusal");

    assert!(!run.producer_was_live());
    assert!(!run.has_qualified_measurements());
    assert!(run.analysis().is_none());
    assert!(matches!(
        run.producer_error(),
        Some(LiveBoundCoverageError::AbsentProducerReceipt {
            association: "campaign and generated artifacts",
            detail: "the executable population is empty",
        })
    ));
    assert!(run
        .producer_error()
        .expect("the absent producer receipt is diagnosed")
        .to_string()
        .contains("absent producer/artifact receipt"));
    let NativeRunResult::Clause(result) = run.fsl_result() else {
        panic!("the typed FSL outcome is retained after the campaign refusal");
    };
    assert_eq!(result.stage(), "select");
    assert_eq!(result.category(), "refusal");
    assert_eq!(result.code(), Some("missing_declaration"));
    assert_eq!(result.cause(), Some("missing-name"));
    assert_eq!(result.basis(), "unavailable");
    assert_eq!(result.truth(), None);
    assert_eq!(result.package_id(), Some(&package_id));
    assert_eq!(result.claim(), Some(&claim));
}

#[test]
#[trace("TC-006", "FR-004-AC-10", "FR-011-AC-18")]
fn live_v2_campaign_matches_the_admitted_package_and_selected_claim() {
    use filament_contract_codegen::{
        run_live_v2_numeric_coverage, LiveBoundCoverageError, LiveBoundCoverageLimits, Population,
        V2NumericPolicy, V2SelectedClaimKey,
    };
    use fsl_replay::spine::{
        write_clause_run_result, ClauseDisposition, ClauseRunReport, RunBinding,
    };
    use fsl_replay::SettlementBasis;
    use fsl_replay::{OccurrenceKey, Origin, Role, WireGraph};

    let make_wire = |package_id, claim| {
        write_clause_run_result(&ClauseRunReport {
            binding: Some(Box::new(RunBinding {
                package_id,
                claim: Some(claim),
            })),
            disposition: ClauseDisposition::MissingName {
                name: "Absent".to_owned(),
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
        .expect("strict native-run-result/2 writer")
    };

    let (package, clause, occurrence) =
        super::v2_integer_comparison_admission::admitted("self.balance >= pre(self.balance)");
    let graph = WireGraph::new(
        package
            .resolved_graph()
            .nodes
            .iter()
            .map(|node| &node.node_id),
    )
    .expect("the admitted checked graph resolves its own identities");
    let node = graph
        .key(&clause)
        .expect("selected clause has an FSL structural node key");
    let package_source = filament_contract_model::ContractSourceV1 {
        name: package.name().to_owned().into(),
        lock: package.lock().clone(),
    };
    let claim = OccurrenceKey::new(
        node.clone(),
        Origin::new(Role::new("claim"), occurrence.ordinal),
    );
    let wire = make_wire(package_source.clone(), claim.clone());

    let run = run_live_v2_numeric_coverage(
        &package,
        V2SelectedClaimKey {
            clause: &clause,
            claim_owner: &clause,
            occurrence: &occurrence,
        },
        Population::Broad,
        V2NumericPolicy {
            minimum_accepted_cases: 0,
            minimum_rejected_cases: 0,
            maximum_discarded_cases: 0,
        },
        wire.as_slice(),
        LiveBoundCoverageLimits {
            max_encoded_input_bytes: 16 * 1024,
            max_decoded_working_bytes: 256 * 1024,
        },
    )
    .expect("the driven /2 claim matches the admitted V2 campaign selection");

    assert!(run.producer_was_live(), "{:?}", run.producer_error());
    assert_eq!(run.identity().clause, clause);
    assert_eq!(run.identity().occurrence, occurrence);

    let (foreign_package, foreign_clause, _) =
        super::v2_integer_comparison_admission::admitted("self.balance > pre(self.balance)");
    assert_ne!(foreign_clause, clause);
    let foreign_graph = WireGraph::new(
        foreign_package
            .resolved_graph()
            .nodes
            .iter()
            .map(|node| &node.node_id),
    )
    .expect("foreign admitted graph resolves its own identities");
    let foreign_node = foreign_graph
        .key(&foreign_clause)
        .expect("foreign selected clause has an FSL structural node key");
    let selection = V2SelectedClaimKey {
        clause: &clause,
        claim_owner: &clause,
        occurrence: &occurrence,
    };
    let limits = LiveBoundCoverageLimits {
        max_encoded_input_bytes: 16 * 1024,
        max_decoded_working_bytes: 256 * 1024,
    };
    let policy = V2NumericPolicy {
        minimum_accepted_cases: 0,
        minimum_rejected_cases: 0,
        maximum_discarded_cases: 0,
    };

    // Change one locked package field only; the selected claim remains exact.
    let mut foreign_lock = package.lock().clone();
    foreign_lock.required_features.push("forged-feature".into());
    let foreign_source = filament_contract_model::ContractSourceV1 {
        name: package.name().to_owned().into(),
        lock: foreign_lock,
    };
    let foreign_package_wire = make_wire(foreign_source, claim.clone());
    assert!(matches!(
        run_live_v2_numeric_coverage(
            &package,
            selection,
            Population::Broad,
            policy,
            foreign_package_wire.as_slice(),
            limits,
        ),
        Err(LiveBoundCoverageError::V2IdentityMismatch(_))
    ));

    // Change the structural claim only; the admitted package remains exact.
    let foreign_claim = OccurrenceKey::new(
        foreign_node,
        Origin::new(Role::new("claim"), occurrence.ordinal),
    );
    let foreign_claim_wire = make_wire(package_source.clone(), foreign_claim);
    assert!(matches!(
        run_live_v2_numeric_coverage(
            &package,
            selection,
            Population::Broad,
            policy,
            foreign_claim_wire.as_slice(),
            limits,
        ),
        Err(LiveBoundCoverageError::V2IdentityMismatch(_))
    ));

    // Keep the admitted package, selected structural node, and claim role exact;
    // only the occurrence ordinal differs in this valid /2 identity.
    let wrong_ordinal = OccurrenceKey::new(
        node.clone(),
        Origin::new(
            Role::new("claim"),
            occurrence
                .ordinal
                .checked_add(1)
                .expect("test occurrence ordinal has room"),
        ),
    );
    let wrong_ordinal_wire = make_wire(package_source.clone(), wrong_ordinal);
    assert!(matches!(
        run_live_v2_numeric_coverage(
            &package,
            selection,
            Population::Broad,
            policy,
            wrong_ordinal_wire.as_slice(),
            limits,
        ),
        Err(LiveBoundCoverageError::V2IdentityMismatch(_))
    ));

    // Change the occurrence role only; package and structural claim remain exact.
    let wrong_role = OccurrenceKey::new(
        node,
        Origin::new(Role::new("expression"), occurrence.ordinal),
    );
    let wrong_role_wire = make_wire(package_source, wrong_role);
    assert!(matches!(
        run_live_v2_numeric_coverage(
            &package,
            selection,
            Population::Broad,
            policy,
            wrong_role_wire.as_slice(),
            limits,
        ),
        Err(LiveBoundCoverageError::FslWire(_))
    ));
}

#[test]
#[trace("TC-006", "FR-004-AC-14")]
fn live_runner_refuses_encoded_input_over_limit_before_decoding() {
    use std::io::Read as _;

    use filament_contract_codegen::{
        run_live_bound_coverage, LiveBoundCoverageError, LiveBoundCoverageLimits,
    };

    let (package, generated) = generate(&projection("coverage/input-limit", &expressions(), true));
    let result = run_live_bound_coverage(
        &package,
        &generated,
        std::io::repeat(0).take(32),
        LiveBoundCoverageLimits {
            max_encoded_input_bytes: 8,
            max_decoded_working_bytes: 1024,
        },
    );
    let Err(error) = result else {
        panic!("the runner must refuse before parsing an over-limit input");
    };

    assert!(matches!(
        error,
        LiveBoundCoverageError::EncodedInputLimit {
            actual: 9,
            limit: 8
        }
    ));
}

#[test]
#[trace("TC-006", "FR-004-AC-14")]
fn live_runner_refuses_decoded_input_over_limit_before_campaign() {
    use filament_contract_codegen::{
        run_live_bound_coverage, LiveBoundCoverageError, LiveBoundCoverageLimits,
    };
    use fsl_replay::spine::{write_clause_run_result, ClauseDisposition, ClauseRunReport};
    use fsl_replay::SettlementBasis;

    let (package, generated) =
        generate(&projection("coverage/decoded-limit", &expressions(), true));
    let wire = write_clause_run_result(&ClauseRunReport {
        binding: None,
        disposition: ClauseDisposition::MissingName {
            name: "Absent".to_owned(),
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
    .unwrap();

    let result = run_live_bound_coverage(
        &package,
        &generated,
        wire.as_slice(),
        LiveBoundCoverageLimits {
            max_encoded_input_bytes: 4096,
            max_decoded_working_bytes: 1,
        },
    );
    let Err(error) = result else {
        panic!("the strict FSL reader must refuse decoded work above the limit");
    };

    assert!(matches!(
        error,
        LiveBoundCoverageError::DecodedWorkingByteLimit {
            required: 2..,
            bound: 1
        }
    ));
}

#[trace("TC-006", "FR-004-AC-3", "FR-004-AC-7", "FR-004-AC-9")]
#[test]
fn complete_population_is_measured_but_never_run_qualified() {
    let (package, generated) = generate(&projection("coverage/first", &expressions(), true));
    let artifacts = inventory(&generated);
    let bytes = serde_json::to_vec(&export(&generated)).unwrap();
    let report = analyze(&package, &generated, &artifacts, Some(&bytes));
    assert_eq!(report["state"], "complete");
    assert_eq!(report["source_root"], "/fixture");
    assert_eq!(report["informational"].as_array().unwrap().len(), 1);
    assert_eq!(report["clauses"].as_array().unwrap().len(), 7);
    for (clause, expected) in report["clauses"]
        .as_array()
        .unwrap()
        .iter()
        .zip([1, 0, 2, 1, 2, 1, 2])
    {
        assert_eq!(clause["classification"], "exercised");
        assert_eq!(clause["expected_consequents"], expected);
        assert_eq!(
            clause["consequents"].as_array().unwrap().len(),
            expected as usize
        );
    }
    let repeated = analyze(&package, &generated, &artifacts, Some(&bytes));
    assert_eq!(report, repeated);
    let mut reversed = artifacts;
    reversed.reverse();
    assert_eq!(
        report,
        analyze(&package, &generated, &reversed, Some(&bytes))
    );
}

#[trace("TC-006", "FR-004-AC-4", "FR-004-AC-5", "FR-004-AC-7")]
#[test]
fn inexact_artifact_inventory_fails_without_classifications() {
    let value = projection("coverage/first", &expressions(), true);
    let (package, generated) = generate(&value);
    let original = inventory(&generated);
    let bytes = serde_json::to_vec(&export(&generated)).unwrap();
    assert_eq!(
        analyze(&package, &generated, &original, Some(&bytes))["state"],
        "complete"
    );
    let mut cases = vec![Vec::new(), original[1..].to_vec()];
    let mut duplicate = original.clone();
    duplicate.push(original[0].clone());
    cases.push(duplicate);
    let mut source = original.clone();
    source
        .iter_mut()
        .find(|(path, _)| path.starts_with("src/generated/"))
        .unwrap()
        .1
        .push(b' ');
    cases.push(source);
    for role in ["clause", "oracle_evaluation", "implication_consequent"] {
        let mut changed = original.clone();
        let (_, bytes) = changed
            .iter_mut()
            .find(|(path, _)| path.starts_with("source-maps/"))
            .unwrap();
        let mut map: Vec<Value> = serde_json::from_slice(bytes).unwrap();
        map.retain(|r| r["role"] != role);
        *bytes = serde_json::to_vec(&map).unwrap();
        cases.push(changed);
    }
    for artifacts in cases {
        let report = analyze(&package, &generated, &artifacts, Some(&bytes));
        assert_eq!(report["state"], "invalid_input");
        assert!(report["clauses"].as_array().unwrap().is_empty());
    }
}

#[trace("TC-006", "FR-004-AC-5", "FR-004-AC-9")]
#[test]
fn missing_observations_are_not_zero_and_foreign_generated_files_refuse() {
    let (package, generated) = generate(&projection("coverage/missing", &expressions(), true));
    let artifacts = inventory(&generated);
    let report = analyze(&package, &generated, &artifacts, None);
    assert_eq!(report["state"], "incomplete");
    assert_eq!(report["clauses"].as_array().unwrap().len(), 7);
    assert!(report["clauses"]
        .as_array()
        .unwrap()
        .iter()
        .all(|c| c["classification"].is_null()));
    let mut coverage = export(&generated);
    coverage["data"][0]["files"][0]["segments"] = json!([]);
    let report = analyze(
        &package,
        &generated,
        &artifacts,
        Some(&serde_json::to_vec(&coverage).unwrap()),
    );
    assert_eq!(report["state"], "incomplete");
    assert!(report["clauses"][0]["classification"].is_null());
    assert_eq!(report["clauses"][1]["classification"], "exercised");
    let mut coverage = export(&generated);
    coverage["data"][0]["files"]
        .as_array_mut()
        .unwrap()
        .push(json!({"filename":"/fixture/src/generated/foreign.rs","segments":[]}));
    let report = analyze(
        &package,
        &generated,
        &artifacts,
        Some(&serde_json::to_vec(&coverage).unwrap()),
    );
    assert_eq!(report["state"], "invalid_input");
    assert!(report["clauses"].as_array().unwrap().is_empty());
}

#[trace("TC-006", "FR-004-AC-9")]
#[test]
fn informational_only_is_no_executable_not_invalid_or_exercised() {
    for info in [false, true] {
        let mut value = projection("coverage/info", &[], info);
        if !info {
            value["package"]["requirements"] = json!([]);
        }
        let (package, generated) = generate(&value);
        let report = analyze(&package, &generated, &[], None);
        assert_eq!(report["state"], "no_executable");
        assert_eq!(
            report["informational"].as_array().unwrap().len(),
            usize::from(info)
        );
        assert!(report["clauses"].as_array().unwrap().is_empty());
    }
}

#[trace("TC-006", "FR-004-AC-4", "FR-004-AC-5")]
#[test]
fn normalized_mapping_root_is_retained_and_bounded() {
    let (package, generated) = generate(&projection("coverage/root", &expressions(), false));
    let artifacts = inventory(&generated);
    let borrowed: Vec<_> = artifacts
        .iter()
        .map(|(path, bytes)| ArtifactBytes { path, bytes })
        .collect();
    let coverage = serde_json::to_vec(&export(&generated)).unwrap();
    for (root, state, normalized) in [
        ("/fixture//./".to_owned(), "complete", json!("/fixture")),
        ("relative".to_owned(), "invalid_input", Value::Null),
        ("".to_owned(), "invalid_input", Value::Null),
        ("/".to_owned(), "invalid_input", Value::Null),
        (
            "/fixture/../foreign".to_owned(),
            "invalid_input",
            Value::Null,
        ),
        (format!("/{}", "x".repeat(4096)), "unsupported", Value::Null),
    ] {
        let result = analyze_bound_coverage(
            &package,
            &generated,
            BoundCoverageInputs {
                source_root: &root,
                artifacts: &borrowed,
                llvm_export: Some(&coverage),
            },
        );
        let result: Value = serde_json::from_slice(&result.to_json_bytes().unwrap()).unwrap();
        validate_schema(&result);
        assert_eq!(result["state"], state);
        assert_eq!(result["source_root"], normalized);
        if state != "complete" {
            assert!(result["clauses"].as_array().unwrap().is_empty());
        }
    }
}

#[trace("TC-006", "FR-004-AC-3", "FR-004-AC-5")]
#[test]
fn aggregate_consequent_cannot_outcount_its_loop_free_oracle() {
    let (package, generated) = generate(&projection("coverage/counts", &expressions(), false));
    let artifacts = inventory(&generated);
    let mut coverage = export(&generated);
    assert_eq!(
        analyze(
            &package,
            &generated,
            &artifacts,
            Some(&serde_json::to_vec(&coverage).unwrap())
        )["state"],
        "complete"
    );
    let BoundOracleGeneration::Generated(g) = &generated else {
        unreachable!()
    };
    let map: Vec<filament_contract_codegen::SourceRegion> =
        serde_json::from_str(&g.clauses()[0].bundle().source_map.contents).unwrap();
    let probe = map[2].probe.unwrap();
    let segment = coverage["data"][0]["files"][0]["segments"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|s| s[0] == probe.line && s[1] == probe.start_column)
        .unwrap();
    assert_eq!(segment[2], 1);
    segment[2] = json!(2);
    let report = analyze(
        &package,
        &generated,
        &artifacts,
        Some(&serde_json::to_vec(&coverage).unwrap()),
    );
    assert_eq!(report["state"], "incomplete");
    assert!(report["clauses"][0]["classification"].is_null());
    assert_eq!(report["clauses"][0]["evaluation_count"], 1);
    assert_eq!(report["clauses"][0]["consequents"][0]["count"], 2);
    assert_eq!(
        report["clauses"][0]["diagnostics"][0]["code"],
        "inconsistent_observation"
    );
    assert_eq!(report["clauses"][1]["classification"], "exercised");
}
