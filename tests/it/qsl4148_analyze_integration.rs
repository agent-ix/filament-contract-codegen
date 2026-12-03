//! Codegen-to-analyzer integration checks whose implementation belongs to
//! Codegen but whose observable disposition is settled by FSL.

use filament_contract_codegen as cg;
use filament_semantic_value::checking::{CheckMode, CheckingLimits};
use fsl_analyze::analyze::{analyze_items, value_item, DispositionKind, Engines, Settlement};
use fsl_analyze::value_check::ValueRequest;
use fsl_foundation::{BackendId, RequestIndex, SourceIdentity};
use fsl_package::CheckedPackage;
use fsl_replay::value_check::ValueTarget;
use fsl_route::{BackendDescriptor, Candidate, ManifestMembers, ProviderOrigin, Registry};
use ix_trace_rs::trace;

const BACKEND: &str = "qsl4148-kani";

fn package_with_integer_division() -> CheckedPackage {
    let text = "language \"ix:native\" edition \"1-draft\";\n\
         profile v = \"filament.value.complete/v1\";\n\
         function quotient using v(a: Integer, b: Integer): Integer pure {\
             if b != 0 then a div b else 0 }\n";
    let parsed = fsl_cst::parse(
        &fsl_cst::ParserContext::new(),
        SourceIdentity::new("qsl-4148", "division-bound"),
        "division-bound.native",
        text.as_bytes(),
        fsl_cst::Limits::default(),
    )
    .expect("the division source parses");
    let unit = fsl_forms::build_unit(&parsed).expect("the division unit builds");
    let mut declarations = fsl_semantics::check::PackageDeclarations::assemble(
        parsed.source().reference().clone(),
        "qsl-4148-division".to_owned(),
        unit,
        Vec::new(),
        Vec::new(),
    )
    .expect("the package declarations assemble");
    declarations.integer_division = Some(
        fsl_semantics::value::admit_integer_division(
            &[fsl_semantics::value::DefinitionRole::IntegerDivisionEuclidean.reference()],
            None,
        )
        .expect("the Euclidean division declaration is admitted"),
    );
    let graph = declarations
        .check(
            CheckMode::Linked,
            CheckingLimits::default(),
            &fsl_eval::value::S6aRewardEvaluator,
        )
        .expect("the source forms a checked package");
    CheckedPackage::link(graph)
}

fn descriptor() -> BackendDescriptor {
    fsl_route::descriptor_from_manifest(
        Candidate::new(BackendId::new(BACKEND)),
        ProviderOrigin::Linked,
        [
            (Some("value-validity"), Some("bounded")),
            (Some("value-validity"), Some("unbounded")),
        ],
        ManifestMembers {
            domains: Some(&["integer"]),
            fairness_kinds: None,
            evidence_kinds: None,
            memory_models: None,
            reductions: None,
        },
    )
    .expect("the Codegen backend descriptor is valid")
}

fn codegen_descriptor(descriptor: &BackendDescriptor) -> cg::BackendDescriptor {
    cg::BackendDescriptor {
        identity: descriptor.id().as_str().to_owned(),
        advertised: descriptor
            .advertises()
            .map(|(kind, mode)| {
                assert_eq!(kind, fsl_semantics::check::Capability::ValueValidity);
                (
                    cg::CapabilityKind::ValueValidity,
                    match mode {
                        fsl_route::Mode::Bounded => cg::Mode::Bounded,
                        fsl_route::Mode::Unbounded => cg::Mode::Unbounded,
                    },
                )
            })
            .collect(),
        origin: cg::ProviderOrigin::Linked,
        domains: descriptor.domains().cloned(),
        bounds: descriptor.max_cases().map(|bound| {
            std::collections::BTreeMap::from([("max_cases".to_owned(), bound.get())])
        }),
        profile: cg::BackendProfile::default(),
    }
}

#[trace("TC-1284", "FR-495-AC-7", "FSpec-TC-192")]
#[test]
fn codegen_requires_bound_settles_in_fsl_without_running_the_value_arm() {
    let package = package_with_integer_division();
    let descriptor = descriptor();
    let mut registry = Registry::new();
    registry
        .register(descriptor.clone())
        .expect("one registered Codegen backend");
    let requirements = fsl_route::request::items_from_requirements(
        package.graph().requirements(),
        &registry,
        None,
    );
    let division = requirements
        .iter()
        .find(|item| item.unbounded().len() == 2)
        .expect("the division request retains both unbounded Integer inputs");
    let fsl_route::CandidateOutcome::Candidates(candidates) = division.candidates() else {
        panic!("the bounded backend is a candidate for a finite-bound request");
    };
    let [candidate] = candidates.candidates() else {
        panic!("the fixture has exactly one candidate");
    };
    let request = cg::RequestItem {
        kind: cg::RequestedKind::Known(cg::CapabilityKind::ValueValidity),
        extent: Some(cg::ExtentClassification {
            extent: cg::Mode::Unbounded,
            finite_bound_available: true,
            domains: division
                .unbounded()
                .iter()
                .map(|(domain, kind)| cg::ExtentDomain {
                    domain: domain.clone(),
                    kind: *kind,
                })
                .collect(),
            bounds: Vec::new(),
        }),
        named_backend: None,
        candidates: cg::Candidates::Set(vec![cg::Candidate {
            identity: candidate.id().as_str().to_owned(),
        }]),
        kani_form: None,
        requirements: cg::ItemRequirements::default(),
    };
    let disposition = cg::negotiate_item(&[codegen_descriptor(&descriptor)], &request)
        .expect("the actual Codegen negotiator accepts the request");
    assert!(matches!(disposition, cg::Disposition::RequiresBound { .. }));

    let occurrence = division.occurrence().clone();
    let target = ValueTarget::select(&package, "quotient", &occurrence);
    let item = value_item(
        RequestIndex::new(0),
        &package,
        &occurrence,
        target.map(|target| ValueRequest {
            target,
            max_cases: None,
            reported: None,
        }),
    )
    .disposed(fsl_route::routing::Disposition::RequiresBound, None);
    let records = analyze_items(
        &Engines::fsl().expect("the FSL analyzer engines register"),
        vec![item],
        &filament_exact::Cancel::new(),
        fsl_replay::CertificationPolicy::AdmitAny,
    );
    let Settlement::Disposed(settled) = &records[0].settlement else {
        panic!("requires-bound must stop before value evaluation");
    };
    assert_eq!(settled.kind, DispositionKind::RequiresBound);
}
