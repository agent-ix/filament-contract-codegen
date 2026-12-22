//! FSpec FR-711: one item entry settles an item on every admitted registration.
//!
//! The generic arm reads the manifest entry and the item alone, so a linked
//! engine, a process provider and a Kani backend settle the same item the same
//! way; a backend-specific arm only adds to that.

use std::collections::BTreeSet;

use filament_contract_codegen::{
    BackendProfile, Candidate, Candidates, CapabilityKind, Cause, Dynamics, EvidenceKind,
    ExtentClassification, ExtentDomain, FairnessKind, ItemRequirements, KaniRequestInput, Mode,
    NegotiationDescriptor, ObligationForm, ProviderOrigin, Reduction, RequestItem,
    RequestedEvidence, RequestedKind, Requirement, SettlementDisposition, StateGraphForm,
    negotiate_item as negotiate_item_bounded,
};
use filament_exact::PathSegment;
use fsl_replay::{DomainKey, DomainKind, NodeKey};
use fsl_route::routing::RouteDisposition;
use ix_trace_rs::trace;

fn negotiate_item(
    manifest: &[NegotiationDescriptor],
    item: &RequestItem,
) -> Result<SettlementDisposition, Box<filament_contract_codegen::EnvelopeRefusal>> {
    let mut context = filament_contract_codegen::kani::generate::context::GenerationContext::new(
        filament_exact::Bounds::new(
            filament_codegen_kani_gen::kani::abi::SCALAR_HARNESS_LIMITS,
            filament_exact::Cancel::new(),
        ),
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 65_536),
    );
    negotiate_item_bounded(&mut context, manifest, item)
}

const KIND: CapabilityKind = CapabilityKind::TemporalSatisfaction;

fn engine(
    identity: &str,
    origin: ProviderOrigin,
    modes: &[Mode],
    domains: &[DomainKind],
) -> NegotiationDescriptor {
    let domains = if domains.is_empty() {
        modes
            .contains(&Mode::Bounded)
            .then(|| BTreeSet::from([DomainKind::Integer]))
    } else {
        Some(domains.iter().copied().collect::<BTreeSet<_>>())
    };
    let backend = fsl_route::BackendDescriptor::new(
        fsl_route::Candidate::new(fsl_foundation::BackendId::new(identity)),
        origin,
        fsl_route::ProviderParty::FirstParty,
        modes.iter().map(|mode| {
            (
                fsl_semantics::check::capability_from_wire(KIND.label())
                    .expect("Codegen capability is in FSL's vocabulary"),
                *mode,
            )
        }),
        domains,
        None,
    )
    .expect("the fixture registration is valid");
    backend.into()
}

fn extent(
    mode: Mode,
    finite_bound_available: bool,
    domains: Vec<ExtentDomain>,
) -> ExtentClassification {
    ExtentClassification {
        extent: mode,
        finite_bound_available,
        domains,
        bounds: Vec::new(),
    }
}

fn item_for(backend: &str, extent: ExtentClassification) -> RequestItem {
    RequestItem {
        kind: RequestedKind::Known(KIND),
        extent: Some(extent),
        named_backend: None,
        candidates: Candidates::Set(vec![Candidate::new(fsl_foundation::BackendId::new(
            backend,
        ))]),
        kani_input: None,
        requirements: ItemRequirements::default(),
    }
}

fn settle(manifest: &[NegotiationDescriptor], item: &RequestItem) -> SettlementDisposition {
    negotiate_item(manifest, item).expect("an item over a well-formed manifest is not refused")
}

fn domain(kind: DomainKind) -> ExtentDomain {
    let bounds = filament_exact::Bounds::new(
        filament_codegen_kani_gen::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 65_536);
    ExtentDomain {
        domain: DomainKey::Node {
            node: NodeKey::construct(
                "fixture".to_owned(),
                vec![PathSegment::Text("d".to_owned())],
                0,
                &bounds,
                &storage,
            )
            .expect("fixture node"),
            path: Vec::new(),
        },
        kind,
    }
}

fn supported(backend: &str) -> SettlementDisposition {
    SettlementDisposition::Supported {
        backend: backend.to_owned(),
    }
}

#[trace("FSpec-FR-290-AC-14", "TC-1741")]
#[test]
fn negotiation_descriptor_wraps_the_shared_registry_descriptor() {
    let backend = fsl_route::descriptor_from_manifest(
        fsl_route::Candidate::new(fsl_foundation::BackendId::new("en-1")),
        ProviderOrigin::Process,
        fsl_route::ProviderParty::FirstParty,
        [(Some("temporal-satisfaction"), Some("unbounded"))],
        fsl_route::ManifestMembers {
            fairness_kinds: Some(fsl_route::FairnessKindsMember::List(&[])),
            ..fsl_route::ManifestMembers::default()
        },
    )
    .expect("the shared FSL descriptor is valid");
    let descriptor: NegotiationDescriptor = backend.clone().into();

    assert_eq!(descriptor.backend, backend);
    assert_eq!(descriptor.identity(), "en-1");
    assert_eq!(descriptor.origin(), ProviderOrigin::Process);
    assert_eq!(descriptor.bounds, None);
    assert_eq!(descriptor.profile, BackendProfile::default());
}

#[trace("FSpec-FR-290-AC-14", "TC-1741")]
#[test]
fn settlement_disposition_projects_to_fsl_routing_and_keeps_wire_tags() {
    let values = [
        (
            SettlementDisposition::Supported {
                backend: "en-1".to_owned(),
            },
            RouteDisposition::Supported(Candidate::new(fsl_foundation::BackendId::new("en-1"))),
            "supported",
        ),
        (
            SettlementDisposition::RequiresBound {
                backend: "en-1".to_owned(),
            },
            RouteDisposition::RequiresBound,
            "requires-bound",
        ),
        (
            SettlementDisposition::Unsupported {
                cause: Cause::UnsupportedRequestedCapability {
                    kind: CapabilityKind::ValueValidity,
                    backend: None,
                },
            },
            RouteDisposition::Unsupported,
            "unsupported",
        ),
        (
            SettlementDisposition::InvalidRequest {
                cause: Cause::AbsentKind,
            },
            RouteDisposition::InvalidRequest,
            "invalid-request",
        ),
    ];

    for (settlement, expected_route, wire_tag) in values {
        assert_eq!(
            serde_json::to_value(&settlement).expect("settlement serializes")["disposition"],
            wire_tag,
            "renaming the type does not change its wire tag"
        );
        assert_eq!(RouteDisposition::from(settlement), expected_route);
    }
}

fn with_profile(backend: NegotiationDescriptor, profile: BackendProfile) -> NegotiationDescriptor {
    let advertised = backend
        .backend
        .advertises()
        .map(|(kind, mode)| {
            (
                CapabilityKind::from_label(fsl_semantics::check::capability_wire(kind))
                    .expect("the fixture capability is in Codegen's vocabulary"),
                mode,
            )
        })
        .collect::<Vec<_>>();
    negotiation_descriptor! {
        identity: backend.identity().to_owned(),
        advertised: advertised,
        origin: backend.origin(),
        profile: profile,
        domains: backend.domains().cloned(),
        bounds: backend.bounds.clone(),
    }
}

/// A linked engine advertising both modes settles bounded and unbounded items, never `unknown-backend`.
#[trace("FR-711-AC-1", "TC-1741")]
#[test]
fn linked_engine_with_both_modes_settles_bounded_and_unbounded_items() {
    let manifest = [engine(
        "en-1",
        ProviderOrigin::Linked,
        &[Mode::Unbounded, Mode::Bounded],
        &[DomainKind::Integer],
    )];
    for mode in [Mode::Bounded, Mode::Unbounded] {
        let item = item_for("en-1", extent(mode, false, Vec::new()));
        assert_eq!(settle(&manifest, &item), supported("en-1"), "{mode:?}");
    }
}

/// Every row of the advertised-mode table settles its listed disposition, equally for a linked and a process candidate.
#[trace("FR-711-AC-2", "TC-1741")]
#[test]
fn every_advertised_mode_row_settles_alike_for_linked_and_process_candidates() {
    let rows: [(Mode, bool, &[Mode], SettlementDisposition); 6] = [
        (Mode::Bounded, false, &[Mode::Bounded], supported("en-1")),
        (
            Mode::Bounded,
            false,
            &[Mode::Unbounded],
            unsupported_capability(),
        ),
        (
            Mode::Unbounded,
            false,
            &[Mode::Unbounded],
            supported("en-1"),
        ),
        (
            Mode::Unbounded,
            true,
            &[Mode::Bounded],
            SettlementDisposition::RequiresBound {
                backend: "en-1".to_owned(),
            },
        ),
        (
            Mode::Unbounded,
            false,
            &[Mode::Bounded],
            SettlementDisposition::Unsupported {
                cause: Cause::UnboundedExtent {
                    kind: KIND,
                    backend: "en-1".to_owned(),
                },
            },
        ),
        (
            Mode::Unbounded,
            true,
            &[Mode::Bounded, Mode::Unbounded],
            supported("en-1"),
        ),
    ];
    for (mode, finite_bound_available, advertised, expected) in rows {
        let item = item_for("en-1", extent(mode, finite_bound_available, Vec::new()));
        for origin in [ProviderOrigin::Linked, ProviderOrigin::Process] {
            let manifest = [engine("en-1", origin, advertised, &[DomainKind::Integer])];
            assert_eq!(
                settle(&manifest, &item),
                expected,
                "{mode:?} bound={finite_bound_available} advertised={advertised:?} {origin:?}"
            );
        }
    }
}

fn unsupported_capability() -> SettlementDisposition {
    SettlementDisposition::Unsupported {
        cause: Cause::UnsupportedRequestedCapability {
            kind: KIND,
            backend: Some("en-1".to_owned()),
        },
    }
}

/// The domain-kind check runs before the mode table and names the uncovered domain kind.
#[trace("FR-711-AC-2", "TC-1741")]
#[test]
fn domain_kind_check_precedes_the_mode_table_for_linked_and_process_candidates() {
    let item = item_for(
        "en-1",
        extent(Mode::Unbounded, true, vec![domain(DomainKind::Population)]),
    );
    for origin in [ProviderOrigin::Linked, ProviderOrigin::Process] {
        let manifest = [engine(
            "en-1",
            origin,
            &[Mode::Bounded],
            &[DomainKind::Integer],
        )];
        assert_eq!(
            settle(&manifest, &item),
            SettlementDisposition::Unsupported {
                cause: Cause::UnsupportedDomain {
                    kind: KIND,
                    domain: DomainKind::Population,
                    backend: "en-1".to_owned(),
                }
            },
            "{origin:?}"
        );
    }
}

/// An item with no backend-specific form settles on a linked and a process candidate; a Kani candidate that reads a form refuses its absence.
#[trace("FR-711-AC-3", "TC-1741")]
#[test]
fn item_without_a_form_settles_except_on_a_kani_candidate() {
    let item = |backend: &str| item_for(backend, extent(Mode::Bounded, false, Vec::new()));
    for origin in [ProviderOrigin::Linked, ProviderOrigin::Process] {
        let manifest = [engine(
            "en-1",
            origin,
            &[Mode::Bounded],
            &[DomainKind::Integer],
        )];
        assert_eq!(settle(&manifest, &item("en-1")), supported("en-1"));
    }
    let kani = [engine(
        "kani",
        ProviderOrigin::Linked,
        &[Mode::Bounded],
        &[DomainKind::Integer],
    )];
    let settled = settle(&kani, &item("kani"));
    assert_eq!(
        settled,
        SettlementDisposition::InvalidRequest {
            cause: Cause::InconsistentCandidates {
                candidates: vec![Candidate::new(fsl_foundation::BackendId::new("kani"))]
            }
        }
    );
    let SettlementDisposition::InvalidRequest { cause } = settled else {
        unreachable!("asserted above");
    };
    assert_eq!(cause.code(), "invalid_capability");
    assert_eq!(
        serde_json::to_value(cause).expect("candidate cause serializes"),
        serde_json::json!({
            "cause": "inconsistent-candidates",
            "candidates": [{"identity": "kani"}],
        })
    );
}

/// The linked verifier prepares the checked rule after generic negotiation.
#[trace("FR-711-AC-3", "TC-1741")]
#[test]
fn linked_kani_and_verus_preserve_the_generic_disposition() {
    for backend in ["kani", "verus"] {
        let manifest = [engine(
            backend,
            ProviderOrigin::Linked,
            &[Mode::Bounded],
            &[DomainKind::Integer],
        )];
        let input = |extent| RequestItem {
            kani_input: Some(KaniRequestInput::CheckedRuleByLinkedProvider),
            ..item_for(backend, extent)
        };
        assert_eq!(
            settle(&manifest, &input(extent(Mode::Bounded, false, vec![]))),
            supported(backend),
        );
        assert_eq!(
            settle(&manifest, &input(extent(Mode::Unbounded, true, vec![]))),
            SettlementDisposition::RequiresBound {
                backend: backend.to_owned(),
            },
        );
        assert_eq!(
            settle(
                &manifest,
                &input(extent(
                    Mode::Unbounded,
                    true,
                    vec![domain(DomainKind::Population)],
                )),
            ),
            SettlementDisposition::Unsupported {
                cause: Cause::UnsupportedDomain {
                    kind: KIND,
                    domain: DomainKind::Population,
                    backend: backend.to_owned(),
                },
            },
        );
    }
}

/// The generic arm settles before the Kani arm reads its form: an unadvertised mode is not hidden by a missing form.
#[trace("FR-711-AC-3", "TC-1741")]
#[test]
fn generic_arm_settles_before_the_backend_specific_arm() {
    let kani = [engine(
        "kani",
        ProviderOrigin::Linked,
        &[Mode::Unbounded],
        &[DomainKind::Integer],
    )];
    let item = item_for("kani", extent(Mode::Bounded, false, Vec::new()));
    assert_eq!(
        settle(&kani, &item),
        SettlementDisposition::Unsupported {
            cause: Cause::UnsupportedRequestedCapability {
                kind: KIND,
                backend: Some("kani".to_owned())
            }
        }
    );
}

/// A state-graph form in the candidate's list settles; one absent from it settles unsupported, and an empty candidate set does too.
#[trace("FR-711-AC-4", "TC-1741")]
#[test]
fn state_graph_form_is_settled_against_the_candidates_declared_forms() {
    let profile = BackendProfile {
        state_graph_forms: BTreeSet::from([StateGraphForm::Possible]),
        ..BackendProfile::default()
    };
    let manifest = [with_profile(
        engine("en-1", ProviderOrigin::Linked, &[Mode::Unbounded], &[]),
        profile,
    )];
    let mut item = item_for("en-1", extent(Mode::Unbounded, false, Vec::new()));
    item.requirements.state_graph_form = Some(StateGraphForm::Possible);
    assert_eq!(settle(&manifest, &item), supported("en-1"));

    item.requirements.state_graph_form = Some(StateGraphForm::AlwaysPossible);
    let settled = settle(&manifest, &item);
    let SettlementDisposition::Unsupported { cause } = &settled else {
        panic!("expected unsupported, got {settled:?}");
    };
    assert_eq!(
        cause,
        &Cause::UnsupportedRequirement {
            kind: KIND,
            requirement: Requirement::StateGraphForm(StateGraphForm::AlwaysPossible),
            backend: "en-1".to_owned(),
        }
    );
    assert_eq!(cause.code(), "unsupported_projection");
    assert_eq!(
        serde_json::to_value(cause).expect("cause serializes")["cause"],
        "unsupported-requested-capability"
    );

    item.candidates = Candidates::Set(Vec::new());
    assert_eq!(
        settle(&manifest, &item),
        SettlementDisposition::Unsupported {
            cause: Cause::UnsupportedRequestedCapability {
                kind: KIND,
                backend: None
            }
        }
    );
}

/// Fairness, reduction and obligation-form rules name the first requirement the candidate does not advertise, in rule order.
#[trace("FR-711-AC-2", "TC-1741")]
#[test]
fn fairness_reduction_and_obligation_rules_name_the_first_missing_requirement() {
    let profile = BackendProfile {
        fairness_kinds: BTreeSet::from([FairnessKind::Weak]),
        reductions: BTreeSet::from([Reduction::Symmetry]),
        obligation_forms: BTreeSet::from([ObligationForm::Induction]),
        ..BackendProfile::default()
    };
    let manifest = [with_profile(
        engine("en-1", ProviderOrigin::Linked, &[Mode::Unbounded], &[]),
        profile,
    )];
    let missing = |requirement| SettlementDisposition::Unsupported {
        cause: Cause::UnsupportedRequirement {
            kind: KIND,
            requirement,
            backend: "en-1".to_owned(),
        },
    };
    let mut item = item_for("en-1", extent(Mode::Unbounded, false, Vec::new()));
    item.requirements = ItemRequirements {
        fairness: BTreeSet::from([FairnessKind::Weak]),
        reductions: BTreeSet::from([Reduction::Symmetry]),
        obligation_form: Some(ObligationForm::Induction),
        ..ItemRequirements::default()
    };
    assert_eq!(settle(&manifest, &item), supported("en-1"));

    // Every requirement missing: the fairness rule runs first.
    item.requirements = ItemRequirements {
        fairness: BTreeSet::from([FairnessKind::Weak, FairnessKind::Strong]),
        reductions: BTreeSet::from([Reduction::PartialOrder]),
        obligation_form: Some(ObligationForm::Composition),
        ..ItemRequirements::default()
    };
    assert_eq!(
        settle(&manifest, &item),
        missing(Requirement::Fairness(FairnessKind::Strong))
    );
    item.requirements.fairness.clear();
    assert_eq!(
        settle(&manifest, &item),
        missing(Requirement::Reduction(Reduction::PartialOrder))
    );
    item.requirements.reductions.clear();
    assert_eq!(
        settle(&manifest, &item),
        missing(Requirement::ObligationForm(ObligationForm::Composition))
    );
}

/// The evidence-kind rules refuse an absent or unknown evidence kind and an unadvertised one, whatever the provider's origin.
#[trace("FR-711-AC-2", "TC-1741")]
#[test]
fn probabilistic_items_name_one_advertised_evidence_kind() {
    let profile = BackendProfile {
        evidence_kinds: BTreeSet::from([EvidenceKind::Exact]),
        ..BackendProfile::default()
    };
    let backend = fsl_route::descriptor_from_manifest(
        fsl_route::Candidate::new(fsl_foundation::BackendId::new("en-1")),
        ProviderOrigin::Linked,
        fsl_route::ProviderParty::FirstParty,
        [(Some("probabilistic-satisfaction"), Some("unbounded"))],
        fsl_route::ManifestMembers {
            domains: None,
            fairness_kinds: None,
            evidence_kinds: Some(&["exact"]),
            memory_models: None,
            reductions: None,
        },
    )
    .expect("the probabilistic provider descriptor is valid");
    let mut backend: NegotiationDescriptor = backend.into();
    backend.profile = profile;
    let manifest = [backend];
    let mut item = item_for("en-1", extent(Mode::Unbounded, false, Vec::new()));
    item.kind = RequestedKind::Known(CapabilityKind::ProbabilisticSatisfaction);

    let invalid = |cause| SettlementDisposition::InvalidRequest { cause };
    assert_eq!(settle(&manifest, &item), invalid(Cause::AbsentEvidenceKind));
    item.requirements.evidence = Some(RequestedEvidence::Unknown("sampled".to_owned()));
    assert_eq!(
        settle(&manifest, &item),
        invalid(Cause::UnknownEvidenceKind {
            received: "sampled".to_owned()
        })
    );
    item.requirements.evidence = Some(RequestedEvidence::Known(EvidenceKind::Statistical));
    assert_eq!(
        settle(&manifest, &item),
        invalid(Cause::InconsistentCandidates {
            candidates: vec![Candidate::new(fsl_foundation::BackendId::new("en-1"))]
        })
    );
    item.requirements.evidence = Some(RequestedEvidence::Known(EvidenceKind::Exact));
    assert_eq!(settle(&manifest, &item), supported("en-1"));
}

/// A candidate with no `dynamics` decides discrete items only; one holding `hybrid` decides hybrid items.
#[trace("FR-711-AC-2", "TC-1741")]
#[test]
fn hybrid_dynamics_requirement_routes_by_the_candidates_dynamics() {
    let inconsistent = || SettlementDisposition::InvalidRequest {
        cause: Cause::InconsistentCandidates {
            candidates: vec![Candidate::new(fsl_foundation::BackendId::new("en-1"))],
        },
    };
    let discrete_only = engine("en-1", ProviderOrigin::Linked, &[Mode::Unbounded], &[]);
    let hybrid_only = with_profile(
        discrete_only.clone(),
        BackendProfile {
            dynamics: BTreeSet::from([Dynamics::Hybrid]),
            ..BackendProfile::default()
        },
    );
    let both = with_profile(
        discrete_only.clone(),
        BackendProfile {
            dynamics: BTreeSet::from([Dynamics::Discrete, Dynamics::Hybrid]),
            ..BackendProfile::default()
        },
    );
    let mut item = item_for("en-1", extent(Mode::Unbounded, false, Vec::new()));
    for (backend, discrete, hybrid) in [
        (discrete_only, supported("en-1"), inconsistent()),
        (hybrid_only, inconsistent(), supported("en-1")),
        (both, supported("en-1"), supported("en-1")),
    ] {
        let manifest = [backend];
        item.requirements.hybrid_dynamics = false;
        assert_eq!(settle(&manifest, &item), discrete);
        item.requirements.hybrid_dynamics = true;
        assert_eq!(settle(&manifest, &item), hybrid);
    }
}
