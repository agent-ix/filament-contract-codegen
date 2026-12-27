// SPDX-License-Identifier: AGPL-3.0-or-later
//! Source-backed scalar SMT provider integration fixtures for FR-058.

use filament_contract_codegen as cg;
use filament_exact::{Bounds, Cancel, StorageBudget, StorageClass};
use filament_semantic_value::checking::{CheckMode, CheckingLimits};
use fsl_analyze::analyze::{
    analyze_items, AnalysisSettlement, BackendTool, DispositionKind, Engine, Engines,
};
use fsl_analyze::value_check::{NativeValueTarget, ValueRequest};
use fsl_eval::context::{EvalContext, StorageSettings};
use fsl_foundation::budget::{OutputAdmission, OutputAdmissionLimits};
use fsl_foundation::{BackendId, RequestIndex, SourceIdentity};
use fsl_package::CheckedPackage;
use fsl_replay::value_check::ValueTarget;
use fsl_route::{
    descriptor_from_manifest, routing::RouteDisposition, BackendDescriptor, Candidate,
    ManifestMembers, ProviderOrigin,
};
use ix_trace_rs::trace;
use std::{
    ffi::OsString,
    num::NonZeroU64,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

use super::smt_runtime_corpus::{BoundedDomain, Member, NativeObservation, Observation};

// Each checked invocation includes two separately scoped version probes.
const FIXTURE_WALL_CLOCK: Duration = Duration::from_secs(15);

fn negotiate_item(
    manifest: &[cg::NegotiationDescriptor],
    item: &cg::RequestItem,
) -> Result<cg::SettlementDisposition, Box<cg::EnvelopeRefusal>> {
    let mut context = cg::kani::generate::context::GenerationContext::new(
        filament_exact::Bounds::new(
            filament_codegen_kani_gen::kani::abi::SCALAR_HARNESS_LIMITS,
            Cancel::new(),
        ),
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 65_536),
    );
    cg::negotiate_item(&mut context, manifest, item)
}

fn scalar_provider_owners(cancel: &Cancel) -> (Arc<Bounds>, Arc<StorageBudget>) {
    (
        Arc::new(Bounds::new(
            filament_codegen_kani_gen::kani::abi::SCALAR_HARNESS_LIMITS,
            cancel.clone(),
        )),
        Arc::new(StorageBudget::new(StorageClass::Builder, 256 * 1024 * 1024)),
    )
}

fn evaluation_context(bounds: &Bounds) -> EvalContext<'_> {
    EvalContext::route_root(
        bounds,
        filament_eval::StorageLimits::default(),
        StorageSettings {
            builder: fsl_foundation::eval_storage::BUILDER_BYTES_SETTING,
            pending: fsl_foundation::eval_storage::SESSION_BYTES_SETTING,
        },
    )
}

fn analyze_scalar_items(
    engines: &Engines,
    items: Vec<fsl_analyze::analyze::AnalyzeItem<'_>>,
    cancel: &Cancel,
    certification: fsl_replay::CertificationPolicy,
    output: &mut OutputAdmission,
) -> Result<Vec<fsl_analyze::analyze::AnalyzeRecord>, fsl_analyze::analyze::AnalyzeRefusal> {
    let (bounds, _) = scalar_provider_owners(cancel);
    let evaluation = evaluation_context(&bounds);
    analyze_items(engines, items, cancel, &evaluation, certification, output)
}

fn checked_division_source(
    package: &str,
    body: &str,
) -> (
    CheckedPackage,
    filament_semantic_value::provenance::OccurrenceKey,
) {
    let package = checked_source(
        package,
        &format!("function quotient using v(a: Integer, b: Integer): Integer pure {{ {body} }}\n"),
    );
    let occurrence = division_claim(&package, "quotient");
    (package, occurrence)
}

fn checked_source(package: &str, declarations_source: &str) -> CheckedPackage {
    let text = format!(
        "language \"ix:native\" edition \"1-draft\";\n\
         profile v = \"filament.value.complete/v1\";\n\
         {declarations_source}"
    );
    let parsed = fsl_cst::parse(
        &fsl_cst::ParserContext::new(),
        SourceIdentity::new("qsl-3125", package),
        "division.native",
        text.as_bytes(),
        fsl_cst::SyntaxLimits::default(),
    )
    .expect("the source checked division package parses");
    assert!(parsed.is_admissible(), "{:?}\n{text}", parsed.diagnostics());
    let unit = fsl_forms::build_unit(&parsed).expect("the division unit builds");
    let (bounds, storage) = scalar_provider_owners(&Cancel::new());
    let mut declarations = fsl_semantics::check::PackageDeclarations::assemble(
        parsed.source().reference().clone(),
        package.to_owned(),
        unit,
        fsl_semantics::model::intake::SelectedModels::default(),
        Vec::new(),
        &bounds,
        &storage,
    )
    .expect("the division package declarations assemble");
    declarations.integer_division = Some(
        fsl_semantics::check::admit_integer_division(
            &[fsl_semantics::value::DefinitionRole::IntegerDivisionEuclidean.reference()],
            None,
        )
        .expect("the Euclidean integer division law is admitted"),
    );
    let graph = declarations
        .check(
            // Leave definedness to native replay, as in FSL's DIV-14 fixture.
            CheckMode::Kernel,
            CheckingLimits::default(),
            &fsl_eval::value::S6aRewardEvaluator,
        )
        .expect("the FSL source is checked into a package");
    CheckedPackage::link(graph)
}

fn division_claim(
    package: &CheckedPackage,
    owner: &str,
) -> filament_semantic_value::provenance::OccurrenceKey {
    let (occurrence, _) = package
        .checker_record()
        .requirements()
        .iter()
        .find(|(_, record)| {
            record.requirements().kind()
                == filament_checked::model::capability::Capability::ValueValidity
                && record.owner() == Some(owner)
                && matches!(
                    record.requirements().extent(),
                    fsl_semantics::family::requirements::ClaimExtent::Unbounded(domains)
                        if domains.iter().count() == 2
                            && domains.iter().all(|(_, kind)| {
                                kind == fsl_replay::DomainKind::Integer
                            })
                )
        })
        .expect("the named DIV-14 value requirement has two unbounded Integer parameters");
    occurrence.clone()
}

fn value_claim(
    package: &CheckedPackage,
    owner: &str,
) -> filament_semantic_value::provenance::OccurrenceKey {
    let (occurrence, _) = package
        .checker_record()
        .requirements()
        .iter()
        .find(|(_, record)| {
            record.requirements().kind()
                == filament_checked::model::capability::Capability::ValueValidity
                && record.owner() == Some(owner)
        })
        .expect("the named source function has a value-validity claim");
    occurrence.clone()
}

/// Select only a claim that the public encoder identifies as an IntegerDivision
/// and then refuses while validating an unsupported enclosing/operand form.
/// Other operator claims (for example `n - 1`) fail earlier with the distinct
/// `selected occurrence is not integer div/rem/mod` refusal and cannot match.
fn scalar_division_claim_for_out_of_fragment(
    package: &CheckedPackage,
    owner: &str,
) -> filament_semantic_value::provenance::OccurrenceKey {
    let (bounds, storage) = scalar_provider_owners(&Cancel::new());
    let evaluation = evaluation_context(&bounds);
    let mut refusals = Vec::new();
    package
        .checker_record()
        .requirements()
        .iter()
        .find_map(|(occurrence, record)| {
            if record.requirements().kind()
                != filament_checked::model::capability::Capability::ValueValidity
                || record.owner() != Some(owner)
            {
                return None;
            }
            let target = match ValueTarget::select(package, owner, occurrence, &bounds, &storage) {
                Ok(target) => target,
                Err(refusal) => {
                    refusals.push(format!("selection: {refusal:?}"));
                    return None;
                }
            };
            let mut admission = analyze_output_admission();
            let encoded = fsl_replay::encode_scalar_smt_query(
                &target,
                &fsl_replay::SmtEncodingLimits::default(),
                &mut admission,
                &evaluation,
            );
            if let Err(refusal) = &encoded {
                refusals.push(format!("encoding: {refusal:?}"));
            }
            matches!(
                encoded,
                Err(fsl_replay::ScalarSmtEncodingRefusal::Unsupported(
                    fsl_replay::SmtEncodingRefusal::Refused(fsl_replay::Refusal::OutOfFragment {
                        form: "expression outside total linear scalar fragment",
                        ..
                    })
                ))
            )
            .then(|| occurrence.clone())
        })
        .unwrap_or_else(|| {
            panic!("{owner} has no out-of-fragment division occurrence: {refusals:?}")
        })
}

fn selected_target<'a>(
    package: &'a CheckedPackage,
    owner: &str,
    occurrence: &filament_semantic_value::provenance::OccurrenceKey,
) -> ValueTarget<'a> {
    let (bounds, storage) = scalar_provider_owners(&Cancel::new());
    ValueTarget::select(package, owner, occurrence, &bounds, &storage)
        .expect("the exact source occurrence selects its value target")
}

fn empty_model_packages() -> &'static fsl_model_intake::ModelPackageInput {
    static PACKAGES: OnceLock<fsl_model_intake::ModelPackageInput> = OnceLock::new();
    PACKAGES.get_or_init(fsl_model_intake::ModelPackageInput::default)
}

fn scalar_provider_item<'a>(
    index: RequestIndex,
    package: &'a CheckedPackage,
    claim: &filament_semantic_value::provenance::OccurrenceKey,
    target: ValueTarget<'a>,
) -> fsl_analyze::analyze::AnalyzeItem<'a> {
    scalar_provider_item_with_descriptor(
        index,
        package,
        claim,
        target,
        &scalar_provider_descriptor(),
    )
}

fn scalar_provider_item_with_descriptor<'a>(
    index: RequestIndex,
    package: &'a CheckedPackage,
    claim: &filament_semantic_value::provenance::OccurrenceKey,
    target: ValueTarget<'a>,
    descriptor: &BackendDescriptor,
) -> fsl_analyze::analyze::AnalyzeItem<'a> {
    let canonical_claim = package
        .checker_record()
        .requirements()
        .iter()
        .find_map(|(canonical, _)| (canonical == claim).then_some(canonical))
        .expect("the provider item claim is a canonical package occurrence");
    scalar_provider_item_for_claim(index, package, canonical_claim, target, descriptor)
}

fn scalar_provider_item_for_claim<'a>(
    index: RequestIndex,
    package: &'a CheckedPackage,
    canonical_claim: &'a filament_semantic_value::provenance::OccurrenceKey,
    target: ValueTarget<'a>,
    descriptor: &BackendDescriptor,
) -> fsl_analyze::analyze::AnalyzeItem<'a> {
    let routed = scalar_routed_item(index, package, canonical_claim, descriptor);
    scalar_provider_item_from_route(index, package, canonical_claim, target, descriptor, routed)
}

fn scalar_routed_item(
    index: RequestIndex,
    package: &CheckedPackage,
    claim: &filament_semantic_value::provenance::OccurrenceKey,
    descriptor: &BackendDescriptor,
) -> Option<fsl_route::request::RequirementItem> {
    let (bounds, storage) = scalar_provider_owners(&Cancel::new());
    fsl_analyze::provider::routed_item(
        package,
        [descriptor],
        index,
        claim,
        Some(descriptor.id()),
        &bounds,
        &storage,
    )
    .expect("the fixture routes within bounds")
}

fn scalar_provider_item_from_route<'a>(
    index: RequestIndex,
    package: &'a CheckedPackage,
    claim: &'a filament_semantic_value::provenance::OccurrenceKey,
    target: ValueTarget<'a>,
    descriptor: &BackendDescriptor,
    routed: Option<fsl_route::request::RequirementItem>,
) -> fsl_analyze::analyze::AnalyzeItem<'a> {
    fsl_analyze::provider::provider_item(
        index,
        descriptor.id(),
        fsl_analyze::provider::ProviderItemInput {
            package,
            packages: empty_model_packages(),
            claim,
            routed,
            emit: fsl_package::EmitLimits::new(u64::MAX),
            read: fsl_package::V2ReadLimits::bounded(0),
            selection: Ok(target),
            value: VALUE_LIMITS,
        },
    )
    .at_claim(package, fsl_route::request::ItemKind::Formula, claim)
}

fn negotiated_bounded_smt_item<'a>(
    index: RequestIndex,
    package: &'a CheckedPackage,
    claim: &'a filament_semantic_value::provenance::OccurrenceKey,
    target: ValueTarget<'a>,
    descriptor: &BackendDescriptor,
) -> fsl_analyze::analyze::AnalyzeItem<'a> {
    let routed =
        scalar_routed_item(index, package, claim, descriptor).expect("a checked value requirement");
    assert_eq!(
        routed.kind(),
        filament_checked::model::capability::Capability::ValueValidity
    );
    assert_eq!(
        routed.extent(),
        fsl_route::request::ExtentClassification::Bounded
    );
    assert!(routed.unbounded().is_empty());
    assert!(routed.proof_bounds().is_empty());
    let fsl_route::CandidateOutcome::Candidates(candidates) = routed.candidates() else {
        panic!("the checked item recognizes the linked SMT backend");
    };
    let request = cg::RequestItem {
        kind: cg::RequestedKind::Known(cg::CapabilityKind::ValueValidity),
        extent: Some(cg::ExtentClassification {
            extent: cg::Mode::Bounded,
            finite_bound_available: false,
            domains: Vec::new(),
            bounds: Vec::new(),
        }),
        named_backend: Some(descriptor.id().as_str().to_owned()),
        candidates: cg::Candidates::Set(candidates.candidates().to_vec()),
        kani_input: None,
        requirements: cg::ItemRequirements::default(),
    };
    let disposition = negotiate_item(&[descriptor.clone().into()], &request)
        .expect("public Codegen negotiation returns a disposition");
    let disposition = match disposition {
        cg::SettlementDisposition::Supported { backend } => {
            RouteDisposition::Supported(Candidate::new(BackendId::new(backend)))
        }
        cg::SettlementDisposition::RequiresBound { .. } => RouteDisposition::RequiresBound,
        cg::SettlementDisposition::Unsupported { .. } => RouteDisposition::Unsupported,
        cg::SettlementDisposition::InvalidRequest { .. } => RouteDisposition::InvalidRequest,
    };
    scalar_provider_item_from_route(index, package, claim, target, descriptor, Some(routed))
        .disposed(disposition, None)
}

fn analyze_output_admission() -> OutputAdmission {
    OutputAdmission::new(OutputAdmissionLimits {
        projected_nodes: 1_000_000,
    })
}

const SCALAR_BACKEND: &str = "qsl3125-scalar-smt";
const VALUE_LIMITS: filament_exact::ValueLimits =
    filament_codegen_kani_gen::kani::abi::SCALAR_HARNESS_LIMITS;

fn scalar_provider_descriptor() -> BackendDescriptor {
    descriptor_from_manifest(
        Candidate::new(BackendId::new(SCALAR_BACKEND)),
        ProviderOrigin::Linked,
        fsl_route::ProviderParty::FirstParty,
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
    .with_obligation_forms([fsl_route::ObligationForm::MathematicalInteger])
}

fn broad_scalar_test_descriptor() -> BackendDescriptor {
    // The production descriptor is integer-only. This test-only registry
    // entry routes other checked scalar domains to the provider so its own
    // typed out-of-fragment refusal is exercised before a solver launch.
    descriptor_from_manifest(
        Candidate::new(BackendId::new(SCALAR_BACKEND)),
        ProviderOrigin::Linked,
        fsl_route::ProviderParty::FirstParty,
        [(Some("value-validity"), Some("unbounded"))],
        ManifestMembers {
            domains: None,
            fairness_kinds: None,
            evidence_kinds: None,
            memory_models: None,
            reductions: None,
        },
    )
    .expect("the broad test descriptor is valid")
}

fn negotiate_scalar_disposition(
    package: &CheckedPackage,
    occurrence: &filament_semantic_value::provenance::OccurrenceKey,
) -> RouteDisposition {
    let request = scalar_request(package, occurrence);
    match negotiate_item(&[scalar_codegen_descriptor(cg::Mode::Unbounded)], &request)
        .expect("the exact source-backed request is negotiated")
    {
        cg::SettlementDisposition::Supported { backend } => {
            RouteDisposition::Supported(Candidate::new(BackendId::new(backend)))
        }
        other => panic!("the registered scalar provider must negotiate the DIV-14 item: {other:?}"),
    }
}

fn scalar_request(
    package: &CheckedPackage,
    occurrence: &filament_semantic_value::provenance::OccurrenceKey,
) -> cg::RequestItem {
    let requirement = package
        .checker_record()
        .requirements()
        .get(occurrence)
        .expect("the checked package retains the selected division requirement");
    let fsl_semantics::family::requirements::ClaimExtent::Unbounded(unbounded) =
        requirement.requirements().extent()
    else {
        panic!("the selected division requirement has unbounded parameters");
    };
    cg::RequestItem {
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
        candidates: cg::Candidates::Set(vec![cg::Candidate::new(fsl_foundation::BackendId::new(
            SCALAR_BACKEND,
        ))]),
        kani_input: None,
        requirements: cg::ItemRequirements::default(),
    }
}

fn scalar_codegen_descriptor(mode: cg::Mode) -> cg::NegotiationDescriptor {
    negotiation_descriptor! {
        identity: SCALAR_BACKEND.to_owned(),
        advertised: vec![(cg::CapabilityKind::ValueValidity, mode)],
        origin: cg::ProviderOrigin::Linked,
        profile: Default::default(),
        domains: Some(std::collections::BTreeSet::from([
            fsl_replay::DomainKind::Integer,
        ])),
        bounds: None,
    }
}

#[trace("FR-058-AC-5")]
#[test]
fn precharged_projection_limit_is_retained_before_solver_launch() {
    let (package, claim) =
        checked_division_source("qsl-5002-projected-limit", "if b != 0 then a div b else 0");
    let target = selected_target(&package, "quotient", &claim);
    let item = scalar_provider_item(RequestIndex::new(0), &package, &claim, target);
    let captured = Arc::new(Mutex::new(Vec::new()));
    let cancel = Cancel::new();
    let provider = cg::smt::scalar::ScalarSmtProvider::new(
        fixture_solver("projected-limit", b"unsat\n", &captured),
        None,
        cg::smt::ProcessLimits {
            input_bytes: NonZeroUsize::new(1 << 20).expect("positive input bound"),
            wall_clock: FIXTURE_WALL_CLOCK,
            output_bytes: NonZeroUsize::new(1 << 20).expect("positive output bound"),
            memory_bytes: None,
        },
        fsl_replay::SmtEncodingLimits::default(),
    );
    let engine = Engine::external(
        scalar_provider_descriptor(),
        BackendTool::new("qsl-5002", "projected-limit").expect("valid backend tool identity"),
        Box::new(provider),
    )
    .expect("the linked scalar provider registers");
    let mut engines = Engines::default();
    engines.with(engine).expect("a unique backend");
    let mut output = OutputAdmission::new(OutputAdmissionLimits { projected_nodes: 1 });
    output
        .admit_projected_nodes(1)
        .expect("one prior projection fits");
    let result = analyze_scalar_items(
        &engines,
        vec![item],
        &cancel,
        fsl_replay::CertificationPolicy::AdmitAny,
        &mut output,
    );
    assert!(
        matches!(
            result,
            Err(
                fsl_analyze::analyze::AnalyzeRefusal::ProviderOutputAdmission(
                    fsl_foundation::budget::OutputAdmissionFailure::ProjectedNodes {
                        limit: 1,
                        consumed: 1,
                        requested: 1,
                    }
                )
            )
        ),
        "{result:?}"
    );
    assert_eq!(output.projected_nodes(), 1);
    assert_no_solver_launch(&captured);
}

#[trace("FR-058-AC-1")]
#[test]
fn div14_holding_and_mutated_divisor_are_source_checked_targets() {
    let (holding_package, holding_claim) =
        checked_division_source("qsl-3125-div14-holds", "if b != 0 then a div b else 0");
    let holding = selected_target(&holding_package, "quotient", &holding_claim);
    assert_eq!(holding.claim(), &holding_claim);
    assert!(matches!(
        negotiate_scalar_disposition(&holding_package, &holding_claim),
        RouteDisposition::Supported(_)
    ));

    let (mutated_package, mutated_claim) =
        checked_division_source("qsl-3125-div14-mutated", "if b = 0 then a div b else 0");
    let mutated = selected_target(&mutated_package, "quotient", &mutated_claim);
    assert_eq!(mutated.claim(), &mutated_claim);
    assert!(matches!(
        negotiate_scalar_disposition(&mutated_package, &mutated_claim),
        RouteDisposition::Supported(_)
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
    let target = selected_target(&package, "quotient", &occurrence);
    let disposition = negotiate_item(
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
            kani_input: None,
            requirements: cg::ItemRequirements::default(),
        },
    )
    .expect("Codegen negotiates the request with no registered SMT provider");
    let fsl_disposition = match disposition {
        cg::SettlementDisposition::Unsupported { .. } => RouteDisposition::Unsupported,
        other => panic!("no scalar provider must remain unsupported: {other:?}"),
    };
    let item = fsl_analyze::analyze::value_item(
        RequestIndex::new(0),
        &package,
        &occurrence,
        Ok(ValueRequest {
            target: NativeValueTarget::new(target),
            max_cases: None,
            reported: None,
        }),
        VALUE_LIMITS,
    )
    .disposed(fsl_disposition, None);
    let mut output_admission = analyze_output_admission();
    let records = analyze_scalar_items(
        &Engines::default(),
        vec![item],
        &Cancel::new(),
        fsl_replay::CertificationPolicy::AdmitAny,
        &mut output_admission,
    )
    .expect("unsupported provider accounting is admitted");
    let AnalysisSettlement::Disposed(disposed) = &records[0].settlement else {
        panic!("missing scalar provider must not invent a solver result");
    };
    assert_eq!(disposed.kind, DispositionKind::Unsupported);
    assert!(records[0].terminal().is_none());
}

#[trace("FR-058-AC-2")]
#[test]
fn bounded_only_candidate_keeps_requires_bound_for_unbounded_integer() {
    let (package, occurrence) =
        checked_division_source("qsl-3125-bounded-only", "if b != 0 then a div b else 0");
    let bounded = [scalar_codegen_descriptor(cg::Mode::Bounded)];
    let mut request = scalar_request(&package, &occurrence);
    for finite_bound_available in [false, true] {
        let extent = request.extent.as_mut().expect("the request is unbounded");
        assert!(extent.bounds.is_empty());
        extent.finite_bound_available = finite_bound_available;
        let disposition = negotiate_item(&bounded, &request).expect("the bounded request is valid");
        let (disposition, expected) = match (finite_bound_available, disposition) {
            (false, cg::SettlementDisposition::Unsupported { .. }) => {
                (RouteDisposition::Unsupported, DispositionKind::Unsupported)
            }
            (true, cg::SettlementDisposition::RequiresBound { .. }) => (
                RouteDisposition::RequiresBound,
                DispositionKind::RequiresBound,
            ),
            (_, other) => panic!("unexpected bounded negotiation: {other:?}"),
        };
        let target = selected_target(&package, "quotient", &occurrence);
        // FSL requires unbounded value support to register the execution
        // engine. Its work item still carries the bounded negotiation's refusal.
        let item = scalar_provider_item(RequestIndex::new(0), &package, &occurrence, target)
            .disposed(disposition, None);
        let captured = Arc::new(Mutex::new(Vec::new()));
        let records = run_provider_for_items(
            vec![item],
            fixture_solver("bounded-candidate", b"unsat\n", &captured),
            None,
            fsl_replay::CertificationPolicy::AdmitAny,
        );
        let AnalysisSettlement::Disposed(disposed) = &records[0].settlement else {
            panic!("the bounded candidate must settle before solver execution");
        };
        assert_eq!(disposed.kind, expected);
        assert!(records[0].terminal().is_none());
        assert_no_solver_launch(&captured);
    }
}

#[trace("FR-058-AC-2")]
#[test]
fn mismatched_target_binding_is_invalid_and_does_not_launch_a_solver() {
    let declarations = "\
        function quotient using v(a: Integer, b: Integer): Integer pure { if b != 0 then a div b else 0 }\n\
        function other using v(a: Integer, b: Integer): Integer pure { if b != 0 then a div b else 0 }\n";
    let package = checked_source("qsl-3125-invalid-binding", declarations);
    let occurrence = division_claim(&package, "quotient");
    let foreign_package = checked_source("qsl-3125-foreign-binding", declarations);
    let foreign_occurrence = division_claim(&foreign_package, "quotient");
    let target = selected_target(&foreign_package, "quotient", &foreign_occurrence);
    assert_ne!(occurrence, foreign_occurrence);
    let item = scalar_provider_item(RequestIndex::new(0), &package, &occurrence, target);
    let captured = Arc::new(Mutex::new(Vec::new()));
    let records = run_provider_for_items(
        vec![item],
        fixture_solver("invalid-binding", b"unsat\n", &captured),
        None,
        fsl_replay::CertificationPolicy::AdmitAny,
    );
    let terminal = records[0]
        .terminal()
        .expect("the mismatched target settles as an invalid-input terminal");
    assert!(matches!(
        terminal.value(),
        fsl_replay::TerminalValue::Declined {
            cause: fsl_replay::ProofRefusalCause::InvalidInput,
            code: fsl_replay::DeclineCode::Fsl(fsl_foundation::diagnostic::Code::InvalidRequest),
        }
    ));
    assert!(terminal.diagnostic().is_some());
    assert_no_solver_launch(&captured);
}

fn real_cvc5_selection() -> cg::smt::scalar::ScalarSmtSolverSelection {
    let executable = std::env::var_os("FILAMENT_CVC5_BIN")
        .map(PathBuf::from)
        .expect("real scalar SMT qualification requires FILAMENT_CVC5_BIN");
    assert!(
        executable.is_absolute(),
        "FILAMENT_CVC5_BIN must be an absolute path"
    );
    cg::smt::scalar::ScalarSmtSolverSelection {
        executable,
        arguments: ["--lang=smt2", "--produce-models", "--dump-models"]
            .into_iter()
            .map(OsString::from)
            .collect(),
    }
}

fn run_with_real_cvc5(body: &str, package_name: &str) -> fsl_analyze::analyze::AnalyzeRecord {
    let (package, occurrence) = checked_division_source(package_name, body);
    let target = selected_target(&package, "quotient", &occurrence);
    let item = scalar_provider_item(RequestIndex::new(0), &package, &occurrence, target);
    let provider = cg::smt::scalar::ScalarSmtProvider::new(
        real_cvc5_selection(),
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
    analyze_scalar_items(
        &engines,
        vec![item],
        &Cancel::new(),
        fsl_replay::CertificationPolicy::AdmitAny,
        &mut output_admission,
    )
    .expect("the provider result settles through FSL")
    .remove(0)
}

#[derive(Clone, Debug)]
struct CapturedQuery {
    path: PathBuf,
}

fn capture_path(role: &str) -> PathBuf {
    static NEXT_CAPTURE: AtomicU64 = AtomicU64::new(0);
    let serial = NEXT_CAPTURE.fetch_add(1, Ordering::Relaxed);
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "qsl3125-scalar-{}-{role}-{serial}.smt2",
        std::process::id()
    ))
}

fn solver_executable() -> PathBuf {
    static EXECUTABLE: OnceLock<PathBuf> = OnceLock::new();
    EXECUTABLE
        .get_or_init(|| {
            let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
            std::fs::create_dir_all(&directory).expect("fixture target directory");
            let path = directory.join(format!("scalar-smt-solver-{}", std::process::id()));
            let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/scalar_smt_solver.rs");
            let output = std::process::Command::new("rustc")
                .arg("--edition=2021")
                .arg(source)
                .arg("-o")
                .arg(&path)
                .output()
                .expect("compile the Rust solver subprocess fixture");
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            path
        })
        .clone()
}

fn fixture_solver(
    role: &str,
    output: &[u8],
    captured: &Arc<Mutex<Vec<CapturedQuery>>>,
) -> cg::smt::scalar::ScalarSmtSolverSelection {
    let path = capture_path(role);
    let executable = path.with_extension("solver");
    // Each selection needs a distinct executable path so bare version probes
    // can identify their receipts without query arguments.
    std::fs::hard_link(solver_executable(), &executable).expect("stage the selected fixture path");
    captured
        .lock()
        .expect("capture log lock is not poisoned")
        .push(CapturedQuery { path: path.clone() });
    let (mode, response) = match output {
        b"__qsl3125_wall_clock_stop__" => ("wall-clock", b"unsat\n".as_slice()),
        b"__qsl3125_cancellation_stop__" => ("descendant-test", b"unsat\n".as_slice()),
        b"__qsl3125_memory_stop__" => ("memory", b"unsat\n".as_slice()),
        b"__qsl3125_primary_delay__" => ("primary-delay", b"unsat\n".as_slice()),
        b"__qsl3125_z3_delay__" => ("z3-delay", b"unsat\n".as_slice()),
        response => ("immediate", response),
    };
    cg::smt::scalar::ScalarSmtSolverSelection {
        executable,
        arguments: vec![
            OsString::from(mode),
            path.into_os_string(),
            OsString::from(std::str::from_utf8(response).expect("textual SMT response")),
        ],
    }
}

fn fixture_solver_nonzero_exit(
    role: &str,
    output: &[u8],
    captured: &Arc<Mutex<Vec<CapturedQuery>>>,
) -> cg::smt::scalar::ScalarSmtSolverSelection {
    let mut solver = fixture_solver(role, output, captured);
    solver.arguments[0] = "nonzero".into();
    solver
}

fn run_with_fake_solver(
    body: &str,
    package_name: &str,
    primary_stdout: &[u8],
    z3_stdout: Option<&[u8]>,
) -> (
    Vec<fsl_analyze::analyze::AnalyzeRecord>,
    Arc<Mutex<Vec<CapturedQuery>>>,
) {
    run_fake_source(
        &format!("function quotient using v(a: Integer, b: Integer): Integer pure {{ {body} }}\n"),
        package_name,
        &["quotient"],
        primary_stdout,
        z3_stdout,
        fsl_replay::CertificationPolicy::AdmitAny,
    )
}

fn run_fake_source(
    declarations: &str,
    package_name: &str,
    owners: &[&str],
    primary_stdout: &[u8],
    z3_stdout: Option<&[u8]>,
    certification: fsl_replay::CertificationPolicy,
) -> (
    Vec<fsl_analyze::analyze::AnalyzeRecord>,
    Arc<Mutex<Vec<CapturedQuery>>>,
) {
    let package = checked_source(package_name, declarations);
    let items = owners
        .iter()
        .enumerate()
        .map(|(index, owner)| {
            let occurrence = division_claim(&package, owner);
            let target = selected_target(&package, owner, &occurrence);
            scalar_provider_item(RequestIndex::new(index), &package, &occurrence, target)
        })
        .collect::<Vec<_>>();
    let captured = Arc::new(Mutex::new(Vec::new()));
    let primary = fixture_solver(
        &format!("{package_name}-primary"),
        primary_stdout,
        &captured,
    );
    let z3 =
        z3_stdout.map(|stdout| fixture_solver(&format!("{package_name}-z3"), stdout, &captured));
    let records = run_provider_for_items(items, primary, z3, certification);
    (records, captured)
}

fn run_provider_for_items<'a>(
    items: Vec<fsl_analyze::analyze::AnalyzeItem<'a>>,
    primary: cg::smt::scalar::ScalarSmtSolverSelection,
    z3: Option<cg::smt::scalar::ScalarSmtSolverSelection>,
    certification: fsl_replay::CertificationPolicy,
) -> Vec<fsl_analyze::analyze::AnalyzeRecord> {
    run_provider_for_items_with_descriptor(
        items,
        primary,
        z3,
        certification,
        scalar_provider_descriptor(),
    )
}

fn run_provider_for_items_with_descriptor<'a>(
    items: Vec<fsl_analyze::analyze::AnalyzeItem<'a>>,
    primary: cg::smt::scalar::ScalarSmtSolverSelection,
    z3: Option<cg::smt::scalar::ScalarSmtSolverSelection>,
    certification: fsl_replay::CertificationPolicy,
    descriptor: BackendDescriptor,
) -> Vec<fsl_analyze::analyze::AnalyzeRecord> {
    run_provider_for_items_with_descriptor_and_cancel(
        items,
        primary,
        z3,
        certification,
        descriptor,
        Cancel::new(),
    )
}

fn run_provider_for_items_with_cancel<'a>(
    items: Vec<fsl_analyze::analyze::AnalyzeItem<'a>>,
    primary: cg::smt::scalar::ScalarSmtSolverSelection,
    z3: Option<cg::smt::scalar::ScalarSmtSolverSelection>,
    certification: fsl_replay::CertificationPolicy,
    cancel: Cancel,
) -> Vec<fsl_analyze::analyze::AnalyzeRecord> {
    run_provider_for_items_with_descriptor_and_cancel(
        items,
        primary,
        z3,
        certification,
        scalar_provider_descriptor(),
        cancel,
    )
}

fn run_provider_for_items_with_descriptor_and_cancel<'a>(
    items: Vec<fsl_analyze::analyze::AnalyzeItem<'a>>,
    primary: cg::smt::scalar::ScalarSmtSolverSelection,
    z3: Option<cg::smt::scalar::ScalarSmtSolverSelection>,
    certification: fsl_replay::CertificationPolicy,
    descriptor: BackendDescriptor,
    cancel: Cancel,
) -> Vec<fsl_analyze::analyze::AnalyzeRecord> {
    run_provider_for_items_with_descriptor_cancel_and_options(
        items,
        primary,
        z3,
        certification,
        descriptor,
        cancel,
        fsl_analyze::provider::ProviderOptions::default(),
        Duration::from_secs(30),
    )
}

fn run_provider_for_items_with_descriptor_cancel_and_options<'a>(
    items: Vec<fsl_analyze::analyze::AnalyzeItem<'a>>,
    primary: cg::smt::scalar::ScalarSmtSolverSelection,
    z3: Option<cg::smt::scalar::ScalarSmtSolverSelection>,
    certification: fsl_replay::CertificationPolicy,
    descriptor: BackendDescriptor,
    cancel: Cancel,
    options: fsl_analyze::provider::ProviderOptions,
    wall_clock: Duration,
) -> Vec<fsl_analyze::analyze::AnalyzeRecord> {
    let alternate = z3.map(|selection| cg::smt::z3::Z3SolverSelection {
        executable: selection.executable,
        arguments: selection.arguments,
    });
    let provider = cg::smt::scalar::ScalarSmtProvider::new(
        primary,
        alternate,
        cg::smt::ProcessLimits {
            input_bytes: NonZeroUsize::new(1 << 20).expect("input bound is positive"),
            wall_clock,
            output_bytes: NonZeroUsize::new(1 << 20).expect("output bound is positive"),
            memory_bytes: None,
        },
        fsl_replay::SmtEncodingLimits::default(),
    );
    let engine = Engine::external(
        descriptor,
        BackendTool::new("qsl3125", "fake-scalar-solver")
            .expect("the linked provider tool identity is valid"),
        Box::new(provider),
    )
    .expect("the FSL engine registers the linked scalar provider");
    let mut engines = Engines::default().under(options);
    engines
        .with(engine)
        .expect("the scalar provider backend identity is unique");
    let mut output_admission = analyze_output_admission();
    let records = analyze_scalar_items(
        &engines,
        items,
        &cancel,
        certification,
        &mut output_admission,
    )
    .expect("the fake solver result settles through the production scalar provider");
    records
}

fn captured_paths(captured: &Arc<Mutex<Vec<CapturedQuery>>>) -> Vec<PathBuf> {
    captured
        .lock()
        .expect("capture log lock is not poisoned")
        .iter()
        .map(|query| query.path.clone())
        .collect()
}

fn launch_receipts(query: &Path) -> Vec<u8> {
    std::fs::read(query.with_extension("launches")).expect("read solver launch receipts")
}

fn assert_no_solver_launch(captured: &Arc<Mutex<Vec<CapturedQuery>>>) {
    let paths = captured_paths(captured);
    assert!(
        !paths.is_empty(),
        "the control must select a solver fixture"
    );
    for path in paths {
        assert!(
            !path
                .with_extension("launches")
                .try_exists()
                .expect("check for solver launches"),
            "unexpected solver launches for {}: {:?}",
            path.display(),
            String::from_utf8_lossy(&launch_receipts(&path))
        );
        assert!(
            !path.try_exists().expect("check for query capture"),
            "unexpected query capture for {}",
            path.display()
        );
    }
}

fn captured_bytes(paths: &[PathBuf]) -> Vec<Vec<u8>> {
    paths
        .iter()
        .map(|path| {
            let bytes = if path.exists() {
                let bytes = std::fs::read(path).expect("fake runner captured its stdin");
                std::fs::remove_file(path).expect("captured query file is removed");
                bytes
            } else {
                Vec::new()
            };
            bytes
        })
        .collect()
}

fn first_captured_query(bytes: &[u8]) -> &[u8] {
    const MARKER: &[u8] = b"\n--qsl3125-run--\n";
    let end = bytes
        .windows(MARKER.len())
        .position(|window| window == MARKER)
        .expect("the fake solver appended its invocation marker");
    &bytes[..end]
}

#[derive(Debug)]
struct ScalarAssociationProbe {
    observed: Arc<Mutex<Option<(Vec<u8>, bool, bool)>>>,
}

#[derive(Debug)]
struct ScalarSettlementProbe {
    primary: cg::smt::scalar::ScalarSmtSolverSelection,
    z3_stdout: Option<Vec<u8>>,
    process_limits: cg::smt::ProcessLimits,
    settlement: Arc<Mutex<Option<fsl_analyze::provider::ScalarQuerySettlement>>>,
    invocations: Arc<Mutex<Vec<(NonZeroU64, Vec<u8>)>>>,
    captured: Arc<Mutex<Vec<CapturedQuery>>>,
}

#[path = "scalar_smt_qualification.rs"]
mod qualification;

struct ScalarSettlementEvidence<'selection, 'request> {
    primary: cg::smt::scalar::ScalarSmtExecution<'selection, 'request>,
    z3: Option<cg::smt::scalar::ScalarSmtExecution<'selection, 'request>>,
}

impl fsl_analyze::provider::ScalarSmtExecutionEvidence for ScalarSettlementEvidence<'_, '_> {
    fn primary(&self) -> &dyn fsl_analyze::provider::ScalarSmtInvocationEvidence {
        &self.primary
    }

    fn z3(&self) -> Option<&dyn fsl_analyze::provider::ScalarSmtInvocationEvidence> {
        self.z3
            .as_ref()
            .map(|execution| execution as &dyn fsl_analyze::provider::ScalarSmtInvocationEvidence)
    }
}

impl fsl_analyze::provider::ExternalProvider for ScalarSettlementProbe {
    fn settle(
        &self,
        request: &fsl_analyze::provider::ProviderRequest<'_>,
        cancel: &Cancel,
        output_admission: &mut OutputAdmission,
    ) -> Result<
        Vec<fsl_analyze::provider::ProviderAnswer>,
        fsl_foundation::budget::OutputAdmissionFailure,
    > {
        let mut evaluation = EvalContext::route_root_with_owner(
            request.exec().bounds(),
            request.exec().builder().clone(),
        );
        let Some(item) = request.items().first() else {
            return Ok(Vec::new());
        };
        let selection = match cg::smt::scalar::prepare_scalar_query(
            request,
            item.index(),
            &fsl_replay::SmtEncodingLimits::default(),
            output_admission,
            &evaluation,
        ) {
            Ok(selection) => selection,
            Err(_) => return Ok(Vec::new()),
        };
        let provider_selection = *selection.provider_selection();
        let query = selection.fsl_query().clone();
        let primary = cg::smt::scalar::run_scalar_query(
            selection.clone(),
            fsl_analyze::provider::ScalarSmtInvocationRole::Primary,
            self.primary.executable.clone(),
            self.primary.arguments.clone(),
            self.process_limits,
            cancel.clone(),
        )
        .expect("the bounded settlement probe solver completes");
        if let Some(error) = primary.process_error() {
            eprintln!("primary process evidence: {error:?}");
        }
        if self
            .primary
            .arguments
            .iter()
            .any(|arg| arg == "--dump-proofs")
        {
            qualification::capture_division_proof(&primary);
        }
        let z3 = self.z3_stdout.as_ref().map(|stdout| {
            let executable = fixture_solver("settlement-probe-z3", stdout, &self.captured);
            let run = cg::smt::scalar::run_scalar_query(
                selection,
                fsl_analyze::provider::ScalarSmtInvocationRole::Z3,
                executable.executable,
                executable.arguments,
                self.process_limits,
                cancel.clone(),
            )
            .expect("the bounded settlement probe Z3 solver completes");
            if let Some(error) = run.process_error() {
                eprintln!("Z3 process evidence: {error:?}");
            }
            run
        });
        let mut invocations = self
            .invocations
            .lock()
            .expect("invocation log lock is not poisoned");
        invocations.push((
            primary.association().attempt(),
            primary
                .association()
                .selection()
                .fsl_query()
                .bytes()
                .to_vec(),
        ));
        if let Some(z3) = &z3 {
            invocations.push((
                z3.association().attempt(),
                z3.association().selection().fsl_query().bytes().to_vec(),
            ));
        }
        drop(invocations);
        let evidence = ScalarSettlementEvidence { primary, z3 };
        let settlement = fsl_analyze::provider::settle_scalar_smt_query(
            &provider_selection,
            &query,
            &evidence,
            &mut evaluation,
        )
        .expect("the fixture has sufficient native evaluation funding");
        *self
            .settlement
            .lock()
            .expect("settlement log lock is not poisoned") = Some(settlement);
        let answer = fsl_analyze::provider::settle_scalar_smt_provider_answer(
            &provider_selection,
            &query,
            &evidence,
            &mut evaluation,
        )
        .expect("the fixture has sufficient native evaluation funding");
        Ok(vec![answer])
    }
}

impl fsl_analyze::provider::ExternalProvider for ScalarAssociationProbe {
    fn settle(
        &self,
        request: &fsl_analyze::provider::ProviderRequest<'_>,
        _cancel: &Cancel,
        output_admission: &mut OutputAdmission,
    ) -> Result<
        Vec<fsl_analyze::provider::ProviderAnswer>,
        fsl_foundation::budget::OutputAdmissionFailure,
    > {
        let evaluation = EvalContext::route_root_with_owner(
            request.exec().bounds(),
            request.exec().builder().clone(),
        );
        let first = cg::smt::scalar::prepare_scalar_query(
            request,
            request.items()[0].index(),
            &fsl_replay::SmtEncodingLimits::default(),
            output_admission,
            &evaluation,
        );
        let second = cg::smt::scalar::prepare_scalar_query(
            request,
            request.items()[1].index(),
            &fsl_replay::SmtEncodingLimits::default(),
            output_admission,
            &evaluation,
        );
        let (Ok(first), Ok(second)) = (first, second) else {
            return Ok(Vec::new());
        };
        let same_bytes = first.fsl_query().bytes() == second.fsl_query().bytes();
        let substitution_refused = fsl_analyze::provider::scalar_smt_invocation(
            first.provider_selection(),
            second.fsl_query(),
            NonZeroU64::new(1).expect("attempt is nonzero"),
            fsl_analyze::provider::ScalarSmtInvocationRole::Primary,
        )
        .is_err();
        *self.observed.lock().expect("probe lock is not poisoned") = Some((
            first.fsl_query().bytes().to_vec(),
            same_bytes,
            substitution_refused,
        ));
        Ok(request
            .items()
            .iter()
            .map(|item| {
                fsl_analyze::provider::ProviderAnswer::new(
                    item.index(),
                    item.kind(),
                    fsl_analyze::provider::ProviderVerdict::Unknown,
                )
                .expect("the authenticated request index creates an answer")
            })
            .collect::<Vec<_>>())
    }
}

fn probe_same_byte_association(package_name: &str, declarations: &str) -> (Vec<u8>, bool, bool) {
    let package = checked_source(package_name, declarations);
    let items = ["quotient", "quotient_copy"]
        .into_iter()
        .enumerate()
        .map(|(index, owner)| {
            let occurrence = division_claim(&package, owner);
            let target = selected_target(&package, owner, &occurrence);
            scalar_provider_item(RequestIndex::new(index), &package, &occurrence, target)
        })
        .collect::<Vec<_>>();
    let observed = Arc::new(Mutex::new(None));
    let engine = Engine::external(
        scalar_provider_descriptor(),
        BackendTool::new("qsl3125", "scalar-association-probe")
            .expect("the linked provider tool identity is valid"),
        Box::new(ScalarAssociationProbe {
            observed: Arc::clone(&observed),
        }),
    )
    .expect("the FSL engine registers the association probe");
    let mut engines = Engines::default();
    engines
        .with(engine)
        .expect("the probe backend identity is unique");
    let mut output_admission = analyze_output_admission();
    let _records = analyze_scalar_items(
        &engines,
        items,
        &Cancel::new(),
        fsl_replay::CertificationPolicy::AdmitAny,
        &mut output_admission,
    )
    .expect("the bounded selection probe settles");
    let result = observed
        .lock()
        .expect("probe lock is not poisoned")
        .take()
        .expect("the two exact provider items were selected");
    result
}

fn probe_scalar_settlement(
    package_name: &str,
    body: &str,
    stdout: &[u8],
    z3_stdout: Option<&[u8]>,
    primary_nonzero_exit: bool,
    process_limits: cg::smt::ProcessLimits,
    cancel: Cancel,
) -> (
    fsl_analyze::provider::ScalarQuerySettlement,
    Arc<Mutex<Vec<CapturedQuery>>>,
    Arc<Mutex<Vec<(NonZeroU64, Vec<u8>)>>>,
    fsl_analyze::analyze::AnalyzeRecord,
) {
    let (package, occurrence) = checked_division_source(package_name, body);
    let target = selected_target(&package, "quotient", &occurrence);
    let item = scalar_provider_item(RequestIndex::new(0), &package, &occurrence, target);
    let captured = Arc::new(Mutex::new(Vec::new()));
    let primary = if primary_nonzero_exit {
        fixture_solver_nonzero_exit("settlement-probe", stdout, &captured)
    } else {
        fixture_solver("settlement-probe", stdout, &captured)
    };
    probe_scalar_settlement_with_solver(item, primary, z3_stdout, process_limits, cancel, captured)
}

fn probe_scalar_settlement_with_solver(
    item: fsl_analyze::analyze::AnalyzeItem<'_>,
    primary: cg::smt::scalar::ScalarSmtSolverSelection,
    z3_stdout: Option<&[u8]>,
    process_limits: cg::smt::ProcessLimits,
    cancel: Cancel,
    captured: Arc<Mutex<Vec<CapturedQuery>>>,
) -> (
    fsl_analyze::provider::ScalarQuerySettlement,
    Arc<Mutex<Vec<CapturedQuery>>>,
    Arc<Mutex<Vec<(NonZeroU64, Vec<u8>)>>>,
    fsl_analyze::analyze::AnalyzeRecord,
) {
    let settlement = Arc::new(Mutex::new(None));
    let invocations = Arc::new(Mutex::new(Vec::new()));
    let engine = Engine::external(
        scalar_provider_descriptor(),
        BackendTool::new("qsl3125", "scalar-settlement-probe")
            .expect("the linked provider tool identity is valid"),
        Box::new(ScalarSettlementProbe {
            primary,
            z3_stdout: z3_stdout.map(<[u8]>::to_vec),
            process_limits,
            settlement: Arc::clone(&settlement),
            invocations: Arc::clone(&invocations),
            captured: Arc::clone(&captured),
        }),
    )
    .expect("the FSL engine registers the scalar settlement probe");
    let mut engines = Engines::default();
    engines
        .with(engine)
        .expect("the settlement probe backend identity is unique");
    let mut output_admission = analyze_output_admission();
    let records = analyze_scalar_items(
        &engines,
        vec![item],
        &cancel,
        fsl_replay::CertificationPolicy::AdmitAny,
        &mut output_admission,
    )
    .expect("the provider captures typed FSL settlement evidence");
    let result = settlement
        .lock()
        .expect("settlement log lock is not poisoned")
        .take()
        .expect("checked solver evidence reached scalar FSL settlement");
    let record = records
        .into_iter()
        .next()
        .expect("the scalar settlement probe returns one provider answer");
    (result, captured, invocations, record)
}

#[trace("FR-058-AC-1")]
#[ignore = "live-solver-test qualification requires FILAMENT_CVC5_BIN"]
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
        "if b = 0 then a div b else 0",
        "qsl-3125-div14-real-mutated",
    );
    assert!(matches!(
        mutated.terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Refuted)
    ));
}

#[trace("FR-058-AC-1", "FR-058-AC-12")]
#[ignore = "live-solver-test qualification requires FILAMENT_CVC5_BIN"]
#[test]
fn real_cvc5_bounded_division_matches_native_exhaustive_results() {
    use fsl_replay::{value_check::ValueCheckVerdict, Certification, TerminalValue};

    let (descriptor, engine) = cg::smt::linked_smt_engine(real_cvc5_selection().executable, None)
        .expect("register the production linked SMT engine");
    let mut engines = Engines::default();
    engines.with(engine).expect("register SMT once");

    for (member, body, expected) in [
        (
            Member::GuardedPartialControl,
            "if enabled and (b > 0) then a div b else 0",
            (3, 5, 0),
        ),
        (
            Member::DivisionRefutes,
            "if enabled and (b <= 0) then a div b else 0",
            (0, 7, 1),
        ),
    ] {
        let observation = observe_division(member, &descriptor, &engines, "b: Int[0,3]", body);
        let NativeObservation::Assignments(cases) = &observation.native else {
            panic!("the scalar native route enumerates assignments");
        };
        let mut actual = (0, 0, 0);
        for case in cases {
            match case {
                Ok(ValueCheckVerdict::Holds) => actual.0 += 1,
                Ok(ValueCheckVerdict::NotDecisive) => actual.1 += 1,
                Ok(ValueCheckVerdict::Violated(_)) => actual.2 += 1,
                other => panic!("unexpected native assignment: {other:?}"),
            }
        }
        assert_eq!(actual, expected);
        let AnalysisSettlement::Terminal(terminal) = &observation.smt else {
            panic!("the selected item reaches terminal settlement: {observation:?}");
        };
        assert!(observation.authenticated, "{observation:?}");
        if member == Member::DivisionRefutes {
            assert!(matches!(terminal.value(), TerminalValue::Refuted));
        } else {
            assert!(matches!(
                terminal.value(),
                TerminalValue::Proved {
                    certification: Certification::Uncertified,
                    ..
                }
            ));
        }
    }
}

pub(super) fn observe_division(
    member: Member,
    descriptor: &BackendDescriptor,
    engines: &Engines,
    divisor: &str,
    body: &str,
) -> Observation {
    observe_division_with(member, descriptor, engines, divisor, body, |_, _| {})
}

pub(super) fn observe_division_with(
    member: Member,
    descriptor: &BackendDescriptor,
    engines: &Engines,
    divisor: &str,
    body: &str,
    inspect: impl FnOnce(&ValueTarget<'_>, &mut EvalContext<'_>),
) -> Observation {
    use filament_exact::{Integer, NativeIntegerInterval, Value, ValueType};
    use fsl_replay::value_check::{ParameterDomain, ValueCheckVerdict};

    let package = checked_source(
        member.package_name(),
        &format!(
            "function quotient using v(enabled: Boolean, {divisor}): Integer pure {{
                 let a: Integer = 10 in {body}
             }}"
        ),
    );
    let mut claims = package
        .checker_record()
        .requirements()
        .iter()
        .filter(|(_, record)| {
            record.owner() == Some("quotient")
                && record.result_bound().value_type() == &ValueType::Integer
        });
    let (claim, _) = claims.next().expect("the checked division requirement");
    assert!(
        claims.next().is_none(),
        "one mathematical Integer result claim"
    );
    let target = selected_target(&package, "quotient", claim);
    let [flag, parameter] = target.parameters() else {
        panic!("the checked quotient has two parameters");
    };
    assert!(matches!(flag.domain(), ParameterDomain::Boolean));
    let ParameterDomain::Integers(Some(interval)) = parameter.domain() else {
        panic!("the checked divisor has a nonempty finite Integer domain");
    };
    let domain = NativeIntegerInterval::try_from(interval).expect("small fixture endpoints");
    let (lower, upper) = (domain.lower(), domain.upper());
    let form = target
        .solver_obligation_form()
        .expect("checked mathematical Integer obligation");
    let parameters = vec![flag.node(), parameter.node()];
    let cancel = Cancel::new();
    let (bounds, _) = scalar_provider_owners(&cancel);
    let mut exec = evaluation_context(&bounds);
    let mut cases = Vec::new();
    let mut zero_at = None;
    for enabled in [false, true] {
        for divisor in lower..=upper {
            if enabled && divisor == 0 {
                zero_at = Some(cases.len());
            }
            let assignment = [
                Value::Boolean(enabled),
                Value::Integer(Integer::from(divisor)),
            ];
            cases.push(target.evaluate(&assignment, &mut exec));
        }
    }

    inspect(&target, &mut exec);
    let record = run_qualified_scalar(descriptor, engines, &package, claim, target, &cancel);
    let mut authenticated = is_qualified_scalar_record(&record, descriptor, claim);
    if record.terminal().is_some_and(|terminal| {
        matches!(
            terminal.value().native_value(),
            fsl_replay::TerminalValue::Refuted
        )
    }) {
        authenticated &= record.value_check.as_ref().is_some_and(|replay| {
            let native = zero_at.and_then(|index| cases.get(index));
            replay.claim == *claim
                && replay.parameters == parameters
                && matches!(replay.reproduced.assignment(),
                    [Value::Boolean(true), Value::Integer(divisor)] if divisor == &Integer::zero())
                && matches!(native, Some(Ok(ValueCheckVerdict::Violated(violation))) if replay.reproduced.violation() == violation)
        });
    } else {
        authenticated &= record.value_check.is_none();
    }
    Observation {
        member,
        claim: claim.clone(),
        form,
        domain: BoundedDomain::FlagAndInteger { lower, upper },
        smt: record.settlement,
        native: NativeObservation::Assignments(cases),
        authenticated,
    }
}

fn run_qualified_scalar<'a>(
    descriptor: &BackendDescriptor,
    engines: &Engines,
    package: &'a CheckedPackage,
    claim: &'a filament_semantic_value::provenance::OccurrenceKey,
    target: ValueTarget<'a>,
    cancel: &Cancel,
) -> fsl_analyze::analyze::AnalyzeRecord {
    let item =
        negotiated_bounded_smt_item(RequestIndex::new(0), package, claim, target, descriptor);
    let records = analyze_scalar_items(
        engines,
        vec![item],
        cancel,
        fsl_replay::CertificationPolicy::AdmitAny,
        &mut analyze_output_admission(),
    )
    .expect("the registered SMT engine checks the same selected occurrence");
    let [record] = <[_; 1]>::try_from(records).expect("one routed SMT result");
    record
}

fn is_qualified_scalar_record(
    record: &fsl_analyze::analyze::AnalyzeRecord,
    descriptor: &BackendDescriptor,
    claim: &filament_semantic_value::provenance::OccurrenceKey,
) -> bool {
    record.request_index == RequestIndex::new(0)
        && record.claim.as_ref() == Some(claim)
        && record.terminal().and_then(|terminal| terminal.backend()) == Some(descriptor.id())
        && record
            .accounting
            .as_ref()
            .as_ref()
            .ok()
            .and_then(|accounting| accounting.tool())
            .map(BackendTool::name)
            == Some("cvc5")
}

#[trace("FR-058-AC-12", "FSpec-TC-270", "FSpec-FR-355-AC-1")]
#[ignore = "live-solver-test qualification requires FILAMENT_CVC5_BIN"]
#[test]
fn real_cvc5_finite_set_universal_matches_native_power_set() {
    use fsl_replay::{value_check::ValueCheckVerdict, TerminalValue};

    let (descriptor, engine) = cg::smt::linked_smt_engine(real_cvc5_selection().executable, None)
        .expect("register the production linked SMT engine");
    let mut engines = Engines::default();
    engines.with(engine).expect("register SMT once");

    for (member, predicate, expected_violations) in [
        (Member::UniversalHolds, "x >= -1", 0),
        (Member::UniversalRefutes, "x >= 0", 4),
    ] {
        let observation = observe_universal(member, &descriptor, &engines, predicate);
        let NativeObservation::Assignments(cases) = &observation.native else {
            panic!("the native set walk enumerates assignments");
        };
        let violations = cases
            .iter()
            .filter(|case| match case {
                Ok(ValueCheckVerdict::Holds) => false,
                Ok(ValueCheckVerdict::Violated(_)) => true,
                other => panic!("unexpected native set assignment: {other:?}"),
            })
            .count();
        assert_eq!((cases.len(), violations), (8, expected_violations));
        assert!(observation.authenticated, "{observation:?}");
        let AnalysisSettlement::Terminal(terminal) = &observation.smt else {
            panic!("the selected universal settles");
        };
        if violations == 0 {
            assert!(matches!(terminal.value(), TerminalValue::Proved { .. }));
        } else {
            assert!(matches!(terminal.value(), TerminalValue::Refuted));
        }
    }
}

pub(super) fn observe_universal(
    member: Member,
    descriptor: &BackendDescriptor,
    engines: &Engines,
    predicate: &str,
) -> Observation {
    use filament_exact::{
        form_collection, Integer, NativeIntegerInterval, Outcome, Value, ValueType,
    };
    use fsl_replay::{value_check::ValueCheckVerdict, TerminalValue};

    let name = member.package_name();
    let package = checked_source(
        name,
        &format!(
            "function all_items using v(s: Set<Int[-1, 1]>[0, 3]): Boolean pure {{
                     forall(x in s: {predicate})
                 }}"
        ),
    );
    let cancel = Cancel::new();
    let (bounds, storage) = scalar_provider_owners(&cancel);
    let graph = package.checker_record();
    let function = graph.checked().functions().callable("all_items").unwrap();
    let body = graph
        .semantic_graph()
        .node(function.identity().clone())
        .and_then(|node| node.function_body())
        .expect("the original checked function body");
    let (node, origin, _) = graph
        .occurrences(&bounds, &storage)
        .expect("admit checked occurrences")
        .find(|(node, origin, _)| {
            *node == body && matches!(origin.role().as_str(), "claim" | "declaration")
        })
        .expect("the original checked clause occurrence");
    let claim = filament_semantic_value::provenance::OccurrenceKey::new(node, origin);
    let target = selected_target(&package, "all_items", &claim);
    let form = target
        .solver_obligation_form()
        .expect("the checked universal obligation");
    let [parameter] = target.parameters() else {
        panic!("the checked universal has one set parameter");
    };
    let set = parameter
        .integer_set()
        .expect("the original checked integer set");
    assert!(set.bound().is_some(), "the authored set has a size bound");
    let ValueType::Int(interval) = set.element() else {
        panic!("the checked set has finite integer elements");
    };
    let interval = NativeIntegerInterval::try_from(interval).expect("small fixture elements");
    let (lower, upper) = (interval.lower(), interval.upper());
    let elements: Vec<_> = (interval.lower()..=interval.upper()).collect();
    let domain_size = 1 << elements.len();
    let refuting_singleton = elements
        .iter()
        .position(|value| *value == -1)
        .map(|index| 1 << index);

    let mut exec = evaluation_context(&bounds);
    let mut cases = Vec::new();
    for subset in 0..domain_size {
        let members = elements
            .iter()
            .enumerate()
            .filter(|(index, _)| subset & (1 << index) != 0)
            .map(|(_, value)| Value::Integer(Integer::from(*value)))
            .collect();
        let Outcome::Completed(value) =
            form_collection(set, members, exec.bounds(), exec.builder())
        else {
            panic!("{name}: every enumerated subset is in the checked domain");
        };
        cases.push(target.evaluate(&[value], &mut exec));
    }

    let parameter = parameter.node();
    let record = run_qualified_scalar(descriptor, engines, &package, &claim, target, &cancel);
    let mut authenticated = is_qualified_scalar_record(&record, descriptor, &claim);
    if record
        .terminal()
        .is_some_and(|terminal| matches!(terminal.value().native_value(), TerminalValue::Refuted))
    {
        authenticated &= record.value_check.as_ref().is_some_and(|replay| {
            let [Value::Collection(singleton)] = replay.reproduced.assignment() else {
                return false;
            };
            replay.claim == claim
                && replay.parameters == [parameter]
                && matches!(singleton.elements(),
                        [Value::Integer(value)] if value == &Integer::from(-1_i64))
                && matches!(
                    refuting_singleton.and_then(|index| cases.get(index)),
                    Some(Ok(ValueCheckVerdict::Violated(violation)))
                        if replay.reproduced.violation() == violation
                )
        });
    } else {
        authenticated &= record.value_check.is_none();
    }
    Observation {
        member,
        claim,
        form,
        domain: BoundedDomain::IntegerPowerSet { lower, upper },
        smt: record.settlement,
        native: NativeObservation::Assignments(cases),
        authenticated,
    }
}

#[trace("FR-058-AC-2")]
#[ignore = "live-solver-test qualification requires FILAMENT_CVC5_BIN"]
#[test]
fn real_cvc5_false_reachability_guard_is_unsat_without_nonvacuous_proof() {
    let (package, occurrence) = checked_division_source(
        "qsl-3125-div14-false-reachability",
        "if false then a div b else 0",
    );
    let target = selected_target(&package, "quotient", &occurrence);
    let item = scalar_provider_item(RequestIndex::new(0), &package, &occurrence, target);
    let (settlement, _, _, record) = probe_scalar_settlement_with_solver(
        item,
        real_cvc5_selection(),
        None,
        cg::smt::ProcessLimits {
            input_bytes: NonZeroUsize::new(1 << 20).expect("input bound is positive"),
            wall_clock: Duration::from_secs(30),
            output_bytes: NonZeroUsize::new(1 << 20).expect("capture bound is positive"),
            memory_bytes: None,
        },
        Cancel::new(),
        Arc::new(Mutex::new(Vec::new())),
    );
    // FSL reaches this demand check only from an authenticated unsat response.
    assert!(
        matches!(
            settlement,
            fsl_analyze::provider::ScalarQuerySettlement::Inconclusive {
                cause: fsl_analyze::provider::ScalarQueryInconclusiveCause::DemandUnestablished,
                z3: None,
            }
        ),
        "{settlement:?}"
    );
    let terminal = record
        .terminal()
        .expect("the vacuous query settles through FSL");
    assert!(
        matches!(
            terminal.value(),
            fsl_replay::TerminalValue::Inconclusive(
                fsl_replay::InconclusiveCause::SolverInconclusive { .. }
            )
        ),
        "{:?}",
        terminal.value()
    );
}

#[trace("FR-058-AC-3")]
#[test]
fn same_byte_claims_keep_their_fsl_selection_and_exact_runner_stdin() {
    let declarations = "\
        function quotient using v(a: Integer, b: Integer): Integer pure { if b != 0 then a div b else 0 }\n\
        function quotient_copy using v(a: Integer, b: Integer): Integer pure { if b != 0 then a div b else 0 }\n";
    let (expected_query, same_bytes, substitution_refused) =
        probe_same_byte_association("qsl-3125-same-byte-bindings", declarations);
    assert!(same_bytes);
    assert!(substitution_refused);
    let (records, captured) = run_fake_source(
        declarations,
        "qsl-3125-same-byte-bindings",
        &["quotient", "quotient_copy"],
        b"unsat\n",
        None,
        fsl_replay::CertificationPolicy::AdmitAny,
    );
    assert_eq!(records.len(), 2);
    assert!(records.iter().all(|record| matches!(
        record.terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Proved { .. })
    )));
    let paths = captured_paths(&captured);
    assert_eq!(paths.len(), 1);
    let bytes = captured_bytes(&paths).remove(0);
    let marker = b"\n--qsl3125-run--\n";
    let mut expected_twice = expected_query.clone();
    expected_twice.extend_from_slice(marker);
    expected_twice.extend_from_slice(&expected_query);
    expected_twice.extend_from_slice(marker);
    assert_eq!(
        bytes, expected_twice,
        "both invocations receive FSL's exact bytes"
    );
}

#[trace("FR-058-AC-2")]
#[test]
fn nonlinear_item_is_unsupported_without_shifting_the_supported_target() {
    let declarations = "\
        function nonlinear using v(a: Integer, b: Integer): Integer pure { a * b }\n\
        function divided_guard using v(a: Integer, b: Integer): Integer pure { if a div b > 0 then a div b else 0 }\n\
        function bounded_result using v(a: Integer, b: Integer): Int[0, 10] pure { if b != 0 then a div b else 0 }\n\
        function quotient using v(a: Integer, b: Integer): Integer pure { if b != 0 then a div b else 0 }\n";
    let (records, captured) = run_fake_source(
        declarations,
        "qsl-3125-fragment-accounting",
        &["nonlinear", "divided_guard", "bounded_result", "quotient"],
        b"unsat\n",
        None,
        fsl_replay::CertificationPolicy::AdmitAny,
    );
    assert_eq!(records.len(), 4);
    assert!(records[..3].iter().all(|record| matches!(
        record.terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Unsupported(_))
    )));
    assert!(matches!(
        records[3].terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Proved { .. })
    ));
    let paths = captured_paths(&captured);
    assert_eq!(paths.len(), 1);
    assert_eq!(
        launch_receipts(&paths[0]),
        b"cvc5 probe\ncvc5 probe\nquery\n"
    );
    let bytes = captured_bytes(&paths).remove(0);
    assert_eq!(
        String::from_utf8_lossy(&bytes)
            .matches("--qsl3125-run--")
            .count(),
        1
    );
}

#[trace("FR-058-AC-2")]
#[test]
fn recursive_and_rational_scalar_targets_are_typed_unsupported_without_launch() {
    let package = checked_source(
        "qsl-3125-unsupported-recursive-rational",
        "function recursive using v(n: Int[0, 20], divisor: Integer): Integer pure decreases(n) { if n = 0 then 0 else recursive(n - 1, divisor) div divisor }\n",
    );
    let claim = scalar_division_claim_for_out_of_fragment(&package, "recursive");
    let target = selected_target(&package, "recursive", &claim);
    let descriptor = broad_scalar_test_descriptor();
    let item = scalar_provider_item_with_descriptor(
        RequestIndex::new(0),
        &package,
        &claim,
        target,
        &descriptor,
    );
    let rational = checked_source(
        "qsl-3125-rational-operand",
        "function rational_div using v(a: Rational[1, 9; 1, 9], b: Rational[1, 1; 1, 1]): Rational[1, 9; 1, 9] pure { a / b }\n",
    );
    let rational_claim = value_claim(&rational, "rational_div");
    let rational_target = selected_target(&rational, "rational_div", &rational_claim);
    let rational_item = scalar_provider_item_with_descriptor(
        RequestIndex::new(1),
        &rational,
        &rational_claim,
        rational_target,
        &descriptor,
    );
    let captured = Arc::new(Mutex::new(Vec::new()));
    let records = run_provider_for_items_with_descriptor(
        vec![item, rational_item],
        fixture_solver("unsupported-recursive-rational", b"unsat\n", &captured),
        None,
        fsl_replay::CertificationPolicy::AdmitAny,
        descriptor,
    );
    assert_eq!(records.len(), 2);
    assert!(records.iter().all(|record| matches!(
        record.terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Unsupported(
            fsl_replay::UnavailabilityCause::ValueCheck {
                form: fsl_replay::value_check::ClaimForm::ScalarOperation,
                reason: fsl_replay::ValueCheckUnsupported::EvaluationRefused,
            }
        ))
    )));
    assert_no_solver_launch(&captured);
}

#[trace("FR-058-AC-2")]
#[test]
fn quantified_and_object_navigation_operands_are_refused_before_solver_launch() {
    let package = checked_source(
        "qsl-3125-quantifier-object-fragment",
        "profile m = \"filament.model.complete/v1\";\n\
         object Dog identity (age) { age: Integer; }\n\
         function quantified using v(s: Sequence<Integer>[0, 3], numerator: Integer, divisor: Integer): Integer pure { if forall(x in s: x != 0) then numerator div divisor else 0 }\n\
         function object_div using v(numerator: Integer, r: Reference<Dog>): Integer pure { numerator div deref(r).age }\n",
    );
    let descriptor = broad_scalar_test_descriptor();
    let items = ["quantified", "object_div"]
        .into_iter()
        .enumerate()
        .map(|(index, owner)| {
            let claim = scalar_division_claim_for_out_of_fragment(&package, owner);
            let target = selected_target(&package, owner, &claim);
            scalar_provider_item_with_descriptor(
                RequestIndex::new(index),
                &package,
                &claim,
                target,
                &descriptor,
            )
        })
        .collect();
    let captured = Arc::new(Mutex::new(Vec::new()));
    let records = run_provider_for_items_with_descriptor(
        items,
        fixture_solver("quantifier-object-fragment", b"unsat\n", &captured),
        None,
        fsl_replay::CertificationPolicy::AdmitAny,
        descriptor,
    );
    assert_eq!(records.len(), 2);
    assert!(records.iter().all(|record| matches!(
        record.terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Unsupported(
            fsl_replay::UnavailabilityCause::ValueCheck {
                form: fsl_replay::value_check::ClaimForm::ScalarOperation,
                reason: fsl_replay::ValueCheckUnsupported::EvaluationRefused,
            }
        ))
    )));
    assert_no_solver_launch(&captured);
}

#[trace("FR-058-AC-2")]
#[test]
fn source_guard_above_two_to_the_hundred_remains_in_the_query() {
    const LARGE_GUARD: &str = "1267650600228229401496703205377";
    let body = format!("if b > {LARGE_GUARD} then a div b else 0");
    let (records, captured) = run_with_fake_solver(&body, "qsl-3125-large-guard", b"unsat\n", None);
    assert!(matches!(
        records[0].terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Proved { .. })
    ));
    let bytes = captured_bytes(&captured_paths(&captured)).remove(0);
    assert!(String::from_utf8_lossy(&bytes).contains(LARGE_GUARD));
}

#[trace("FR-058-AC-4")]
#[test]
fn large_reordered_model_replays_and_nonreproducing_model_stays_inconclusive() {
    let (package, occurrence) = checked_division_source(
        "qsl-3125-reordered-large-model",
        "if b = 0 then a div b else 0",
    );
    let target = selected_target(&package, "quotient", &occurrence);
    let item = scalar_provider_item(RequestIndex::new(0), &package, &occurrence, target);
    let refuted_capture = Arc::new(Mutex::new(Vec::new()));
    let refuted = run_provider_for_items(
        vec![item],
        fixture_solver(
            "reordered-large-model",
            b"sat\n((p1 0) (p0 1267650600228229401496703205377))\n",
            &refuted_capture,
        ),
        None,
        fsl_replay::CertificationPolicy::AdmitAny,
    );
    assert!(matches!(
        refuted[0].terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Refuted)
    ));
    let counterexample = refuted[0]
        .value_check
        .as_deref()
        .expect("the genuine provider result retains its reproduced assignment");
    assert_eq!(refuted[0].claim.as_ref(), Some(&counterexample.claim));
    let [fsl_replay::Value::Integer(numerator), fsl_replay::Value::Integer(divisor)] =
        counterexample.reproduced.assignment()
    else {
        panic!("the scalar model retains two exact integer assignments");
    };
    let (bounds, storage) = scalar_provider_owners(&Cancel::new());
    assert_eq!(
        numerator
            .to_decimal_text(&bounds, &storage)
            .expect("the exact numerator renders within bounds")
            .as_str(),
        "1267650600228229401496703205377"
    );
    assert!(divisor.is_zero());
    let mut evaluation = evaluation_context(&bounds);
    let replay_target = ValueTarget::select(
        &package,
        "quotient",
        refuted[0]
            .claim
            .as_ref()
            .expect("the original selected claim is retained"),
        &bounds,
        &storage,
    )
    .expect("the retained claim selects without a solver provider");
    let replayed = replay_target
        .replay(
            counterexample.reproduced.assignment(),
            counterexample.reproduced.violation(),
            &mut evaluation,
        )
        .expect("saved FSL assignment and violation replay offline")
        .expect("offline replay reaches its verdict within the original limits");
    assert!(replayed.is_some_and(|found| {
        let same_assignment = match (found.assignment(), counterexample.reproduced.assignment()) {
            (
                [
                    fsl_replay::Value::Integer(found_numerator),
                    fsl_replay::Value::Integer(found_divisor),
                ],
                [
                    fsl_replay::Value::Integer(expected_numerator),
                    fsl_replay::Value::Integer(expected_divisor),
                ],
            ) => found_numerator == expected_numerator && found_divisor == expected_divisor,
            _ => false,
        };
        same_assignment && found.violation() == counterexample.reproduced.violation()
    }));
    let _ = captured_bytes(&captured_paths(&refuted_capture));

    let (holding, holding_capture) = run_with_fake_solver(
        "if b = 0 then a div b else 0",
        "qsl-3125-replay-holds",
        b"sat\n((p0 7) (p1 2))\n",
        None,
    );
    assert!(matches!(
        holding[0].terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Inconclusive(_))
    ));
    let _ = captured_bytes(&captured_paths(&holding_capture));
}

#[trace("FR-058-AC-4")]
#[test]
fn missing_nonintegral_and_duplicate_models_remain_inconclusive_through_provider() {
    let cases = [
        (
            "sat\n",
            fsl_analyze::provider::ScalarSmtModelFailure::MissingModel,
        ),
        (
            "sat\n((p0 7/2) (p1 0))\n",
            fsl_analyze::provider::ScalarSmtModelFailure::NonIntegralValue,
        ),
        (
            "sat\n((p0 7) (p0 8) (p1 0))\n",
            fsl_analyze::provider::ScalarSmtModelFailure::DuplicateParameter,
        ),
    ];
    for (case, (stdout, expected)) in cases.into_iter().enumerate() {
        let package_name = format!("qsl-3125-model-control-{case}");
        let (settlement, captured, _, _) = probe_scalar_settlement(
            &package_name,
            "if b = 0 then a div b else 0",
            stdout.as_bytes(),
            None,
            false,
            cg::smt::ProcessLimits {
                input_bytes: NonZeroUsize::new(1 << 20).expect("input bound is positive"),
                wall_clock: FIXTURE_WALL_CLOCK,
                output_bytes: NonZeroUsize::new(1 << 20).expect("output bound is positive"),
                memory_bytes: None,
            },
            Cancel::new(),
        );
        assert!(matches!(
            settlement,
            fsl_analyze::provider::ScalarQuerySettlement::Inconclusive {
                cause: fsl_analyze::provider::ScalarQueryInconclusiveCause::Model(found),
                ..
            } if found == expected
        ));
        let _ = captured_bytes(&captured_paths(&captured));
    }
}

#[trace("FR-058-AC-5")]
#[test]
fn unknown_solver_status_stays_inconclusive() {
    let (settlement, captured, invocations, _) = probe_scalar_settlement(
        "qsl-3125-unknown-status",
        "if b != 0 then a div b else 0",
        b"unknown\n",
        None,
        false,
        cg::smt::ProcessLimits {
            input_bytes: NonZeroUsize::new(1 << 20).expect("input bound is positive"),
            wall_clock: FIXTURE_WALL_CLOCK,
            output_bytes: NonZeroUsize::new(1 << 20).expect("output bound is positive"),
            memory_bytes: None,
        },
        Cancel::new(),
    );
    assert!(matches!(
        settlement,
        fsl_analyze::provider::ScalarQuerySettlement::Inconclusive {
            cause: fsl_analyze::provider::ScalarQueryInconclusiveCause::Solver(
                fsl_replay::SolverStatus::Unknown
            ),
            z3: None,
        }
    ));
    let paths = captured_paths(&captured);
    let bytes = captured_bytes(&paths);
    let invocations = invocations
        .lock()
        .expect("invocation log lock is not poisoned");
    assert_eq!(invocations.len(), 1);
    assert_eq!(first_captured_query(&bytes[0]), invocations[0].1);
}

#[trace("FR-058-AC-5")]
#[test]
fn absent_or_contradictory_solver_status_never_settles() {
    for (case, stdout) in [
        ("absent", b"".as_slice()),
        ("contradictory", b"sat\nunsat\n"),
    ] {
        let (settlement, captured, invocations, _) = probe_scalar_settlement(
            &format!("qsl-3125-status-{case}"),
            "if b != 0 then a div b else 0",
            stdout,
            None,
            false,
            cg::smt::ProcessLimits {
                input_bytes: NonZeroUsize::new(1 << 20).expect("input bound is positive"),
                wall_clock: FIXTURE_WALL_CLOCK,
                output_bytes: NonZeroUsize::new(1 << 20).expect("output bound is positive"),
                memory_bytes: None,
            },
            Cancel::new(),
        );
        assert!(matches!(
            settlement,
            fsl_analyze::provider::ScalarQuerySettlement::Inconclusive {
                cause: fsl_analyze::provider::ScalarQueryInconclusiveCause::Solver(
                    fsl_replay::SolverStatus::MalformedResponse
                ),
                z3: None,
            }
        ));
        let paths = captured_paths(&captured);
        let bytes = captured_bytes(&paths);
        let invocations = invocations
            .lock()
            .expect("invocation log lock is not poisoned");
        assert_eq!(paths.len(), 1);
        assert_eq!(invocations.len(), 1);
        assert_eq!(first_captured_query(&bytes[0]), invocations[0].1);
    }
}

#[trace("FR-058-AC-5")]
#[test]
fn input_stop_and_cancellation_keep_typed_scalar_causes() {
    let limits = cg::smt::ProcessLimits {
        input_bytes: NonZeroUsize::new(1).expect("input bound is positive"),
        wall_clock: FIXTURE_WALL_CLOCK,
        output_bytes: NonZeroUsize::new(1 << 20).expect("output bound is positive"),
        memory_bytes: None,
    };
    let (input_stop, captured, _, _) = probe_scalar_settlement(
        "qsl-3125-input-stop",
        "if b != 0 then a div b else 0",
        b"unsat\n",
        None,
        false,
        limits,
        Cancel::new(),
    );
    assert!(matches!(
        input_stop,
        fsl_analyze::provider::ScalarQuerySettlement::Inconclusive {
            cause: fsl_analyze::provider::ScalarQueryInconclusiveCause::Solver(
                fsl_replay::SolverStatus::StoppedAtInputLimit
            ),
            z3: None,
        }
    ));
    assert_no_solver_launch(&captured);

    let mut output = b"unsat\n".to_vec();
    output.extend([b'x'; 128]);
    let (output_stop, captured, _, _) = probe_scalar_settlement(
        "qsl-3125-output-stop",
        "if b != 0 then a div b else 0",
        &output,
        None,
        false,
        cg::smt::ProcessLimits {
            input_bytes: NonZeroUsize::new(1 << 20).expect("input bound is positive"),
            wall_clock: FIXTURE_WALL_CLOCK,
            // Fund both version observations, then exhaust capture in the query.
            output_bytes: NonZeroUsize::new(64).expect("capture bound is positive"),
            memory_bytes: None,
        },
        Cancel::new(),
    );
    assert!(matches!(
        output_stop,
        fsl_analyze::provider::ScalarQuerySettlement::Inconclusive {
            cause: fsl_analyze::provider::ScalarQueryInconclusiveCause::Solver(
                fsl_replay::SolverStatus::StoppedAtOutputLimit
            ),
            z3: None,
        }
    ));
    assert!(!captured_bytes(&captured_paths(&captured))[0].is_empty());

    let cancel = Cancel::new();
    cancel.cancel(filament_exact::CancelCause::Requested);
    let (package, occurrence) =
        checked_division_source("qsl-3125-pre-cancelled", "if b != 0 then a div b else 0");
    let target = selected_target(&package, "quotient", &occurrence);
    let item = scalar_provider_item(RequestIndex::new(0), &package, &occurrence, target);
    let captured = Arc::new(Mutex::new(Vec::new()));
    let records = run_provider_for_items_with_cancel(
        vec![item],
        fixture_solver("pre-cancelled", b"unsat\n", &captured),
        None,
        fsl_replay::CertificationPolicy::AdmitAny,
        cancel,
    );
    assert_eq!(
        records[0]
            .terminal()
            .and_then(|terminal| terminal.value().incomplete_cause())
            .and_then(crate::cancel_source),
        Some(filament_exact::CancelCause::Requested)
    );

    assert_no_solver_launch(&captured);
}

#[trace("FR-058-AC-5")]
#[test]
fn wall_clock_stop_is_typed() {
    let (settlement, captured, _, _) = probe_scalar_settlement(
        "qsl-3125-wall-clock-stop",
        "if b != 0 then a div b else 0",
        b"__qsl3125_wall_clock_stop__",
        None,
        false,
        cg::smt::ProcessLimits {
            input_bytes: NonZeroUsize::new(1 << 20).expect("input bound is positive"),
            wall_clock: Duration::from_secs(8),
            output_bytes: NonZeroUsize::new(1 << 20).expect("output bound is positive"),
            memory_bytes: None,
        },
        Cancel::new(),
    );
    assert!(matches!(
        settlement,
        fsl_analyze::provider::ScalarQuerySettlement::Inconclusive {
            cause: fsl_analyze::provider::ScalarQueryInconclusiveCause::Solver(
                fsl_replay::SolverStatus::StoppedAtWallClockLimit
            ),
            z3: None,
        }
    ));
    assert!(!captured_bytes(&captured_paths(&captured))[0].is_empty());
}

#[trace("FR-058-AC-5")]
#[ignore = "make live-solver-memory-test requires hard host process-group memory enforcement"]
#[test]
fn memory_stop_is_typed_for_a_live_solver_child() {
    let (settlement, captured, _, _) = probe_scalar_settlement(
        "qsl-3125-memory-stop",
        "if b != 0 then a div b else 0",
        b"__qsl3125_memory_stop__",
        None,
        false,
        cg::smt::ProcessLimits {
            input_bytes: NonZeroUsize::new(1 << 20).expect("input bound is positive"),
            wall_clock: FIXTURE_WALL_CLOCK,
            output_bytes: NonZeroUsize::new(1 << 20).expect("output bound is positive"),
            memory_bytes: NonZeroU64::new(16 << 20),
        },
        Cancel::new(),
    );
    assert!(matches!(
        settlement,
        fsl_analyze::provider::ScalarQuerySettlement::Inconclusive {
            cause: fsl_analyze::provider::ScalarQueryInconclusiveCause::Solver(
                fsl_replay::SolverStatus::StoppedAtMemoryLimit
            ),
            z3: None,
        }
    ));
    let _ = captured_bytes(&captured_paths(&captured));
}

#[trace("FR-058-AC-5")]
#[test]
fn cancellation_after_query_dispatch_terminates_the_solver_child() {
    let (package, claim) = checked_division_source(
        "qsl-3125-cancel-after-launch",
        "if b != 0 then a div b else 0",
    );
    let target = selected_target(&package, "quotient", &claim);
    let item = scalar_provider_item(RequestIndex::new(0), &package, &claim, target);
    let captured = Arc::new(Mutex::new(Vec::new()));
    let primary = fixture_solver(
        "settlement-probe",
        b"__qsl3125_cancellation_stop__",
        &captured,
    );
    let cancel = Cancel::new();
    let cancel_after_launch = cancel.clone();
    let capture_for_watcher = Arc::clone(&captured);
    let watcher = std::thread::spawn(move || {
        let deadline = Instant::now() + FIXTURE_WALL_CLOCK;
        while Instant::now() < deadline {
            let marker_seen = captured_paths(&capture_for_watcher).iter().any(|path| {
                std::fs::read(path).is_ok_and(|bytes| {
                    bytes
                        .windows(b"--qsl3125-run--".len())
                        .any(|window| window == b"--qsl3125-run--")
                })
            });
            if marker_seen {
                cancel_after_launch.cancel(filament_exact::CancelCause::Requested);
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the fake solver did not start and write its dispatch marker");
    });
    let (settlement, _, _, record) = probe_scalar_settlement_with_solver(
        item,
        primary,
        None,
        cg::smt::ProcessLimits {
            input_bytes: NonZeroUsize::new(1 << 20).expect("input bound is positive"),
            wall_clock: FIXTURE_WALL_CLOCK,
            output_bytes: NonZeroUsize::new(1 << 20).expect("output bound is positive"),
            memory_bytes: None,
        },
        cancel,
        Arc::clone(&captured),
    );
    watcher
        .join()
        .expect("the cancellation watcher observed launch");
    assert!(matches!(
        settlement,
        fsl_analyze::provider::ScalarQuerySettlement::Inconclusive {
            cause: fsl_analyze::provider::ScalarQueryInconclusiveCause::Cancelled(
                filament_exact::CancelCause::Requested
            ),
            z3: None,
        }
    ));
    assert_eq!(
        record
            .terminal()
            .and_then(|terminal| terminal.value().incomplete_cause())
            .and_then(crate::cancel_source),
        Some(filament_exact::CancelCause::Requested)
    );

    let paths = captured_paths(&captured);
    assert_eq!(paths.len(), 1);
    let lease_path = paths[0].with_extension("lease");
    let lease = std::fs::OpenOptions::new()
        .write(true)
        .open(&lease_path)
        .expect("the descendant held a lease before recording dispatch");
    lease
        .try_lock()
        .expect("the canceled process group released the descendant's lease");
    let bytes = std::fs::read(&paths[0]).expect("the child capture remains inspectable");
    let expiry = b"--qsl3125-descendant-expired--";
    assert!(
        !bytes.windows(expiry.len()).any(|window| window == expiry),
        "the descendant must be killed rather than reach its fallback timeout"
    );
    drop(lease);
    std::fs::remove_file(lease_path).expect("the descendant lease file is removed");
    std::fs::remove_file(&paths[0]).expect("the captured query file is removed");
}

#[trace("FR-058-AC-5")]
#[test]
fn z3_uses_the_remaining_request_deadline_after_the_primary_run() {
    let (package, claim) = checked_division_source(
        "qsl-3125-shared-request-deadline",
        "if b != 0 then a div b else 0",
    );
    let target = selected_target(&package, "quotient", &claim);
    let item = scalar_provider_item(RequestIndex::new(0), &package, &claim, target);
    let captured = Arc::new(Mutex::new(Vec::new()));
    let mut options = fsl_analyze::provider::ProviderOptions::default();
    // The 13-second primary and 40-second alternate can finish individually.
    // Both version checks and both queries share the 50-second request deadline.
    options.provider_limits.deadline_ms = 50_000;
    let record = run_provider_for_items_with_descriptor_cancel_and_options(
        vec![item],
        fixture_solver(
            "shared-deadline-primary",
            b"__qsl3125_primary_delay__",
            &captured,
        ),
        Some(fixture_solver(
            "shared-deadline-z3",
            b"__qsl3125_z3_delay__",
            &captured,
        )),
        fsl_replay::CertificationPolicy::AdmitAny,
        scalar_provider_descriptor(),
        Cancel::new(),
        options,
        Duration::from_secs(60),
    )
    .remove(0);
    assert!(
        matches!(
            record
                .terminal()
                .and_then(|terminal| terminal.value().incomplete_cause()),
            Some(fsl_replay::IncompleteCause::TimedOut)
        ),
        "{:?}",
        record.terminal().map(|terminal| terminal.value())
    );
    let paths = captured_paths(&captured);
    assert_eq!(paths.len(), 2);
    let queries = captured_bytes(&paths);
    assert!(!queries[0].is_empty(), "the primary query started");
    assert!(!queries[1].is_empty(), "Z3 started with the remaining time");
    assert_eq!(
        first_captured_query(&queries[1]),
        first_captured_query(&queries[0])
    );
    let completed = b"--qsl3125-completed--\n";
    assert!(
        queries[0].ends_with(completed),
        "the primary query completed"
    );
    assert!(
        !queries[1].ends_with(completed),
        "Z3 stopped during the query"
    );
}

#[trace("FR-058-AC-5")]
#[test]
fn missing_cvc5_is_unavailable_and_does_not_prove_or_refute() {
    let (package, occurrence) =
        checked_division_source("qsl-3125-missing-cvc5", "if b != 0 then a div b else 0");
    let target = selected_target(&package, "quotient", &occurrence);
    let item = scalar_provider_item(RequestIndex::new(0), &package, &occurrence, target);
    let captured = Arc::new(Mutex::new(Vec::new()));
    let mut primary = fixture_solver("missing-primary", b"unsat\n", &captured);
    primary.executable = PathBuf::from("/qsl3125-no-such-solver");
    let records = run_provider_for_items(
        vec![item],
        primary,
        None,
        fsl_replay::CertificationPolicy::AdmitAny,
    );
    let terminal = records[0]
        .terminal()
        .expect("missing cvc5 settles unavailable");
    assert!(
        matches!(
            terminal.value(),
            fsl_replay::TerminalValue::Unsupported(fsl_replay::UnavailabilityCause::Disposition)
        ),
        "{:?}",
        terminal.value()
    );
    assert!(!terminal.settled_by_disposition());
    assert_eq!(
        terminal
            .diagnostic()
            .expect("typed tool diagnostic")
            .cause(),
        "tool-unavailable"
    );
    assert_eq!(
        terminal
            .diagnostic_detail()
            .expect("tool diagnostic detail")["absent"],
        "cvc5"
    );
    assert!(captured_bytes(&captured_paths(&captured))
        .iter()
        .all(Vec::is_empty));
}

#[trace("FR-058-AC-6")]
#[test]
fn missing_z3_tool_keeps_primary_proof_with_absent_cross_check_warning() {
    let (package, occurrence) =
        checked_division_source("qsl-3125-missing-z3", "if b != 0 then a div b else 0");
    let target = selected_target(&package, "quotient", &occurrence);
    let item = scalar_provider_item(RequestIndex::new(0), &package, &occurrence, target);
    let captured = Arc::new(Mutex::new(Vec::new()));
    let primary = fixture_solver("missing-z3-primary", b"unsat\n", &captured);
    let mut z3 = fixture_solver("missing-z3-z3", b"unsat\n", &captured);
    z3.executable = PathBuf::from("/qsl3125-no-such-z3");
    let record = run_provider_for_items(
        vec![item],
        primary,
        Some(z3),
        fsl_replay::CertificationPolicy::AdmitAny,
    )
    .remove(0);
    let terminal = record.terminal().expect("the primary unsat result settles");
    assert!(matches!(
        terminal.value(),
        fsl_replay::TerminalValue::Proved { .. }
    ));
    assert!(terminal.warnings().any(|warning| matches!(
        warning,
        fsl_replay::RecordedWarning::CrossCheckAbsent { tool } if tool == "z3"
    )));

    let target = selected_target(&package, "quotient", &occurrence);
    let item = scalar_provider_item(RequestIndex::new(0), &package, &occurrence, target);
    let record = run_provider_for_items(
        vec![item],
        fixture_solver("unconfigured-z3-primary", b"unsat\n", &captured),
        None,
        fsl_replay::CertificationPolicy::AdmitAny,
    )
    .remove(0);
    assert!(record
        .terminal()
        .expect("unconfigured Z3 does not block the primary proof")
        .warnings()
        .any(|warning| matches!(
            warning,
            fsl_replay::RecordedWarning::CrossCheckAbsent { tool } if tool == "z3"
        )));
}

#[trace("FR-058-AC-6")]
#[test]
fn z3_disagreement_is_inconclusive_and_agreement_retains_the_primary_result() {
    let (disagreement, disagreement_capture) = run_with_fake_solver(
        "if b != 0 then a div b else 0",
        "qsl-3125-z3-disagreement",
        b"unsat\n",
        Some(b"sat\n"),
    );
    assert!(matches!(
        disagreement[0].terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Inconclusive(_))
    ));
    let paths = captured_paths(&disagreement_capture);
    assert_eq!(paths.len(), 2);
    let query_bytes = captured_bytes(&paths);
    assert_eq!(
        first_captured_query(&query_bytes[0]),
        first_captured_query(&query_bytes[1])
    );

    let (agreement, agreement_capture) = run_with_fake_solver(
        "if b != 0 then a div b else 0",
        "qsl-3125-z3-agreement",
        b"unsat\n",
        Some(b"unsat\n"),
    );
    assert!(matches!(
        agreement[0].terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Proved { .. })
    ));
    let _ = captured_bytes(&captured_paths(&agreement_capture));
}

#[trace("FR-058-AC-6")]
#[test]
fn replay_parity_remains_inconclusive_after_a_completed_z3_run() {
    let (records, captured) = run_with_fake_solver(
        "if b != 0 then a div b else 0",
        "qsl-3125-replay-parity-z3",
        b"sat\n((p0 7) (p1 2))\n",
        Some(b"unsat\n"),
    );
    let terminal = records[0]
        .terminal()
        .expect("the completed scalar evidence has a terminal record");
    assert!(matches!(
        terminal.value(),
        fsl_replay::TerminalValue::Inconclusive(fsl_replay::InconclusiveCause::ReplayParity(_))
    ));
    assert!(terminal.cross_check().is_none());
    let paths = captured_paths(&captured);
    assert_eq!(paths.len(), 2);
    let query_bytes = captured_bytes(&paths);
    assert_eq!(
        first_captured_query(&query_bytes[0]),
        first_captured_query(&query_bytes[1]),
        "completed Z3 receives the exact query that produced the non-replaying model"
    );
}

#[trace("FR-058-AC-6")]
#[test]
fn fsl_owner_cross_check_table_preserves_primary_settlement_rules() {
    let cases = [
        ("unsat\n".as_bytes(), "unsat\n".as_bytes()),
        ("unsat\n".as_bytes(), "sat\n".as_bytes()),
        ("unsat\n".as_bytes(), "unknown\n".as_bytes()),
        ("sat\n((p0 7) (p1 0))\n".as_bytes(), "sat\n".as_bytes()),
        ("sat\n((p0 7) (p1 0))\n".as_bytes(), "unsat\n".as_bytes()),
        ("sat\n((p0 7) (p1 0))\n".as_bytes(), "unknown\n".as_bytes()),
        ("unknown\n".as_bytes(), "sat\n".as_bytes()),
        ("unknown\n".as_bytes(), "unsat\n".as_bytes()),
        ("unknown\n".as_bytes(), "unknown\n".as_bytes()),
    ];
    for (case, (primary, z3)) in cases.into_iter().enumerate() {
        let body = if primary.starts_with(b"sat") {
            "if b = 0 then a div b else 0"
        } else {
            "if b != 0 then a div b else 0"
        };
        let (settlement, captured, invocations, record) = probe_scalar_settlement(
            &format!("qsl-3125-cross-check-table-{case}"),
            body,
            primary,
            Some(z3),
            false,
            cg::smt::ProcessLimits {
                input_bytes: NonZeroUsize::new(1 << 20).expect("input bound is positive"),
                wall_clock: FIXTURE_WALL_CLOCK,
                output_bytes: NonZeroUsize::new(1 << 20).expect("output bound is positive"),
                memory_bytes: None,
            },
            Cancel::new(),
        );
        let primary_status = if primary.starts_with(b"unsat") {
            fsl_replay::SolverStatus::Unsat
        } else if primary.starts_with(b"sat") {
            fsl_replay::SolverStatus::Sat
        } else {
            fsl_replay::SolverStatus::Unknown
        };
        let z3_status = if z3.starts_with(b"unsat") {
            fsl_replay::SolverStatus::Unsat
        } else if z3.starts_with(b"sat") {
            fsl_replay::SolverStatus::Sat
        } else {
            fsl_replay::SolverStatus::Unknown
        };
        match (&settlement, primary_status) {
            (
                fsl_analyze::provider::ScalarQuerySettlement::Proved { z3: Some(found) },
                fsl_replay::SolverStatus::Unsat,
            ) if *found == z3_status => {}
            (
                fsl_analyze::provider::ScalarQuerySettlement::Refuted {
                    z3: Some(found), ..
                },
                fsl_replay::SolverStatus::Sat,
            ) if *found == z3_status => {}
            (
                fsl_analyze::provider::ScalarQuerySettlement::Inconclusive {
                    cause: fsl_analyze::provider::ScalarQueryInconclusiveCause::Solver(found),
                    z3: Some(found_z3),
                },
                fsl_replay::SolverStatus::Unknown,
            ) if *found == fsl_replay::SolverStatus::Unknown && *found_z3 == z3_status => {}
            other => panic!("scalar settlement retains primary and Z3 statuses: {other:?}"),
        }
        if primary_status == z3_status && primary_status != fsl_replay::SolverStatus::Unknown {
            assert!(
                matches!(
                    record.terminal().map(|terminal| terminal.value()),
                    Some(fsl_replay::TerminalValue::Proved { .. })
                        if primary_status == fsl_replay::SolverStatus::Unsat
                ) || matches!(
                    record.terminal().map(|terminal| terminal.value()),
                    Some(fsl_replay::TerminalValue::Refuted)
                        if primary_status == fsl_replay::SolverStatus::Sat
                )
            );
            if primary_status == fsl_replay::SolverStatus::Unsat {
                assert!(matches!(
                    record.terminal().and_then(|terminal| terminal.cross_check()),
                    Some(fsl_replay::CrossCheck {
                        tool,
                        verdict: fsl_replay::CrossCheckVerdict::Proved,
                    }) if tool == "z3"
                ));
            }
        } else if primary_status == fsl_replay::SolverStatus::Unknown
            && z3_status == fsl_replay::SolverStatus::Unknown
        {
            assert!(matches!(
                record.terminal().map(|terminal| terminal.value()),
                Some(fsl_replay::TerminalValue::Inconclusive(_))
            ));
        } else {
            assert!(matches!(
                record.terminal().map(|terminal| terminal.value()),
                Some(fsl_replay::TerminalValue::Inconclusive(
                    fsl_replay::InconclusiveCause::CrossCheckDisagreement {
                        tool,
                        primary: found_primary,
                        cross_check: found_cross_check,
                    }
                )) if tool == "z3"
                    && *found_primary == match primary_status {
                        fsl_replay::SolverStatus::Unsat => fsl_replay::CrossCheckVerdict::Proved,
                        fsl_replay::SolverStatus::Sat => fsl_replay::CrossCheckVerdict::Refuted,
                        _ => fsl_replay::CrossCheckVerdict::Inconclusive,
                    }
                    && *found_cross_check == match z3_status {
                        fsl_replay::SolverStatus::Unsat => fsl_replay::CrossCheckVerdict::Proved,
                        fsl_replay::SolverStatus::Sat => fsl_replay::CrossCheckVerdict::Refuted,
                        _ => fsl_replay::CrossCheckVerdict::Inconclusive,
                    }
            ));
        }
        let paths = captured_paths(&captured);
        assert_eq!(paths.len(), 2);
        let queries = captured_bytes(&paths);
        assert_eq!(
            first_captured_query(&queries[0]),
            first_captured_query(&queries[1]),
            "both solvers receive the same FSL query"
        );
        let attempts = invocations
            .lock()
            .expect("invocation log lock is not poisoned");
        assert_eq!(attempts.len(), 2);
        assert_ne!(attempts[0].0, attempts[1].0);
        assert_eq!(attempts[0].1, attempts[1].1);
    }
}

#[trace("FR-058-AC-6")]
#[test]
fn fsl_owner_non_success_primary_is_not_rescued_by_z3() {
    for (case, primary, nonzero_exit, primary_status, z3, z3_status) in [
        (
            "malformed-proved",
            b"error\n".as_slice(),
            false,
            fsl_replay::SolverStatus::MalformedResponse,
            b"unsat\n".as_slice(),
            fsl_replay::SolverStatus::Unsat,
        ),
        (
            "malformed-refuted",
            b"error\n",
            false,
            fsl_replay::SolverStatus::MalformedResponse,
            b"sat\n",
            fsl_replay::SolverStatus::Sat,
        ),
        (
            "malformed-inconclusive",
            b"error\n",
            false,
            fsl_replay::SolverStatus::MalformedResponse,
            b"unknown\n",
            fsl_replay::SolverStatus::Unknown,
        ),
        (
            "failed-proved",
            b"unsat\n",
            true,
            fsl_replay::SolverStatus::ProcessFailed,
            b"unsat\n",
            fsl_replay::SolverStatus::Unsat,
        ),
        (
            "failed-refuted",
            b"unsat\n",
            true,
            fsl_replay::SolverStatus::ProcessFailed,
            b"sat\n",
            fsl_replay::SolverStatus::Sat,
        ),
        (
            "failed-inconclusive",
            b"unsat\n",
            true,
            fsl_replay::SolverStatus::ProcessFailed,
            b"unknown\n",
            fsl_replay::SolverStatus::Unknown,
        ),
    ] {
        let (settlement, captured, invocations, record) = probe_scalar_settlement(
            &format!("qsl-3125-malformed-primary-{case}"),
            "if b != 0 then a div b else 0",
            primary,
            Some(z3),
            nonzero_exit,
            cg::smt::ProcessLimits {
                input_bytes: NonZeroUsize::new(1 << 20).expect("input bound is positive"),
                wall_clock: FIXTURE_WALL_CLOCK,
                output_bytes: NonZeroUsize::new(1 << 20).expect("output bound is positive"),
                memory_bytes: None,
            },
            Cancel::new(),
        );
        assert!(matches!(
            settlement,
            fsl_analyze::provider::ScalarQuerySettlement::Inconclusive {
                cause: fsl_analyze::provider::ScalarQueryInconclusiveCause::Solver(
                    found_primary_status
                ),
                z3: Some(found),
            } if found_primary_status == primary_status && found == z3_status
        ));
        if primary_status == fsl_replay::SolverStatus::ProcessFailed {
            let terminal = record
                .terminal()
                .expect("failed solver has a terminal record");
            assert!(matches!(
                terminal.value(),
                fsl_replay::TerminalValue::ToolFailed(fsl_replay::ToolFailure::Crash)
            ));
            assert!(terminal.cross_check().is_none());
        } else {
            let terminal = record
                .terminal()
                .expect("malformed primary solver has a terminal record");
            assert!(matches!(
                terminal.value(),
                fsl_replay::TerminalValue::Inconclusive(_)
            ));
            assert!(terminal.cross_check().is_none());
        }
        let paths = captured_paths(&captured);
        assert_eq!(paths.len(), 2);
        let _ = captured_bytes(&paths);
        let attempts = invocations
            .lock()
            .expect("invocation log lock is not poisoned");
        assert_eq!(attempts.len(), 2);
        assert_ne!(attempts[0].0, attempts[1].0);
        assert_eq!(attempts[0].1, attempts[1].1);
    }

    let (package, claim) =
        checked_division_source("qsl-5002-failed-primary", "if b != 0 then a div b else 0");
    let target = selected_target(&package, "quotient", &claim);
    let item = scalar_provider_item(RequestIndex::new(0), &package, &claim, target);
    let captured = Arc::new(Mutex::new(Vec::new()));
    let records = run_provider_for_items(
        vec![item],
        fixture_solver_nonzero_exit("failed-primary", b"unsat\n", &captured),
        Some(fixture_solver("failed-primary-z3", b"unsat\n", &captured)),
        fsl_replay::CertificationPolicy::AdmitAny,
    );
    let terminal = records[0].terminal().expect("the failed primary settles");
    assert!(
        matches!(
            terminal.value(),
            fsl_replay::TerminalValue::ToolFailed(fsl_replay::ToolFailure::Crash)
        ),
        "{:?}",
        terminal.value()
    );
    assert!(terminal.cross_check().is_none());
    let tool = records[0]
        .accounting
        .as_ref()
        .as_ref()
        .expect("the failed item retains its accounting")
        .cross_check_tool()
        .expect("the started alternate retains its checked identity");
    assert_eq!((tool.name(), tool.version()), ("z3", "4.16.0"));
    let queries = captured_bytes(&captured_paths(&captured));
    assert!(!queries[0].is_empty(), "the primary ran");
    assert_eq!(queries[1], queries[0], "Z3 ran the exact same query");
}

#[trace("FR-058-AC-7")]
#[test]
fn uncertified_unsat_is_not_accepted_by_require_certified() {
    let (records, captured) = run_fake_source(
        "function quotient using v(a: Integer, b: Integer): Integer pure { if b != 0 then a div b else 0 }\n",
        "qsl-3125-require-certified",
        &["quotient"],
        b"unsat\n",
        Some(b"unsat\n"),
        fsl_replay::CertificationPolicy::RequireCertified,
    );
    let terminal = records[0].terminal().expect("the solver results settled");
    let fsl_replay::TerminalValue::Inconclusive(
        fsl_replay::InconclusiveCause::RetainedProofNotCertified(proof),
    ) = terminal.value()
    else {
        panic!(
            "the policy must withhold the retained proof: {:?}",
            terminal.value()
        );
    };
    assert_eq!(
        proof.certification(),
        fsl_replay::Certification::Uncertified
    );
    assert!(matches!(
        terminal.cross_check(),
        Some(fsl_replay::CrossCheck {
            tool,
            verdict: fsl_replay::CrossCheckVerdict::Proved,
        }) if tool == "z3"
    ));
    let paths = captured_paths(&captured);
    let [primary, alternate] = paths.as_slice() else {
        panic!("the test selects a primary and alternate fixture");
    };
    assert_eq!(launch_receipts(primary), b"cvc5 probe\ncvc5 probe\nquery\n");
    assert_eq!(launch_receipts(alternate), b"z3 probe\nz3 probe\nquery\n");
    let queries = captured_bytes(&paths);
    assert!(!first_captured_query(&queries[0]).is_empty());
    assert_eq!(
        queries[0], queries[1],
        "both solvers received the exact same query"
    );
}
