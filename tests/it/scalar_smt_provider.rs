//! Source-backed scalar SMT provider integration fixtures for FR-058.

use filament_contract_codegen as cg;
use filament_exact::Cancel;
use filament_semantic_value::checking::{CheckMode, CheckingLimits};
use fsl_analyze::analyze::{
    AnalyzeLimits, DeadlineSupply, DispositionKind, Engines, Settlement, analyze_items,
};
use fsl_analyze::value_check::ValueRequest;
use fsl_foundation::budget::{OutputAdmission, OutputAdmissionLimits};
use fsl_foundation::{RequestIndex, SourceIdentity};
use fsl_package::CheckedPackage;
use fsl_replay::value_check::ValueTarget;
use fsl_route::routing::Disposition;
use ix_trace_rs::trace;

fn checked_division_source(
    package: &str,
    body: &str,
) -> (
    CheckedPackage,
    fsl_semantic_value::provenance::OccurrenceKey,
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
            CheckMode::Linked,
            CheckingLimits::default(),
            &fsl_eval::value::S6aRewardEvaluator,
        )
        .expect("the FSL source is checked into a package");
    let package = CheckedPackage::link(graph);
    let division = package
        .graph()
        .requirements()
        .iter()
        .find(|item| item.unbounded().len() == 2)
        .expect("the source's division target has two unbounded Integer parameters");
    (package, division.occurrence().clone())
}

fn selected_target<'a>(
    package: &'a CheckedPackage,
    occurrence: &fsl_semantic_value::provenance::OccurrenceKey,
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

#[trace("FR-058-AC-1")]
#[test]
fn div14_holding_and_mutated_divisor_are_source_checked_targets() {
    let (holding_package, holding_claim) =
        checked_division_source("qsl-3125-div14-holds", "if b != 0 then a div b else 0");
    let holding = selected_target(&holding_package, &holding_claim);
    assert_eq!(holding.claim(), &holding_claim);

    let (mutated_package, mutated_claim) =
        checked_division_source("qsl-3125-div14-mutated", "if b == 0 then a div b else 0");
    let mutated = selected_target(&mutated_package, &mutated_claim);
    assert_eq!(mutated.claim(), &mutated_claim);
    assert_ne!(holding.claim(), mutated.claim());
}

#[trace("FR-058-AC-1")]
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
