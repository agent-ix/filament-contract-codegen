//! Source-backed scalar SMT provider integration fixtures for FR-058.

use filament_contract_codegen as cg;
use filament_exact::Cancel;
use filament_semantic_value::checking::{CheckMode, CheckingLimits};
use fsl_analyze::analyze::{
    AnalyzeLimits, BackendTool, DeadlineSupply, DispositionKind, Engine, Engines, Settlement,
    analyze_items,
};
use fsl_analyze::value_check::ValueRequest;
use fsl_foundation::budget::{OutputAdmission, OutputAdmissionLimits};
use fsl_foundation::{BackendId, RequestIndex, SourceIdentity};
use fsl_package::CheckedPackage;
use fsl_replay::value_check::ValueTarget;
use fsl_route::{
    BackendDescriptor, Candidate, ManifestMembers, ProviderOrigin, descriptor_from_manifest,
    routing::Disposition,
};
use ix_trace_rs::trace;

fn checked_division_source(
    package: &str,
    body: &str,
) -> (
    CheckedPackage,
    filament_semantic_value::provenance::OccurrenceKey,
) {
    let text = format!(
        "language \"ix:native\" edition \"1-draft\";\n\
         profile v = \"filament.value.complete/v1\";\n\
         function quotient using v(a: Integer, b: Integer): Integer pure {{ {body} }}\n"
    );
    let parsed = fsl_cst::parse(
        &fsl_cst::ParserContext::new(),
        SourceIdentity::new("qsl-3125", package),
        "division.native",
        text.as_bytes(),
        fsl_cst::Limits::default(),
    )
    .expect("the source checked division package parses");
    let unit = fsl_forms::build_unit(&parsed).expect("the division unit builds");
    let mut declarations = fsl_semantics::check::PackageDeclarations::assemble(
        parsed.source().reference().clone(),
        package.to_owned(),
        unit,
        fsl_semantics::model::intake::SelectedModels::default(),
        Vec::new(),
    )
    .expect("the division package declarations assemble");
    declarations.integer_division = Some(
        fsl_semantics::value::admit_integer_division(
            &[fsl_semantics::value::DefinitionRole::IntegerDivisionEuclidean.reference()],
            None,
        )
        .expect("the Euclidean integer division law is admitted"),
    );
    let graph = declarations
        .check(
            CheckMode::Kernel,
            CheckingLimits::default(),
            &fsl_eval::value::S6aRewardEvaluator,
        )
        .expect("the FSL source is checked into a package");
    let package = CheckedPackage::link(graph);
    let (occurrence, _) = package
        .graph()
        .requirements()
        .iter()
        .find(|(_, record)| {
            record.requirements().kind() == fsl_semantics::check::Capability::ValueValidity
                && record.owner() == Some("quotient")
                && matches!(
                    record.requirements().extent(),
                    fsl_semantics::family::requirements::ClaimExtent::Unbounded(domains)
                        if domains.iter().count() == 2
                            && domains.iter().all(|(_, kind)| {
                                kind == fsl_replay::DomainKind::Integer
                            })
                )
        })
        .expect("the quotient DIV-14 value requirement has unbounded parameters");
    let occurrence = occurrence.clone();
    (package, occurrence)
}

fn selected_target<'a>(
    package: &'a CheckedPackage,
    occurrence: &filament_semantic_value::provenance::OccurrenceKey,
) -> ValueTarget<'a> {
    ValueTarget::select(package, "quotient", occurrence)
        .expect("the exact source occurrence selects its value target")
}

fn analyze_output_admission() -> OutputAdmission {
    let limits = AnalyzeLimits::published(DeadlineSupply::Unbounded);
    OutputAdmission::new(OutputAdmissionLimits {
        work_units: limits.accounting.work_units,
        output_bytes: limits.emit.output_bytes,
    })
}

const SCALAR_BACKEND: &str = "qsl3125-scalar-smt";

fn scalar_provider_descriptor() -> BackendDescriptor {
    descriptor_from_manifest(
        Candidate::new(BackendId::new(SCALAR_BACKEND)),
        ProviderOrigin::Linked,
        [(Some("value-validity"), Some("unbounded"))],
        ManifestMembers {
            domains: Some(&["integer"]),
            fairness_kinds: None,
            evidence_kinds: None,
            memory_models: None,
            reductions: None,
        },
    )
    .expect("the scalar SMT descriptor is valid")
}

fn negotiate_scalar_disposition(
    package: &CheckedPackage,
    occurrence: &filament_semantic_value::provenance::OccurrenceKey,
) -> Disposition {
    let requirement = package
        .graph()
        .requirements()
        .get(occurrence)
        .expect("the checked package retains the selected division requirement");
    let fsl_semantics::family::requirements::ClaimExtent::Unbounded(unbounded) =
        requirement.requirements().extent()
    else {
        panic!("the selected division requirement has unbounded parameters");
    };
    let request = cg::RequestItem {
        kind: cg::RequestedKind::Known(cg::CapabilityKind::ValueValidity),
        extent: Some(cg::ExtentClassification {
            extent: cg::Mode::Unbounded,
            finite_bound_available: false,
            domains: unbounded
                .iter()
                .map(|(domain, kind)| cg::ExtentDomain {
                    domain: domain.clone(),
                    kind,
                })
                .collect(),
            bounds: Vec::new(),
        }),
        named_backend: None,
        candidates: cg::Candidates::Set(vec![cg::Candidate {
            identity: SCALAR_BACKEND.to_owned(),
        }]),
        kani_form: None,
        requirements: cg::ItemRequirements::default(),
    };
    let descriptor = cg::BackendDescriptor {
        identity: SCALAR_BACKEND.to_owned(),
        advertised: vec![(cg::CapabilityKind::ValueValidity, cg::Mode::Unbounded)],
        origin: cg::ProviderOrigin::Linked,
        domains: Some(std::collections::BTreeSet::from([
            fsl_replay::DomainKind::Integer,
        ])),
        bounds: None,
        profile: Default::default(),
    };
    match cg::negotiate_item(&[descriptor], &request)
        .expect("the exact source-backed request is negotiated")
    {
        cg::Disposition::Supported { backend } => {
            Disposition::Supported(Candidate::new(BackendId::new(backend)))
        }
        other => panic!("the registered scalar provider must negotiate the DIV-14 item: {other:?}"),
    }
}

#[trace("FR-058-AC-1")]
#[test]
fn div14_holding_and_mutated_divisor_are_source_checked_targets() {
    let (holding_package, holding_claim) =
        checked_division_source("qsl-3125-div14-holds", "if b != 0 then a div b else 0");
    let holding = selected_target(&holding_package, &holding_claim);
    assert_eq!(holding.claim(), &holding_claim);
    assert!(matches!(
        negotiate_scalar_disposition(&holding_package, &holding_claim),
        Disposition::Supported(_)
    ));

    let (mutated_package, mutated_claim) =
        checked_division_source("qsl-3125-div14-mutated", "if b == 0 then a div b else 0");
    let mutated = selected_target(&mutated_package, &mutated_claim);
    assert_eq!(mutated.claim(), &mutated_claim);
    assert!(matches!(
        negotiate_scalar_disposition(&mutated_package, &mutated_claim),
        Disposition::Supported(_)
    ));
    assert_ne!(holding.claim(), mutated.claim());
}

#[trace("FR-058-AC-2")]
#[test]
fn div14_without_a_registered_scalar_provider_stays_unsupported() {
    let (package, occurrence) = checked_division_source(
        "qsl-3125-div14-no-provider",
        "if b != 0 then a div b else 0",
    );
    let target = selected_target(&package, &occurrence);
    let disposition = cg::negotiate_item(
        &[],
        &cg::RequestItem {
            kind: cg::RequestedKind::Known(cg::CapabilityKind::ValueValidity),
            extent: Some(cg::ExtentClassification {
                extent: cg::Mode::Unbounded,
                finite_bound_available: false,
                domains: Vec::new(),
                bounds: Vec::new(),
            }),
            named_backend: None,
            candidates: cg::Candidates::Set(Vec::new()),
            kani_form: None,
            requirements: cg::ItemRequirements::default(),
        },
    )
    .expect("Codegen negotiates the request with no registered SMT provider");
    let fsl_disposition = match disposition {
        cg::Disposition::Unsupported { .. } => Disposition::Unsupported,
        other => panic!("no scalar provider must remain unsupported: {other:?}"),
    };
    let item = fsl_analyze::analyze::value_item(
        RequestIndex::new(0),
        &package,
        &occurrence,
        Ok(ValueRequest {
            target,
            max_cases: None,
            reported: None,
        }),
    )
    .disposed(fsl_disposition, None);
    let mut output_admission = analyze_output_admission();
    let records = analyze_items(
        &Engines::default(),
        vec![item],
        &Cancel::new(),
        fsl_replay::CertificationPolicy::AdmitAny,
        &mut output_admission,
    )
    .expect("unsupported provider accounting is admitted");
    let Settlement::Disposed(disposed) = &records[0].settlement else {
        panic!("missing scalar provider must not invent a solver result");
    };
    assert_eq!(disposed.kind, DispositionKind::Unsupported);
    assert!(records[0].terminal().is_none());
}

fn run_with_real_cvc5(body: &str, package_name: &str) -> fsl_analyze::analyze::AnalyzeRecord {
    use std::{ffi::OsString, num::NonZeroUsize, path::PathBuf, time::Duration};

    let executable = std::env::var_os("CVC5_BIN")
        .map(PathBuf::from)
        .expect("real scalar SMT qualification requires CVC5_BIN");
    assert!(
        executable.is_absolute(),
        "CVC5_BIN must be an absolute path"
    );
    let (package, occurrence) = checked_division_source(package_name, body);
    let target = selected_target(&package, &occurrence);
    let disposition = negotiate_scalar_disposition(&package, &occurrence);
    let item = fsl_analyze::analyze::value_item(
        RequestIndex::new(0),
        &package,
        &occurrence,
        Ok(ValueRequest {
            target,
            max_cases: None,
            reported: None,
        }),
    )
    .disposed(disposition, None);
    let provider = cg::smt::scalar::ScalarSmtProvider::new(
        cg::smt::scalar::ScalarSmtSolverSelection {
            executable,
            arguments: ["--lang=smt2", "--produce-models", "--dump-models"]
                .into_iter()
                .map(OsString::from)
                .collect(),
        },
        None,
        cg::smt::ProcessLimits {
            input_bytes: NonZeroUsize::new(1 << 20).expect("input bound is positive"),
            wall_clock: Duration::from_secs(30),
            output_bytes: NonZeroUsize::new(1 << 20).expect("output bound is positive"),
            memory_bytes: None,
        },
        fsl_replay::SmtEncodingLimits::default(),
    );
    let engine = Engine::external(
        scalar_provider_descriptor(),
        BackendTool::new("qsl3125", "real-cvc5-scalar")
            .expect("the linked provider tool identity is valid"),
        Box::new(provider),
    )
    .expect("the FSL engine registers the linked scalar provider");
    let mut engines = Engines::default();
    engines
        .with(engine)
        .expect("the scalar provider backend identity is unique");
    let mut output_admission = analyze_output_admission();
    analyze_items(
        &engines,
        vec![item],
        &Cancel::new(),
        fsl_replay::CertificationPolicy::AdmitAny,
        &mut output_admission,
    )
    .expect("the provider result settles through FSL")
    .remove(0)
}

#[trace("FR-058-AC-1")]
#[ignore = "requires the real cvc5 binary through CVC5_BIN on Titan"]
#[test]
fn real_cvc5_div14_holding_and_mutated_divisor_settle_through_fsl_replay() {
    let holding = run_with_real_cvc5(
        "if b != 0 then a div b else 0",
        "qsl-3125-div14-real-holding",
    );
    assert!(matches!(
        holding.terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Proved { .. })
    ));

    let mutated = run_with_real_cvc5(
        "if b == 0 then a div b else 0",
        "qsl-3125-div14-real-mutated",
    );
    assert!(matches!(
        mutated.terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Refuted)
    ));
}
