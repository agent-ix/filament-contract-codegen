//! FR-022 routed generation: `generate_routed` runs the routed kind's generation arm keyed by the
//! driver's request index, and takes the routed backend and kind as given.
//!
//! The fixtures are TC-024/TC-025's: `kani_obligations::scalar_package` and its claim map.

use std::sync::OnceLock;

use filament_contract_codegen::{
    generate_exact_scalar_oracles as generate_exact_scalar_oracles_impl,
    generate_routed as generate_routed_impl, negotiate_kani_obligations,
    routed_contract_lowering_profile, BackendKind, Candidate, ClaimDerivationRefusal,
    ClaimDisposition, ContractDriverResultSelection, ContractRequestPosition, ContractScalarError,
    ExactScalarRefusal, GenerationContexts, InvalidObligationItem, KaniGenerationContext,
    KaniObligationError, KaniObligationOutcome, KaniObligationRequest, KaniScalarObligationHarness,
    KindOutput, NegotiationDescriptor, ObligationDisposition, ObligationItem, ObligationRecord,
    OracleGenerationError, ProviderOrigin, RoutedGeneration, RoutedGenerationError,
    RoutedGenerationItem, UnsupportedObligation,
};
use filament_contract_model::{
    CheckedNodeId, CheckedOccurrenceRole, CheckedPackageEvidence, CheckedPackageReadLimits,
    CheckedPackageV2, CheckedPackageV2ReadResult, CheckedTerm, ContractDependencies,
    ContractFeatureRecordV1, ContractOccurrenceKeyV1, ContractPackageReadResult, ContractPackageV1,
    ContractPackageWireV1,
};
use ix_trace_rs::trace;

use fsl_replay::{DependencyInput, ReplayLimits, SourceIdentity, StageLimits};

use crate::common::requirements;
use crate::kani_obligations::{package, routed_scalar_package, scalar_package};

fn owner_pair() -> (filament_exact::Bounds, filament_exact::StorageBudget) {
    (
        filament_exact::Bounds::new(
            filament_codegen_kani_gen::kani::abi::SCALAR_HARNESS_LIMITS,
            filament_exact::Cancel::new(),
        ),
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24),
    )
}

fn generate_exact_scalar_oracles(
    package: &CheckedPackageV2,
    items: &[filament_contract_codegen::ExactScalarItem],
) -> Result<
    filament_contract_codegen::ExactScalarOracles,
    filament_contract_codegen::OracleGenerationError,
> {
    let (bounds, storage) = owner_pair();
    generate_exact_scalar_oracles_impl(package, items, &bounds, &storage)
}

fn lower_checked(
    package: &CheckedPackageV2,
    roots: &[CheckedNodeId],
    profile: &filament_contract_model::CompleteLoweringProfileV2,
) -> filament_contract_model::CompleteLoweringResultV2 {
    let (bounds, storage) = owner_pair();
    package
        .lower(roots, profile, &bounds, &storage)
        .expect("bounded complete lowering completes")
}

fn application_arguments(body: &CheckedTerm) -> Option<&[CheckedTerm]> {
    match body {
        CheckedTerm::Application { arguments, .. } => Some(arguments),
        _ => None,
    }
}

fn reference_target(term: &CheckedTerm) -> Option<&CheckedNodeId> {
    match term {
        CheckedTerm::Reference { target } => Some(target),
        _ => None,
    }
}

fn operation_identity(body: &CheckedTerm) -> Option<&str> {
    let CheckedTerm::Application { operation, .. } = body else {
        return None;
    };
    operation.identity()
}

const RENDERED: [&str; 3] = [
    "filament.op.integer.add",
    "filament.op.integer.sub",
    "filament.op.integer.negate",
];

/// An external driver can name the scalar rendering envelope's typed source
/// ceiling without reaching through a private module.
#[trace("FR-022-AC-25", "TC-033")]
#[test]
fn routed_scalar_source_ceiling_is_publicly_matchable() {
    fn source_ceiling(error: &RoutedGenerationError) -> Option<(usize, usize, &'static str)> {
        match error {
            RoutedGenerationError::ContractScalar(error) => match error.as_ref() {
                ContractScalarError::Oracle(OracleGenerationError::SourceTooLarge {
                    bytes,
                    limit,
                    setting,
                }) => Some((*bytes, *limit, setting)),
                _ => None,
            },
            _ => None,
        }
    }

    let error = RoutedGenerationError::ContractScalar(Box::new(ContractScalarError::Oracle(
        OracleGenerationError::SourceTooLarge {
            bytes: 1025,
            limit: 1024,
            setting: "cg.scalar.source_bytes",
        },
    )));
    assert_eq!(
        source_ceiling(&error),
        Some((1025, 1024, "cg.scalar.source_bytes"))
    );
}

struct Fixture {
    package: CheckedPackageV2,
    ids: package::FixtureIds,
    /// Three nodes FR-014 generates and FR-015 renders.
    rendered: Vec<CheckedNodeId>,
    /// A generated node FR-015 refuses as `OperationNotRendered` without invalidating the request.
    unrendered: CheckedNodeId,
}

pub(crate) struct AdmittedRoutingInput<'a> {
    pub(crate) source: &'a CheckedPackageV2,
    pub(crate) package: ContractPackageV1,
    pub(crate) positions: Vec<ContractRequestPosition>,
}

pub(crate) fn generate_routed(
    source: &CheckedPackageV2,
    package: &ContractPackageV1,
    positions: &[ContractRequestPosition],
    routed: &[RoutedGenerationItem],
    contexts: &GenerationContexts<'_>,
) -> Result<RoutedGeneration, RoutedGenerationError> {
    let selections = positions
        .iter()
        .filter_map(|position| match position {
            ContractRequestPosition::DriverItem {
                result_selection, ..
            } => Some(Some(result_selection)),
            ContractRequestPosition::Excluded { .. } => Some(None),
            ContractRequestPosition::ContextRoot { .. } => None,
        })
        .collect::<Vec<_>>();
    let bound = routed
        .iter()
        .cloned()
        .map(
            |item| match selections.get(item.request_index).copied().flatten() {
                Some(selection) => item.with_scalar_selection(package, selection.clone()),
                None => item,
            },
        )
        .collect::<Vec<_>>();
    let requirements = requirements::project(source, positions);
    let records = requirements::records(&requirements);
    generate_routed_impl(
        crate::generation_context::generation_context!(),
        source,
        package,
        positions,
        &requirements::bind(bound, &requirements),
        &requirements::with_records(contexts, &records),
    )
}

/// Lower the complete indexed driver request once and read its FR-330 package.
/// Unrouted positions remain in accounting; sparse routed indexes are still
/// their original driver indexes, not positions in the routed subset.
pub(crate) fn admitted_routing_input<'a>(
    checked: &'a CheckedPackageV2,
    routed: &[RoutedGenerationItem],
) -> AdmittedRoutingInput<'a> {
    admitted_routing_input_with_limits(checked, routed, CheckedPackageReadLimits::bounded(), &[])
}

/// As [`admitted_routing_input`], with each `(request index, node)` of `context_roots` lowered as a
/// context root of that driver item, so a path-condition guard's node is a root of its item.
pub(crate) fn admitted_routing_input_with_context_roots<'a>(
    checked: &'a CheckedPackageV2,
    routed: &[RoutedGenerationItem],
    context_roots: &[(usize, CheckedNodeId)],
) -> AdmittedRoutingInput<'a> {
    admitted_routing_input_with_limits(
        checked,
        routed,
        CheckedPackageReadLimits::bounded(),
        context_roots,
    )
}

fn admitted_routing_input_with_limits<'a>(
    checked: &'a CheckedPackageV2,
    routed: &[RoutedGenerationItem],
    read_limits: CheckedPackageReadLimits,
    context_roots: &[(usize, CheckedNodeId)],
) -> AdmittedRoutingInput<'a> {
    let mut requested = routed
        .iter()
        .map(|item| item.request_index)
        .max()
        .map_or_else(Vec::new, |last| {
            vec![
                routed
                    .first()
                    .expect("nonempty routed set has a first root")
                    .node_id
                    .clone();
                last + 1
            ]
        });
    for item in routed {
        requested[item.request_index] = item.node_id.clone();
    }
    let mut roots = Vec::new();
    let mut positions = Vec::new();
    for (request_index, node_id) in requested.into_iter().enumerate() {
        let application = checked.source_map().iter().find(|source| {
            source.node_id == node_id && source.role == CheckedOccurrenceRole::Expression
        });
        let conversion = checked.resolved_graph().nodes.iter().find(|node| {
            operation_identity(&node.body) == Some("filament.op.numeric.narrow")
                && application_arguments(&node.body)
                    .and_then(|arguments| arguments.first())
                    .and_then(reference_target)
                    == Some(&node_id)
        });
        let selection =
            application.map_or(ContractDriverResultSelection::NotApplicable, |source| {
                ContractDriverResultSelection::OwnResult {
                    application: ContractOccurrenceKeyV1 {
                        node_id: node_id.clone(),
                        role: source.role.clone(),
                        ordinal: source.ordinal,
                    },
                    conversion: conversion.map(|node| {
                        let source = checked
                            .source_map()
                            .iter()
                            .find(|source| {
                                source.node_id == node.node_id
                                    && source.role == CheckedOccurrenceRole::Expression
                            })
                            .expect("authored conversion occurrence");
                        ContractOccurrenceKeyV1 {
                            node_id: node.node_id.clone(),
                            role: source.role.clone(),
                            ordinal: source.ordinal,
                        }
                    }),
                }
            });
        roots.push(node_id.clone());
        positions.push(ContractRequestPosition::DriverItem {
            node_id,
            result_selection: selection,
        });
        if let Some(conversion) = conversion {
            roots.push(conversion.node_id.clone());
            positions.push(ContractRequestPosition::ContextRoot {
                node_id: conversion.node_id.clone(),
            });
        }
        for (_, root) in context_roots
            .iter()
            .filter(|(index, _)| *index == request_index)
        {
            roots.push(root.clone());
            positions.push(ContractRequestPosition::ContextRoot {
                node_id: root.clone(),
            });
        }
    }
    let lowered = lower_checked(checked, &roots, &routed_contract_lowering_profile());
    let package = match ContractPackageWireV1::read_with_source(
        lowered.package.canonical_bytes().expect("FR-330 bytes"),
        read_limits,
        &ContractDependencies::new(),
        checked,
    ) {
        Ok(ContractPackageReadResult::Admitted(package)) => *package,
        other => panic!("Contract IR must admit its routed package: {other:?}"),
    };
    AdmittedRoutingInput {
        source: checked,
        package,
        positions,
    }
}

/// All routed tests read this same admitted corpus and scalar baseline without mutation.
fn fixture() -> &'static Fixture {
    static FIXTURE: OnceLock<Fixture> = OnceLock::new();
    FIXTURE.get_or_init(build_fixture)
}

#[ix_trace_rs::string_edge]
fn build_fixture() -> Fixture {
    let (_, baseline, baseline_ids) = scalar_package();
    let generated = baseline
        .items
        .iter()
        .filter(|claim| matches!(claim.result, ClaimDisposition::Generated(_)))
        .collect::<Vec<_>>();
    let rendered = RENDERED
        .iter()
        .map(|identity| {
            generated
                .iter()
                .find(|claim| claim.operation.identity == *identity)
                .map(|claim| claim.node_id.clone())
                .unwrap_or_else(|| panic!("the corpus generates {identity}"))
        })
        .collect::<Vec<_>>();
    let unrendered = generated
        .iter()
        .find(|claim| {
            !RENDERED.contains(&claim.operation.identity.as_str())
                && !matches!(
                    claim.operation.identity.as_str(),
                    "filament.op.integer.mul"
                        | "filament.op.integer.div"
                        | "filament.op.integer.rem"
                        | "filament.op.integer.mod"
                )
        })
        .map(|claim| claim.node_id.clone())
        .expect("the corpus generates a family Kani does not render");
    let selected = rendered
        .iter()
        .chain(std::iter::once(&unrendered))
        .map(|node_id| {
            package::corpus()
                .into_iter()
                .find(|expression| {
                    baseline_ids.resolve(&package::code_id(expression.code)) == *node_id
                })
                .expect("selected scalar expression belongs to corpus")
        })
        .collect::<Vec<_>>();
    let selected_codes = selected
        .iter()
        .map(|expression| expression.code)
        .collect::<Vec<_>>();
    let mut builder = package::corpus_package_for_codes(&selected_codes);
    for (index, expression) in selected.iter().enumerate() {
        let bound = expression
            .bounds
            .first()
            .expect("selected scalar result bound");
        let target = builder.bound(bound);
        builder.narrow(
            49_000 + u32::try_from(index).expect("four selected expressions"),
            &package::key(expression.code),
            &target,
        );
    }
    builder.literal_operands_for(&selected_codes);
    builder.expression_occurrences();
    let (package, ids) = builder.admit_resolved();
    let items = package::golden_items()
        .into_iter()
        .filter(|item| {
            selected
                .iter()
                .any(|expression| package::code_id(expression.code) == item.node_id)
        })
        .map(|mut item| {
            item.node_id = ids.resolve(&item.node_id);
            item
        })
        .collect::<Vec<_>>();
    let _claims = generate_exact_scalar_oracles(&package, &items)
        .expect("same admitted routed fixture supplies the direct scalar baseline");
    let selected = selected
        .iter()
        .map(|expression| ids.resolve(&package::code_id(expression.code)))
        .collect::<Vec<_>>();
    Fixture {
        package,
        ids,
        rendered: selected[..3].to_vec(),
        unrendered: selected[3].clone(),
    }
}

/// Routed-only source occurrences: each selected result is an authored direct
/// narrow, so FR-049 can choose it from the admitted package.
fn routed_bounded_increment_package() -> (CheckedPackageV2, package::FixtureIds) {
    let mut builder = package::bounded_increment_package();
    let result = builder.bound(&package::Bound::Integer(0, 9));
    builder.narrow(49_100, &package::key(package::BOUNDED_INCREMENT), &result);
    builder.expression_occurrences();
    builder.admit_resolved()
}

fn routed_two_parameter_package() -> (CheckedPackageV2, package::FixtureIds) {
    let mut builder = package::two_parameter_package();
    for (code, bound) in [
        (package::TWO_PARAMETER_SUM, package::Bound::Integer(0, 29)),
        (
            package::TWO_PARAMETER_LITERAL,
            package::Bound::Integer(0, 29),
        ),
        (package::TWO_PARAMETER_WIDE, package::Bound::Integer(0, 29)),
        (package::BOUNDED_NEGATE, package::Bound::Integer(-9, -1)),
        (package::BOUNDED_PRODUCT, package::Bound::Integer(100, 1800)),
        (
            package::TWO_PARAMETER_UNBOUNDED_OPERAND,
            package::Bound::Integer(0, 29),
        ),
        (
            package::TWO_PARAMETER_PLAIN_PAIR,
            package::Bound::Integer(0, 29),
        ),
    ] {
        let result = builder.bound(&bound);
        builder.narrow(49_100 + code, &package::key(code), &result);
    }
    builder.expression_occurrences();
    builder.admit_resolved()
}

fn kani_backend() -> Candidate {
    Candidate::new(fsl_foundation::BackendId::new("kani"))
}

pub(crate) fn route(request_index: usize, node_id: &CheckedNodeId) -> RoutedGenerationItem {
    RoutedGenerationItem::from_descriptor(
        request_index,
        node_id.clone(),
        kani_backend(),
        &negotiation_descriptor! {
            identity: "kani".to_owned(),
            advertised: Vec::new(),
            origin: ProviderOrigin::Linked,
            profile: Default::default(),
            domains: None,
            bounds: None,
        },
    )
    .expect("linked Kani descriptor")
}

fn process_route(
    request_index: usize,
    node_id: &CheckedNodeId,
    identity: &str,
) -> RoutedGenerationItem {
    let descriptor = negotiation_descriptor! {
        identity: identity.to_owned(),
        advertised: Vec::new(),
        origin: ProviderOrigin::Process,
        profile: Default::default(),
        domains: None,
        bounds: None,
    };
    RoutedGenerationItem::from_descriptor(
        request_index,
        node_id.clone(),
        Candidate::new(fsl_foundation::BackendId::new(identity)),
        &descriptor,
    )
    .expect("matching process descriptor")
}

#[trace("FR-022-AC-21", "TC-046")]
#[test]
fn routed_process_construction_preserves_optional_manifest_bounds() {
    let fixture = fixture();
    let absent = negotiation_descriptor! {
        identity: "solver".to_owned(),
        advertised: Vec::new(),
        origin: ProviderOrigin::Process,
        profile: Default::default(),
        domains: None,
        bounds: None,
    };
    let mut present_empty = absent.clone();
    present_empty.bounds = Some(Default::default());
    assert_ne!(absent, present_empty);
    let construct = |descriptor: &NegotiationDescriptor| {
        RoutedGenerationItem::from_descriptor(
            0,
            fixture.rendered[0].clone(),
            Candidate::new(fsl_foundation::BackendId::new("solver")),
            descriptor,
        )
        .expect("matching process descriptor")
    };
    assert_eq!(construct(&absent), construct(&present_empty));
}

#[trace("FR-022-AC-17", "FR-022-AC-19", "FR-022-AC-21", "TC-046")]
#[test]
fn process_items_generate_empty_outputs_in_request_order() {
    let fixture = fixture();
    let process_only = [process_route(8, &fixture.rendered[0], "second")];
    let process_input = admitted_routing_input(&fixture.package, &process_only);
    let empty_context = generate_routed(
        process_input.source,
        &process_input.package,
        &process_input.positions,
        &process_only,
        &GenerationContexts::default(),
    )
    .unwrap();
    assert_eq!(empty_context.items[0].output, KindOutput::Process);
    assert!(empty_context.claim_map.is_none());
    assert!(empty_context.oracle_artifacts.is_none());
    let routed = vec![
        process_route(8, &fixture.rendered[0], "second"),
        route(3, &fixture.rendered[0]),
        process_route(1, &fixture.rendered[0], "kani"),
    ];
    let contexts = kani_context("crate::subject", 1);
    let input = admitted_routing_input(&fixture.package, &routed);
    let output = generate_routed(
        input.source,
        &input.package,
        &input.positions,
        &routed,
        &contexts,
    )
    .unwrap();
    assert_eq!(
        output
            .items
            .iter()
            .map(|item| item.request_index)
            .collect::<Vec<_>>(),
        [1, 3, 8]
    );
    assert_eq!(output.items[0].output, KindOutput::Process);
    assert_eq!(output.items[0].backend.id().as_str(), "kani");
    assert_eq!(output.items[2].output, KindOutput::Process);
    let mut reversed = routed;
    reversed.reverse();
    assert_eq!(
        generate_routed(
            input.source,
            &input.package,
            &input.positions,
            &reversed,
            &contexts
        )
        .unwrap(),
        output
    );
}

#[trace("FR-022-AC-22", "TC-046")]
#[test]
fn routed_item_constructor_refuses_mismatched_and_unknown_linked_descriptors() {
    let fixture = fixture();
    let descriptor = negotiation_descriptor! {
        identity: "solver".to_owned(),
        advertised: Vec::new(),
        origin: ProviderOrigin::Process,
        profile: Default::default(),
        domains: None,
        bounds: None,
    };
    let mismatch = RoutedGenerationItem::from_descriptor(
        0,
        fixture.rendered[0].clone(),
        kani_backend(),
        &descriptor,
    );
    assert_eq!(
        mismatch,
        Err(
            filament_contract_codegen::RoutedItemConstructionError::DescriptorBackendMismatch {
                backend: kani_backend(),
                descriptor: "solver".to_owned(),
            }
        )
    );
    let unknown = RoutedGenerationItem::from_descriptor(
        0,
        fixture.rendered[0].clone(),
        Candidate::new(fsl_foundation::BackendId::new("solver")),
        &negotiation_descriptor! {
            identity: "solver".to_owned(),
            advertised: Vec::new(),
            origin: ProviderOrigin::Linked,
            profile: Default::default(),
            domains: None,
            bounds: None,
        },
    );
    assert_eq!(
        unknown,
        Err(
            filament_contract_codegen::RoutedItemConstructionError::UnknownLinkedBackend {
                backend: Candidate::new(fsl_foundation::BackendId::new("solver")),
            }
        )
    );
}

pub(crate) fn kani_context(_subject_path: &str, unwind: u32) -> GenerationContexts<'_> {
    GenerationContexts {
        proof_jobs: &[],
        kani: Some(KaniGenerationContext {
            ceilings: crate::common::proof_ceilings::proof_ceilings(),
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(unwind),
            requirement_records: &requirements::NO_RECORDS,
        }),
    }
}

/// A Kani route must carry the exact selected result used at preflight.
#[trace("FR-022-AC-23", "FR-022-AC-24", "TC-033")]
#[test]
fn routed_scalar_selection_must_match_admitted_driver_position() {
    let fixture = fixture();
    let routed_item = route(0, &fixture.rendered[0]);
    let input = admitted_routing_input(&fixture.package, std::slice::from_ref(&routed_item));
    let context = kani_context("crate::subject", 1);
    assert_eq!(
        generate_routed_impl(
            crate::generation_context::generation_context!(),
            input.source,
            &input.package,
            &input.positions,
            std::slice::from_ref(&routed_item),
            &context
        ),
        Err(RoutedGenerationError::ScalarSelectionMismatch { request_index: 0 }),
    );
    let selection = match &input.positions[0] {
        ContractRequestPosition::DriverItem {
            result_selection, ..
        } => result_selection.clone(),
        ContractRequestPosition::Excluded { .. } | ContractRequestPosition::ContextRoot { .. } => {
            unreachable!("first position is a driver")
        }
    };
    let changed = if selection == ContractDriverResultSelection::NotApplicable {
        ContractDriverResultSelection::OwnResult {
            application: ContractOccurrenceKeyV1 {
                node_id: routed_item.node_id.clone(),
                role: CheckedOccurrenceRole::Expression,
                ordinal: 0,
            },
            conversion: None,
        }
    } else {
        ContractDriverResultSelection::NotApplicable
    };
    let wrong = routed_item.with_scalar_selection(&input.package, changed);
    assert_eq!(
        generate_routed_impl(
            crate::generation_context::generation_context!(),
            input.source,
            &input.package,
            &input.positions,
            std::slice::from_ref(&wrong),
            &context
        ),
        Err(RoutedGenerationError::ScalarSelectionMismatch { request_index: 0 }),
    );
    let other_route = route(0, &fixture.rendered[1]);
    let other_package =
        admitted_routing_input(&fixture.package, std::slice::from_ref(&other_route));
    assert_ne!(
        input.package.wire().feature_accounting,
        other_package.package.wire().feature_accounting
    );
    assert_eq!(
        input.package.wire().package.source,
        other_package.package.wire().package.source
    );
    let requirement = requirements::requirement_for(input.source, &selection)
        .expect("the fixture selects an own result");
    let records = requirements::records(&std::collections::BTreeMap::from([(
        0,
        requirement.clone(),
    )]));
    let bound_elsewhere = route(0, &fixture.rendered[0])
        .with_scalar_selection(&other_package.package, selection)
        .with_requirement(requirement);
    let accepted = generate_routed_impl(
        crate::generation_context::generation_context!(),
        input.source,
        &input.package,
        &input.positions,
        std::slice::from_ref(&bound_elsewhere),
        &requirements::with_records(&context, &records),
    )
    .expect("the same source provenance and exact result selection remain valid");
    assert_eq!(accepted.items.len(), 1);
}

#[trace("FR-028-AC-1")]
#[test]
fn routed_scalar_identity_records_both_required_ceilings() {
    let fixture = fixture();
    let routed = [route(0, &fixture.rendered[0])];
    let input = admitted_routing_input(&fixture.package, &routed);
    let mut context = kani_context("crate::subject", 1);
    let generate = |context: &GenerationContexts<'_>| {
        let generated = generate_routed(
            input.source,
            &input.package,
            &input.positions,
            &routed,
            context,
        )
        .unwrap();
        kani_parts(&generated.items[0].output)
            .1
            .cloned()
            .unwrap_or_else(|| {
                panic!(
                    "routed scalar has no harness: {:?}",
                    generated.items[0].output
                )
            })
    };
    let baseline = generate(&context);
    context.kani.as_mut().unwrap().ceilings.memory_bytes =
        std::num::NonZeroU64::new(128 * 1024 * 1024).unwrap();
    let changed_memory = generate(&context);
    assert_ne!(baseline.identity, changed_memory.identity);
    assert_ne!(baseline.record.contents, changed_memory.record.contents);
    assert_eq!(
        changed_memory.identity.ceilings,
        context.kani.unwrap().ceilings
    );
    context.kani.as_mut().unwrap().ceilings = baseline.identity.ceilings;
    context.kani.as_mut().unwrap().ceilings.wall_clock /= 2;
    let changed_wall = generate(&context);
    assert_ne!(baseline.identity, changed_wall.identity);
    assert_ne!(baseline.record.contents, changed_wall.record.contents);
    assert_eq!(
        changed_wall.identity.ceilings,
        context.kani.unwrap().ceilings
    );
}

/// What FR-015 returns for `nodes` in the given (ascending) order over `claim_map`, which names
/// the oracles the obligations embed.
fn fr015(
    fixture: &Fixture,
    claim_map: &filament_contract_codegen::ClaimMap<filament_contract_codegen::ExactScalarClaim>,
    nodes: &[&CheckedNodeId],
) -> (Vec<ObligationRecord>, Vec<KaniScalarObligationHarness>) {
    let routed = nodes
        .iter()
        .enumerate()
        .map(|(index, node)| route(index, node))
        .collect::<Vec<_>>();
    let admitted = admitted_routing_input(&fixture.package, &routed);
    // The routed fixture's requirement occurrence is its node's first expression occurrence.
    let occurrences = nodes
        .iter()
        .map(|node_id| filament_contract_codegen::RequirementOccurrence {
            node_id: (*node_id).clone(),
            role: filament_contract_model::CheckedOccurrenceRole::Expression,
            ordinal: 0,
        })
        .collect::<Vec<_>>();
    let items = nodes
        .iter()
        .zip(&occurrences)
        .map(|(node_id, occurrence)| ObligationItem::ScalarClaim {
            path_condition: &[],
            requirement_occurrence: Some(occurrence),
            source: &fixture.package,
            package: &admitted.package,
            claim_map,
            node_id,
            claim_index: claim_map
                .items
                .iter()
                .position(|claim| &claim.node_id == *node_id)
                .expect("selected claim"),
            result_selection: admitted
                .positions
                .iter()
                .find_map(|position| match position {
                    ContractRequestPosition::DriverItem {
                        node_id: selected,
                        result_selection,
                    } if selected == *node_id => Some(result_selection),
                    _ => None,
                })
                .expect("same selected application/conversion context as the routed request"),
        })
        .collect::<Vec<_>>();
    let outcome = negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings(),
            items: &items,
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(1),
        },
    )
    .expect("FR-015 accepts the request");
    match outcome {
        KaniObligationOutcome::Emitted {
            records,
            scalar_harnesses,
            ..
        } => (records, scalar_harnesses),
        KaniObligationOutcome::Rejected { records } => panic!("rejected: {records:#?}"),
    }
}

pub(crate) fn kani_parts(
    output: &KindOutput,
) -> (&ObligationRecord, Option<&KaniScalarObligationHarness>) {
    match output {
        KindOutput::Kani { record, harness } => (record, harness.as_deref()),
        KindOutput::PackageRefused => panic!("expected Kani output, got IR refusal"),
        KindOutput::Process => panic!("expected Kani output"),
    }
}

/// The four-item routing of TC-033 step 1: three rendered nodes and the unrendered one at the
/// non-contiguous indexes 7, 2, 11 and 4.
fn step_one_routing(fixture: &Fixture) -> Vec<RoutedGenerationItem> {
    vec![
        route(7, &fixture.rendered[0]),
        route(2, &fixture.rendered[1]),
        route(11, &fixture.rendered[2]),
        route(4, &fixture.unrendered),
    ]
}

fn generate_step_one(fixture: &Fixture, routed: &[RoutedGenerationItem]) -> RoutedGeneration {
    let input = admitted_routing_input(&fixture.package, routed);
    generate_routed(
        input.source,
        &input.package,
        &input.positions,
        routed,
        &kani_context("crate::subject", 1),
    )
    .expect("routed generation succeeds")
}

/// Every routed Kani item equals what FR-015 returns in ascending request-index order, with the
/// driver's index in every record, and each harness is joined by `harness_symbol`.
#[trace("FR-022-AC-2", "FR-022-AC-8", "TC-033")]
#[test]
fn tc_033_routed_kani_items_equal_fr015_output_keyed_by_request_index() {
    let fixture = fixture();
    let generation = generate_step_one(fixture, &step_one_routing(fixture));
    // The routed arm's own claim map: generated oracle names count within one generation run.
    let (records, harnesses) = fr015(
        fixture,
        generation.claim_map.as_ref().expect("a Kani group ran"),
        &[
            &fixture.rendered[1],
            &fixture.unrendered,
            &fixture.rendered[0],
            &fixture.rendered[2],
        ],
    );
    let driver = [2, 4, 7, 11];

    assert!(generation.rejected.is_empty());
    assert_eq!(
        generation
            .items
            .iter()
            .map(|item| item.request_index)
            .collect::<Vec<_>>(),
        driver
    );
    assert_eq!(harnesses.len(), 3);
    for ((item, mut expected), index) in generation.items.iter().zip(records).zip(driver) {
        assert_eq!(item.backend, kani_backend());
        let (record, harness) = kani_parts(&item.output);
        expected.request_index = index;
        assert_eq!(record, &expected);
        match &expected.disposition {
            ObligationDisposition::Supported { harness_symbol } => {
                let expected_harness = harnesses
                    .iter()
                    .find(|harness| &harness.identity.harness_symbol == harness_symbol)
                    .expect("FR-015 emitted the harness the record names");
                let harness = harness.expect("a supported item carries its harness");
                assert_eq!(harness, expected_harness);
                assert_eq!(&harness.identity.harness_symbol, harness_symbol);
            }
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::OperationNotRendered { .. },
            } => assert!(
                harness.is_none(),
                "an item refused at lowering has no harness"
            ),
            other => panic!("unexpected disposition {other:?}"),
        }
    }
}

/// The entry point takes no settlement input.
#[trace("FR-022-AC-3", "TC-033")]
#[test]
fn tc_033_the_entry_point_takes_no_settlement_input() {
    // The coercion fails to compile if the signature gains a manifest, candidate set, extent or
    // capability kind.
    type RoutedEntry = for<'a> fn(
        &mut filament_contract_codegen::GenerationContext,
        &CheckedPackageV2,
        &ContractPackageV1,
        &[ContractRequestPosition],
        &[RoutedGenerationItem],
        &GenerationContexts<'a>,
    ) -> Result<RoutedGeneration, RoutedGenerationError>;
    let _: RoutedEntry = generate_routed_impl;
}

/// Duplicate request indexes and a missing kind context each refuse the whole call.
#[trace("FR-022-AC-5", "TC-033")]
#[test]
fn tc_033_duplicate_index_and_missing_context_refuse_the_call() {
    let fixture = fixture();
    let contexts = kani_context("crate::subject", 1);
    let duplicated = [
        route(8, &fixture.rendered[0]),
        route(3, &fixture.rendered[1]),
        route(3, &fixture.rendered[2]),
        route(1, &fixture.rendered[0]),
        route(1, &fixture.rendered[1]),
    ];
    let duplicate_input = admitted_routing_input(&fixture.package, &duplicated);
    assert_eq!(
        generate_routed(
            duplicate_input.source,
            &duplicate_input.package,
            &duplicate_input.positions,
            &duplicated,
            &contexts
        ),
        Err(RoutedGenerationError::DuplicateRequestIndex { request_index: 1 })
    );
    let valid = [route(0, &fixture.rendered[0])];
    let valid_input = admitted_routing_input(&fixture.package, &valid);
    assert_eq!(
        generate_routed(
            valid_input.source,
            &valid_input.package,
            &valid_input.positions,
            &valid,
            &GenerationContexts {
                kani: None,
                proof_jobs: &[]
            }
        ),
        Err(RoutedGenerationError::MissingKindContext {
            kind: BackendKind::Kani
        })
    );
    // Duplicates are checked before the missing context.
    assert_eq!(
        generate_routed(
            duplicate_input.source,
            &duplicate_input.package,
            &duplicate_input.positions,
            &duplicated,
            &GenerationContexts {
                kani: None,
                proof_jobs: &[]
            }
        ),
        Err(RoutedGenerationError::DuplicateRequestIndex { request_index: 1 })
    );
}

/// A Kani group-level refusal is returned unchanged as `Kani`.
#[trace("FR-022-AC-6", "TC-033")]
#[test]
fn tc_033_a_kani_group_refusal_is_returned_unchanged() {
    let fixture = fixture();
    let routed = step_one_routing(fixture);
    let input = admitted_routing_input(&fixture.package, &routed);
    assert_eq!(
        generate_routed(
            input.source,
            &input.package,
            &input.positions,
            &routed,
            &kani_context("crate::subject", 0)
        ),
        Err(RoutedGenerationError::Kani(
            KaniObligationError::InvalidUnwind { unwind: 0 }
        ))
    );
}

/// An `invalid_request` item rejects the Kani group: every record, no harness, and the duplicate
/// names the driver's index of the first occurrence.
#[trace("FR-022-AC-7", "TC-033")]
#[test]
fn tc_033_an_invalid_kani_item_rejects_the_group_with_driver_indexes() {
    let fixture = fixture();
    let routed = [
        route(9, &fixture.rendered[0]),
        route(6, &fixture.rendered[0]),
        route(20, &fixture.rendered[1]),
    ];
    let generation = generate_step_one(fixture, &routed);
    assert_eq!(generation.rejected, [BackendKind::Kani]);
    // The rejected group retains the package-derived oracle crate and claim map.
    assert_eq!(
        generation
            .oracle_artifacts
            .as_ref()
            .map(|artifacts| artifacts
                .iter()
                .map(|artifact| artifact.path.as_str())
                .collect::<Vec<_>>()),
        Some(vec![
            "Cargo.toml",
            "src/lib.rs",
            "source-maps/lib.json",
            "claim-map.json"
        ])
    );
    assert_eq!(
        generation
            .items
            .iter()
            .map(|item| item.request_index)
            .collect::<Vec<_>>(),
        [6, 9, 20]
    );
    for item in &generation.items {
        let (record, harness) = kani_parts(&item.output);
        assert_eq!(record.request_index, item.request_index);
        assert!(harness.is_none(), "a rejected group has no harness");
    }
    let (duplicate, _) = kani_parts(&generation.items[1].output);
    assert_eq!(
        duplicate.disposition,
        ObligationDisposition::InvalidRequest {
            reason: InvalidObligationItem::DuplicateItem { first_index: 6 }
        }
    );
    let (valid, _) = kani_parts(&generation.items[2].output);
    assert!(matches!(
        valid.disposition,
        ObligationDisposition::Supported { .. }
    ));
}

/// An empty routed set is an empty result, whether or not a context is supplied.
#[trace("FR-022-AC-8", "TC-033")]
#[test]
fn tc_033_an_empty_routed_set_returns_an_empty_result() {
    let fixture = fixture();
    let input = admitted_routing_input(&fixture.package, &[]);
    for contexts in [
        GenerationContexts {
            kani: None,
            proof_jobs: &[],
        },
        kani_context("crate::subject", 1),
    ] {
        let generation = generate_routed(
            input.source,
            &input.package,
            &input.positions,
            &[],
            &contexts,
        )
        .expect("an empty routed set is accepted");
        assert!(generation.items.is_empty());
        assert!(generation.rejected.is_empty());
        assert!(generation.claim_map.is_none());
        assert!(generation.oracle_artifacts.is_none());
    }
}

/// Regeneration and slice order do not change the result, and the request index does not reach
/// the harness.
#[trace("FR-022-AC-9", "TC-033")]
#[test]
fn tc_033_output_is_deterministic_and_independent_of_the_request_index() {
    let fixture = fixture();
    let routed = step_one_routing(fixture);
    let input = admitted_routing_input(&fixture.package, &routed);
    let contexts = kani_context("crate::subject", 1);
    let generate = |items: &[RoutedGenerationItem]| {
        generate_routed(
            input.source,
            &input.package,
            &input.positions,
            items,
            &contexts,
        )
        .expect("same admitted package routes")
    };
    let first = generate(&routed);
    assert_eq!(first, generate(&routed));
    let mut reversed = routed.clone();
    reversed.reverse();
    assert_eq!(first, generate(&reversed));

    let low_route = [route(0, &fixture.rendered[0])];
    let high_route = [route(40, &fixture.rendered[0])];
    let same_input = admitted_routing_input(
        &fixture.package,
        &[low_route[0].clone(), high_route[0].clone()],
    );
    let contexts = kani_context("crate::subject", 1);
    let low = generate_routed(
        same_input.source,
        &same_input.package,
        &same_input.positions,
        &low_route,
        &contexts,
    )
    .expect("same admitted package routes low index");
    let high = generate_routed(
        same_input.source,
        &same_input.package,
        &same_input.positions,
        &high_route,
        &contexts,
    )
    .expect("same admitted package routes high index");
    let (low_record, low_harness) = kani_parts(&low.items[0].output);
    let (high_record, high_harness) = kani_parts(&high.items[0].output);
    let (low_harness, high_harness) = (
        low_harness.expect("the node renders"),
        high_harness.expect("the node renders"),
    );
    assert_eq!(low_harness.rust, high_harness.rust);
    assert_eq!(low_harness.record, high_harness.record);
    assert_eq!(low_harness.identity, high_harness.identity);
    assert_eq!(
        (low_record.request_index, high_record.request_index),
        (0, 40)
    );
    assert_eq!(low.items[0].backend, kani_backend());
    assert_eq!(high.items[0].backend, kani_backend());
}

/// The harness of the item at `position` in `generation`, which must render.
fn harness_at(generation: &RoutedGeneration, position: usize) -> &KaniScalarObligationHarness {
    kani_parts(&generation.items[position].output)
        .1
        .expect("the node renders")
}

/// A node routed alone and the same node routed among siblings of other operations get
/// byte-identical harnesses: a name depends only on siblings that share its readable stem.
#[trace("FR-022-AC-9", "TC-033")]
#[test]
fn tc_033_a_node_gets_identical_bytes_whatever_its_differently_named_siblings() {
    let fixture = fixture();
    let alone_route = [route(0, &fixture.rendered[0])];
    let among_route = [
        route(3, &fixture.rendered[1]),
        alone_route[0].clone(),
        route(7, &fixture.rendered[2]),
    ];
    let input = admitted_routing_input(&fixture.package, &among_route);
    let contexts = kani_context("crate::subject", 1);
    let alone = generate_routed(
        input.source,
        &input.package,
        &input.positions,
        &alone_route,
        &contexts,
    )
    .expect("routes alone within the admitted request");
    let among = generate_routed(
        input.source,
        &input.package,
        &input.positions,
        &among_route,
        &contexts,
    )
    .expect("routes among siblings within the admitted request");
    assert_eq!(among.items[0].request_index, 0);
    assert_eq!(harness_at(&alone, 0), harness_at(&among, 0));
}

/// Two nodes of one operation share a readable stem and take ordinals in node-id order, so
/// swapping their request positions leaves each node's harness byte-identical.
#[trace("FR-022-AC-9", "TC-033")]
#[test]
fn tc_033_nodes_sharing_a_stem_take_stable_ordinals_in_node_order() {
    let (package, ids) = routed_two_parameter_package();
    let mut same_operation = [
        ids.resolve(&package::code_id(package::TWO_PARAMETER_SUM)),
        ids.resolve(&package::code_id(package::TWO_PARAMETER_LITERAL)),
    ];
    same_operation.sort();
    let [lower, higher] = &same_operation;
    let forward_routes = [route(0, lower), route(1, higher)];
    let swapped_routes = [route(2, higher), route(3, lower)];
    let input = admitted_routing_input(
        &package,
        &[
            forward_routes[0].clone(),
            forward_routes[1].clone(),
            swapped_routes[0].clone(),
            swapped_routes[1].clone(),
        ],
    );
    let generate = |routed: &[RoutedGenerationItem]| {
        generate_routed(
            input.source,
            &input.package,
            &input.positions,
            routed,
            &kani_context("crate::subject", 1),
        )
        .expect("routed generation succeeds")
    };
    let forward = generate(&forward_routes);
    let swapped = generate(&swapped_routes);
    assert_eq!(
        harness_at(&forward, 0).identity.operation_identity,
        harness_at(&forward, 1).identity.operation_identity
    );
    assert_eq!(harness_at(&forward, 0), harness_at(&swapped, 1));
    assert_eq!(harness_at(&forward, 1), harness_at(&swapped, 0));
    let lower_symbol = &harness_at(&forward, 0).identity.harness_symbol;
    let higher_symbol = &harness_at(&forward, 1).identity.harness_symbol;
    assert_ne!(lower_symbol, higher_symbol);
    assert!(
        lower_symbol.as_str().ends_with("_1_proof"),
        "{lower_symbol}"
    );
    assert!(
        higher_symbol.as_str().ends_with("_2_proof"),
        "{higher_symbol}"
    );
}

/// `x + 1` over `Int[0, 9]`, FSL's shape (a parameter typed by an `integer_range`
/// `bounded_domain` with binding-shaped `min`/`max` members), routes to Kani and is Supported
/// with a scalar harness ranging `x` over the inclusive `[0, 9]` domain (IR-297 with IR-296) and
/// the literal `1` at its own value (IR-302). No claim map
/// is supplied: the operation and domain are derived from the package alone (IR-294).
#[trace(
    "FR-014-AC-16",
    "FR-014-AC-17",
    "FR-022-AC-2",
    "FR-022-AC-10",
    "TC-024",
    "TC-033"
)]
#[test]
fn tc_033_bounded_increment_over_a_bounded_parameter_is_supported_with_a_scalar_harness() {
    let (package, ids) = routed_bounded_increment_package();
    let node_id = ids.resolve(&package::code_id(package::BOUNDED_INCREMENT));
    let routed = [route(0, &node_id)];
    let input = admitted_routing_input(&package, &routed);
    let generation = generate_routed(
        input.source,
        &input.package,
        &input.positions,
        &routed,
        &kani_context("crate::subject", 1),
    )
    .expect("routed generation succeeds");
    let [item] = generation.items.as_slice() else {
        panic!("one routed item, got {:?}", generation.items);
    };
    let (record, harness) = kani_parts(&item.output);
    assert!(
        matches!(record.disposition, ObligationDisposition::Supported { .. }),
        "{record:#?}"
    );
    let harness = harness.expect("a supported item carries its harness");
    assert_eq!(
        harness.identity.operation_identity,
        "filament.op.integer.add"
    );
    assert_eq!(
        harness
            .identity
            .arguments
            .iter()
            .map(|argument| (argument.minimum, argument.maximum))
            .collect::<Vec<_>>(),
        [(0, 9), (1, 1)]
    );
}

fn route_two_parameter(code: u32) -> RoutedGeneration {
    let (package, ids) = routed_two_parameter_package();
    let node_id = ids.resolve(&package::code_id(code));
    let routed = [route(0, &node_id)];
    let input = admitted_routing_input(&package, &routed);
    let generation = generate_routed(
        input.source,
        &input.package,
        &input.positions,
        &routed,
        &kani_context("crate::subject", 1),
    )
    .expect("routed generation succeeds");
    let [item] = generation.items.as_slice() else {
        panic!("one routed item, got {:?}", generation.items);
    };
    generation
}

/// How the generated source spells an `i64` bound.
fn lit(value: i64) -> String {
    format!("{value}_i64")
}

fn ranges(harness: &KaniScalarObligationHarness) -> Vec<(i64, i64)> {
    harness
        .identity
        .arguments
        .iter()
        .map(|argument| (argument.minimum, argument.maximum))
        .collect()
}

/// `a + b` over `a: Int[0, 9]` and `b: Int[10, 20]` with the result typed `[0, 29]` routes to
/// Kani and is Supported: the harness ranges each argument over its own operand's bound and its
/// generated source asserts the result against the result bound (IR-298). `-e` over `[1, 9]` with
/// a `[-9, -1]` result and `e * f` over `[1, 9]` and `[100, 200]` with a `[100, 1800]` result are
/// Supported too: operand bounds need not lie inside the result bound. A literal operand has no
/// bound of its own and is ranged at its own value.
#[trace("FR-014-AC-20", "FR-014-AC-24", "FR-022-AC-13", "TC-024", "TC-033")]
#[test]
fn tc_033_bounded_parameters_are_supported_with_a_per_operand_scalar_harness() {
    for (code, identity, expected, result) in [
        (
            package::TWO_PARAMETER_SUM,
            "filament.op.integer.add",
            vec![(0, 9), (10, 20)],
            (0, 29),
        ),
        (
            package::TWO_PARAMETER_LITERAL,
            "filament.op.integer.add",
            vec![(0, 9), (1, 1)],
            (0, 29),
        ),
        (
            package::BOUNDED_NEGATE,
            "filament.op.integer.negate",
            vec![(1, 9)],
            (-9, -1),
        ),
        (
            package::BOUNDED_PRODUCT,
            "filament.op.integer.mul",
            vec![(1, 9), (100, 200)],
            (100, 1800),
        ),
        (
            package::TWO_PARAMETER_WIDE,
            "filament.op.integer.add",
            vec![(0, 9), (0, 50)],
            (0, 29),
        ),
    ] {
        let generation = route_two_parameter(code);
        let (record, harness) = kani_parts(&generation.items[0].output);
        assert!(
            matches!(record.disposition, ObligationDisposition::Supported { .. }),
            "node {code}: {record:#?}"
        );
        let harness = harness.expect("a supported item carries its harness");
        assert_eq!(harness.identity.operation_identity, identity);
        assert_eq!(ranges(&harness), expected, "node {code}");
        let (lower, upper) = result;
        assert!(
            harness.rust.contents.contains(&format!(
                "exact >= i128::from({}) && exact <= i128::from({});",
                lit(lower),
                lit(upper)
            )),
            "node {code}: the result assertion names the result bound"
        );
        let names: &[&str] = if expected.len() == 1 {
            &["operand"]
        } else {
            &["left", "right"]
        };
        for (name, (minimum, maximum)) in names.iter().zip(expected) {
            assert!(
                harness.rust.contents.contains(&format!(
                    "kani::assume({name} >= {} && {name} <= {});",
                    lit(minimum),
                    lit(maximum)
                )),
                "node {code}: {name} is assumed over its own range"
            );
        }
    }
}

/// A `reference` operand typed by a plain scalar type beside bounded typing is `RequiresBound`
/// with no harness: `x + y` (`x` bounded, `y` plain, result bounded), `y + y`, and `x + y` with a
/// scalar-typed result.
#[trace("FR-014-AC-25", "FR-022-AC-13", "TC-033")]
#[test]
fn tc_033_a_plain_typed_reference_operand_is_requires_bound_with_no_harness() {
    for code in [
        package::TWO_PARAMETER_UNBOUNDED_OPERAND,
        package::TWO_PARAMETER_PLAIN_PAIR,
        package::TWO_PARAMETER_PLAIN_SCALAR_RESULT,
    ] {
        let generation = route_two_parameter(code);
        let (record, harness) = kani_parts(&generation.items[0].output);
        assert!(
            matches!(
                record.disposition,
                ObligationDisposition::RequiresBound { .. }
            ),
            "node {code}: {record:#?}"
        );
        assert!(harness.is_none(), "node {code}: no harness");
    }
}

fn route_fsl_shaped(code: u32) -> RoutedGeneration {
    let mut builder = package::fsl_shaped_package();
    builder.expression_occurrences();
    let (package, ids) = builder.admit_resolved();
    route_fsl_shaped_in(&package, &ids, code)
}

fn route_fsl_shaped_in(
    package: &CheckedPackageV2,
    ids: &package::FixtureIds,
    code: u32,
) -> RoutedGeneration {
    let node_id = ids.resolve(&package::code_id(code));
    let routed = [route(0, &node_id)];
    let input = admitted_routing_input(package, &routed);
    let generation = generate_routed(
        input.source,
        &input.package,
        &input.positions,
        &routed,
        &kani_context("crate::subject", 1),
    )
    .expect("routed generation succeeds");
    let [item] = generation.items.as_slice() else {
        panic!("one routed item, got {:?}", generation.items);
    };
    generation
}

fn fsl_shaped_routing_input_in<'a>(
    package: &'a CheckedPackageV2,
    ids: &package::FixtureIds,
    requests: &[(usize, u32)],
) -> (Vec<RoutedGenerationItem>, AdmittedRoutingInput<'a>) {
    let routed = requests
        .iter()
        .map(|(index, code)| route(*index, &ids.resolve(&package::code_id(*code))))
        .collect::<Vec<_>>();
    let input = admitted_routing_input(package, &routed);
    (routed, input)
}

/// Routed operand refusals produce no harness and leave an independently supported sibling's
/// record, harness and claim unchanged. InvalidBody is covered at the inference/lowering seam:
/// the checked V2 reader rejects malformed bodies before a package can enter routed generation.
#[trace("FR-014-AC-46", "FR-015-AC-104", "TC-033")]
#[test]
fn tc_033_routed_operand_refusals_leave_healthy_sibling_unchanged() {
    const DIVISION: u32 = 9_300_001;
    const NESTED: u32 = 9_300_002;
    const NESTED_NARROW: u32 = 9_300_003;

    let mut builder = package::fsl_shaped_package();
    let integer = package::key(package::T_INTEGER);
    let division_law =
        package::integer_division_definition(filament_exact::DivisionProfile::Truncating);
    builder.select_definition(division_law.clone());
    let division = package::application(
        "binary",
        package::op_full(
            "filament.op.integer.div",
            vec![package::law("integer_division", division_law)],
            None,
            None,
        ),
        &integer,
        vec![
            package::reference(&package::key(package::FSL_PARAM_X)),
            package::reference(&package::key(package::FSL_LITERAL_TWO)),
        ],
    );
    builder.application_bounded(DIVISION, "expression", "binary", &integer, division, &[]);
    let nested = package::application(
        "binary",
        package::op("filament.op.integer.add"),
        &integer,
        vec![
            package::reference(&package::key(DIVISION)),
            package::reference(&package::key(package::FSL_LITERAL_TWO)),
        ],
    );
    builder.application_bounded(NESTED, "expression", "binary", &integer, nested, &[]);
    let division_bound = builder.bound(&package::Bound::Integer(0, 10));
    builder.narrow(NESTED_NARROW, &package::key(NESTED), &division_bound);
    builder.expression_occurrences();
    let (checked, ids) = builder.admit_resolved();

    let (routed, input) = fsl_shaped_routing_input_in(
        &checked,
        &ids,
        &[
            (0, NESTED),
            (1, package::FSL_PLUS_TEXT),
            (2, package::FSL_SHARED),
        ],
    );
    let combined = generate_routed(
        input.source,
        &input.package,
        &input.positions,
        &routed,
        &kani_context("crate::subject", 1),
    )
    .expect("the routed FSL-shaped batch is admitted");
    let (division_record, division_harness) = kani_parts(&combined.items[0].output);
    assert!(
        matches!(
            division_record.disposition,
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::OracleRefused {
                    refusal: ExactScalarRefusal::OperandUnsupported { .. }
                }
            }
        ),
        "division operand refusal: {division_record:#?}"
    );
    assert!(
        division_harness.is_none(),
        "unsupported operand emits no harness"
    );

    let (type_record, type_harness) = kani_parts(&combined.items[1].output);
    assert!(
        matches!(
            type_record.disposition,
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::OracleRefused {
                    refusal: ExactScalarRefusal::OperandTypeMismatch { .. }
                }
            }
        ),
        "operand type mismatch: {type_record:#?}"
    );
    assert!(type_harness.is_none(), "type mismatch emits no harness");

    let sibling_node = ids.resolve(&package::code_id(package::FSL_SHARED));
    let (sibling_record, sibling_harness) = kani_parts(&combined.items[2].output);
    assert!(matches!(
        sibling_record.disposition,
        ObligationDisposition::Supported { .. }
    ));
    let sibling_harness = sibling_harness.expect("healthy sibling has its harness");

    let isolated = generate_routed(
        input.source,
        &input.package,
        &input.positions,
        &[routed[2].clone()],
        &kani_context("crate::subject", 1),
    )
    .expect("the supported sibling generates alone against the same admitted package");
    let (isolated_record, isolated_harness) = kani_parts(&isolated.items[0].output);
    let isolated_harness = isolated_harness.expect("isolated healthy sibling has its harness");
    assert_eq!(
        sibling_record, isolated_record,
        "sibling record is unchanged"
    );
    assert_eq!(
        sibling_harness, isolated_harness,
        "sibling harness is unchanged"
    );
    let claim = |generation: &RoutedGeneration| {
        generation
            .claim_map
            .as_ref()
            .and_then(|claims| {
                claims
                    .items
                    .iter()
                    .find(|item| item.node_id == sibling_node)
            })
            .expect("healthy sibling claim is present")
            .clone()
    };
    assert_eq!(
        claim(&combined),
        claim(&isolated),
        "sibling claim is unchanged"
    );
}

/// The three functions the driver compiles through real FSL, in the shape FSL emits them (a
/// literal as a reference to its own `value` node, the declared bounded result on a narrowing
/// `conversion` that consumes the plain-typed arithmetic node), each route to Kani and are
/// Supported: `x + 1` over `x: Int[0, 9]` into `Int[0, 10]` ranges `x` over `[0, 9]` and the
/// literal at its own value `[1, 1]`; `x + y` over `Int[0, 9]` and `Int[10, 20]` into
/// `Int[10, 29]` ranges each over its own bound; `-z` over `Int[0, 9]` into `Int[-9, 0]` ranges
/// `z` over `[0, 9]`. Each harness asserts the result against the conversion's bound.
#[trace(
    "FR-014-AC-26",
    "FR-014-AC-27",
    "FR-015-AC-16",
    "FR-022-AC-15",
    "TC-033"
)]
#[test]
fn tc_033_fsl_shaped_increment_sum_and_negation_are_supported() {
    for (code, identity, expected, result) in [
        (
            package::FSL_INC,
            "filament.op.integer.add",
            vec![(0, 9), (1, 1)],
            (0, 10),
        ),
        (
            package::FSL_ADD,
            "filament.op.integer.add",
            vec![(0, 9), (10, 20)],
            (10, 29),
        ),
        (
            package::FSL_NEGATE,
            "filament.op.integer.negate",
            vec![(0, 9)],
            (-9, 0),
        ),
    ] {
        let generation = route_fsl_shaped(code);
        let (record, harness) = kani_parts(&generation.items[0].output);
        assert!(
            matches!(record.disposition, ObligationDisposition::Supported { .. }),
            "node {code}: {record:#?}"
        );
        let harness = harness.expect("a supported item carries its harness");
        assert_eq!(harness.identity.operation_identity, identity);
        assert_eq!(ranges(&harness), expected, "node {code}");
        let (lower, upper) = result;
        assert!(
            harness.rust.contents.contains(&format!(
                "exact >= i128::from({}) && exact <= i128::from({});",
                lit(lower),
                lit(upper)
            )),
            "node {code}: the result assertion names the conversion's bound"
        );
    }
}

/// In the same FSL shape, a plain-Integer parameter beside a bounded one (`x + p`) and a reference
/// to a `value` node whose body is not a literal each settle `requires_bound` with no harness.
/// With two represented conversions, the routed package uses the caller's selected first
/// conversion rather than inferring an ambiguous result from the shared expression node.
#[trace(
    "FR-014-AC-28",
    "FR-014-AC-29",
    "FR-014-AC-32",
    "FR-022-AC-15",
    "TC-033"
)]
#[test]
fn tc_033_fsl_shaped_plain_operands_refuse_and_selected_narrowing_generates() {
    for code in [package::FSL_PLAIN_OPERAND, package::FSL_NOT_LITERAL_OPERAND] {
        let generation = route_fsl_shaped(code);
        let (record, harness) = kani_parts(&generation.items[0].output);
        assert!(
            matches!(
                record.disposition,
                ObligationDisposition::RequiresBound { .. }
            ),
            "node {code}: {record:#?}"
        );
        assert!(harness.is_none(), "node {code}: no harness");
    }
    let generation = route_fsl_shaped(package::FSL_TWICE_NARROWED);
    let (record, harness) = kani_parts(&generation.items[0].output);
    assert!(
        matches!(record.disposition, ObligationDisposition::Supported { .. }),
        "{record:#?}"
    );
    let harness = harness.expect("selected first narrow generates");
    assert!(harness
        .rust
        .contents
        .contains("exact >= i128::from(10_i64) && exact <= i128::from(29_i64);"));
}

const NESTED_QSL_SOURCE: &str = "language \"ix:native\" edition \"1-draft\";\n\
profile v = \"filament.value.complete/v1\";\n\
function add_nested using v(x: Int[0, 9]): Int[0, 20] pure { (x + 1) + 1 }\n\
function multiply_negative using v(x: Int[1, 9]): Int[-9, -1] pure { x * -1 }\n\
function negate_nested using v(x: Int[0, 9]): Int[-10, -1] pure { -(x + 1) }\n\
function plain_add_nested using v(x: Int[0, 9], p: Integer): Integer pure { (x + p) + 1 }\n\
function plain_negate_nested using v(x: Int[0, 9], p: Integer): Integer pure { -(x + p) }\n\
function huge_nested using v(x: Int[0, 9]): Int[0, 9] pure { (x + 100000000000000000000000) + -100000000000000000000000 }\n";

fn compile_with_owners(
    request: fsl_replay::CompileRequest<'_>,
) -> Result<fsl_replay::EmittedUnit, fsl_replay::ReplayRefusal> {
    let cancel = filament_exact::Cancel::new();
    let bounds =
        filament_exact::Bounds::new(fsl_foundation::setting::default_value_limits(), cancel);
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24);
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage, "storage.builder_bytes"),
    );
    fsl_replay::compile_package(request, &exec)
}

#[test]
#[trace("FSpec-FR-322-AC-66", "FSpec-FR-840-AC-6")]
fn routed_proof_job_selects_the_original_local_protocol_target() {
    let model = crate::kani_obligations_symbolic_domains::model_document().to_string();
    let models = crate::model_packages([model.as_bytes()]);
    let compile = |selected: &str| {
        let decoy = if selected == "Fill" { "Store" } else { "Fill" };
        let source = format!(
            r#"language "ix:native" edition "1-draft";
profile v = "filament.model.complete/v1";
profile p = "filament.protocol.finite-global/v1";
model M = "ir268.test/domain";

function decoy using v(): Boolean pure {{ protocol {decoy} }}
function refers using v(): Boolean pure {{ protocol {selected} }}
protocol Fill using p over (input: M::Node) on origin {{
    role Actor on M::Node;
    run sequence Main {{ }}
    finish End as (outcome: Boolean) {{ true }};
}}
protocol Store using p over (input: M::Node) on origin {{
    role Actor on M::Node;
    run sequence Main {{ }}
    finish End as (outcome: Boolean) {{ true }};
}}
"#
        );
        compile_with_owners(fsl_replay::CompileRequest::new(
            fsl_replay::CompileUnit {
                source: SourceIdentity::new("test", "routed-protocol.native"),
                package_name: "routed-protocol".to_owned(),
                path: "routed-protocol.native",
                bytes: source.as_bytes(),
            },
            &models,
            &DependencyInput::default(),
            StageLimits::default(),
            ReplayLimits::default(),
        ))
        .expect("FSL emits the authored protocol reference")
    };
    let original = compile("Fill");
    let changed = compile("Store");
    assert_ne!(original.package().bytes(), changed.package().bytes());

    let (bounds, storage) = owner_pair();
    let read = |emitted: &fsl_replay::EmittedUnit| {
        let mut evidence = emitted.evidence().clone();
        fsl_replay_spine::spine::bind::supply_model_admission_documents(&models, &mut evidence)
            .expect("keep the actual model evidence used at source admission");
        match filament_contract_model::read_checked_package_bounded(
            emitted.package().bytes(),
            CheckedPackageReadLimits::bounded(),
            &evidence,
            &bounds,
            &storage,
        ) {
            filament_contract_model::CheckedPackageDispatchResult::AdmittedV2(package) => package,
            other => panic!("strict admission must accept the original FSL output: {other:?}"),
        }
    };
    let admitted = read(&original);
    let independent = read(&original);
    let changed_admission = read(&changed);
    assert_eq!(admitted, independent);
    assert!(!std::ptr::eq(admitted.as_ref(), independent.as_ref()));

    let select = |package: &CheckedPackageV2,
                  name: &str,
                  expected: &str,
                  foreign: Option<&CheckedPackageV2>| {
        use filament_contract_model::{CheckedNodeKind, ProtocolForm};
        use fsl_package::proof::{Occurrence, ProofJob};
        use fsl_package::{AnalysisView, BarePackage, ObligationIdentity};

        let bare = BarePackage::new(package);
        let function = bare
            .value_function(name)
            .expect("the authored Boolean function");
        let body = bare
            .value_function_clause(&function, &bounds, &storage)
            .expect("the selected body fits the original limits")
            .expect("the selected function retains its checked body");
        let body_key =
            fsl_package::wire_id::try_structural_id_bounded(&body.node, &bounds, &storage)
                .expect("the original body has a structural identity");
        let carrier = package
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| package.structural_key(&node.node_id) == Some(&body_key))
            .expect("the admitted graph retains the selected body");
        assert_eq!(
            package.node_kind(&carrier.node_id),
            Some(CheckedNodeKind::Protocol(ProtocolForm::ProtocolReference)),
        );
        let [site] = carrier.occurrences.as_slice() else {
            panic!("the selected carrier has one authored reference");
        };
        let occurrence = Occurrence::from_checked(package, &carrier.node_id, site)
            .expect("the reference belongs to its admitted package");
        let job = ProofJob::for_function(occurrence, &function, &bounds, &storage)
            .expect("the exact original Boolean body supplies the proof");
        let obligation = ObligationIdentity::new(
            body.node,
            None,
            u32::try_from(occurrence.site().ordinal).unwrap(),
        );
        let requirement = filament_contract_codegen::RoutedRequirement {
            occurrence: filament_contract_codegen::RequirementOccurrence {
                node_id: occurrence.node().clone(),
                role: occurrence.site().role.clone(),
                ordinal: occurrence.site().ordinal,
            },
            result_bound: carrier.semantic_type.clone(),
            conversion_context: None,
            path_condition: Vec::new(),
        };
        let routed = route(0, occurrence.node())
            .with_checked_value_clause(function.node.clone(), obligation.clone())
            .with_requirement(requirement.clone());
        let selected = routed
            .check_proof_job(package, &job, (&bounds, &storage))
            .expect("Codegen accepts the original routed proof job");
        let [selected] = selected.as_slice() else {
            panic!("the original function reaches one checked protocol target");
        };
        assert!(std::ptr::eq(selected.carrier().package(), package));
        assert!(std::ptr::eq(selected.carrier().original(), carrier));
        assert_eq!(
            selected
                .target()
                .declaration
                .as_ref()
                .unwrap()
                .qualified_name[0]
                .as_ref(),
            expected
        );
        if let Some(foreign) = foreign {
            let mut wrong_site = requirement;
            wrong_site.occurrence.ordinal += 1;
            let wrong_site_route = routed.clone().with_requirement(wrong_site);
            assert!(matches!(
                wrong_site_route.check_proof_job(package, &job, (&bounds, &storage)),
                Err(filament_contract_codegen::RoutedProofRefusal::Occurrence)
            ));

            let decoy = bare
                .value_function("decoy")
                .expect("a distinct checked function");
            let wrong_function_route = routed
                .clone()
                .with_checked_value_clause(decoy.node.clone(), obligation.clone());
            assert!(matches!(
                wrong_function_route.check_proof_job(package, &job, (&bounds, &storage)),
                Err(filament_contract_codegen::RoutedProofRefusal::Occurrence)
            ));

            let decoy_body = bare
                .value_function_clause(&decoy, &bounds, &storage)
                .unwrap()
                .expect("the decoy's checked body");
            assert_ne!(&decoy_body.node, obligation.node());
            let wrong_obligation_route = routed.clone().with_checked_value_clause(
                function.node.clone(),
                ObligationIdentity::new(decoy_body.node.clone(), None, obligation.ordinal()),
            );
            assert!(matches!(
                wrong_obligation_route.check_proof_job(package, &job, (&bounds, &storage)),
                Err(filament_contract_codegen::RoutedProofRefusal::Occurrence)
            ));

            let decoy_key = fsl_package::wire_id::try_structural_id_bounded(
                &decoy_body.node,
                &bounds,
                &storage,
            )
            .unwrap();
            let decoy_occurrence = Occurrence::from_checked(
                package,
                &decoy_key,
                &filament_contract_model::CheckedOccurrence {
                    role: CheckedOccurrenceRole::Expression,
                    ordinal: 0,
                },
            )
            .expect("the decoy's admitted reference occurrence");
            let decoy_job = ProofJob::for_function(decoy_occurrence, &decoy, &bounds, &storage)
                .expect("a genuine sibling proof job");
            assert!(matches!(
                routed.check_proof_job(package, &decoy_job, (&bounds, &storage)),
                Err(filament_contract_codegen::RoutedProofRefusal::Occurrence)
            ));

            assert!(matches!(
                routed.check_proof_job(foreign, &job, (&bounds, &storage)),
                Err(filament_contract_codegen::RoutedProofRefusal::Package)
            ));
        }
        package
            .structural_key(&selected.target().node_id)
            .unwrap()
            .clone()
    };
    let original_key = select(&admitted, "refers", "Fill", Some(&independent));
    let opposite_key = select(&admitted, "decoy", "Store", None);
    assert_ne!(original_key, opposite_key);
    assert_ne!(
        original_key,
        select(&changed_admission, "refers", "Store", None)
    );
}

#[test]
#[trace("FSpec-FR-840-AC-6", "FR-015-AC-196")]
fn a_named_value_proof_loan_refuses_the_same_occurrences_completion_job() {
    use fsl_package::proof::{Occurrence, ProofJob};
    use fsl_package::{AnalysisView, ObligationIdentity};

    super::kani_population_material::with_imported_model(
        super::kani_population_material::model(),
        r#"profile proof_value = "filament.value.complete/v1";"#,
        "function selected using proof_value(input: Boolean): Boolean pure { not input }",
        1 << 26,
        |bare, _, _, bounds, storage| {
            let package = bare.package();
            let function = bare.value_function("selected").unwrap();
            let body = bare
                .value_function_clause(&function, bounds, storage)
                .unwrap()
                .unwrap();
            let claim = body.named_value_occurrence(bounds).unwrap().unwrap();
            let node =
                fsl_package::wire_id::try_structural_id_bounded(claim.node(), bounds, storage)
                    .unwrap();
            let site = filament_contract_model::CheckedOccurrence {
                role: CheckedOccurrenceRole::from_wire(claim.origin().role().as_str()).unwrap(),
                ordinal: claim.origin().ordinal(),
            };
            let occurrence = Occurrence::from_checked(package, &node, &site).unwrap();
            let validity =
                ProofJob::for_function_value_validity(occurrence, &function, bounds, storage)
                    .unwrap();
            let completion =
                ProofJob::for_function(occurrence, &function, bounds, storage).unwrap();
            let route = route(0, occurrence.node())
                .with_checked_value_clause(
                    function.node,
                    ObligationIdentity::from_claim_occurrence(claim).unwrap(),
                )
                .with_requirement(filament_contract_codegen::RoutedRequirement {
                    occurrence: filament_contract_codegen::RequirementOccurrence {
                        node_id: occurrence.node().clone(),
                        role: site.role,
                        ordinal: site.ordinal,
                    },
                    result_bound: occurrence.original().semantic_type.clone(),
                    conversion_context: None,
                    path_condition: Vec::new(),
                });
            let identities = bare.identities().unwrap();
            route
                .loan_proof_job(package, &validity, identities, (bounds, storage))
                .expect("the original truth job supplies this route");
            route
                .check_proof_job(package, &completion, (bounds, storage))
                .expect("the completion job still has the same package and occurrence");
            assert!(matches!(
                route.loan_proof_job(package, &completion, identities, (bounds, storage)),
                Err(filament_contract_codegen::RoutedProofRefusal::Occurrence)
            ));
        },
    );
}

fn nested_fsl_package() -> CheckedPackageV2 {
    let compiled = compile_with_owners(fsl_replay::CompileRequest::new(
        fsl_replay::CompileUnit {
            source: SourceIdentity::new("test", "ir306-nested.native"),
            package_name: "ir306-nested".to_owned(),
            path: "ir306-nested.native",
            bytes: NESTED_QSL_SOURCE.as_bytes(),
        },
        &crate::empty_model_packages(),
        &DependencyInput::default(),
        StageLimits::default(),
        ReplayLimits::default(),
    ))
    .expect("nested operand fixture compiles through FSL's public facade");
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    match CheckedPackageV2::read(
        compiled.package().bytes(),
        CheckedPackageReadLimits::bounded(),
        &evidence,
    ) {
        CheckedPackageV2ReadResult::Admitted(package) => *package,
        other => panic!("FSL-emitted nested operand package is admitted by IR: {other:?}"),
    }
}

fn deep_fsl_package() -> CheckedPackageV2 {
    let expression = (0..66).fold("x".to_owned(), |value, _| format!("({value} + 0)"));
    let source = format!(
        "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\nfunction deep_nested using v(x: Int[0, 9]): Int[0, 9] pure {{ {expression} }}\nfunction sibling using v(x: Int[0, 9]): Int[0, 10] pure {{ x + 1 }}\n"
    );
    let compiled = compile_with_owners(fsl_replay::CompileRequest::new(
        fsl_replay::CompileUnit {
            source: SourceIdentity::new("test", "ir306-deep.native"),
            package_name: "ir306-deep".to_owned(),
            path: "ir306-deep.native",
            bytes: source.as_bytes(),
        },
        &crate::empty_model_packages(),
        &DependencyInput::default(),
        StageLimits::default(),
        ReplayLimits::default(),
    ))
    .expect("deep operand fixture compiles through FSL's public facade");
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    match CheckedPackageV2::read(
        compiled.package().bytes(),
        CheckedPackageReadLimits::bounded(),
        &evidence,
    ) {
        CheckedPackageV2ReadResult::Admitted(package) => *package,
        other => panic!("FSL-emitted deep operand package is admitted by IR: {other:?}"),
    }
}

fn wide_fsl_package() -> CheckedPackageV2 {
    fn product_tree(start: u128, count: u128) -> String {
        if count == 1 {
            return format!("(x * {})", 10_u128.pow(38) - start);
        }
        let half = count / 2;
        format!(
            "({} * {})",
            product_tree(start, half),
            product_tree(start + half, count - half)
        )
    }
    let wide_product = product_tree(0, 40);
    let source = format!(
        "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\nfunction wide_nested using v(x: Int[1, 1]): Int[0, 0] pure {{ ({wide_product}) - ({wide_product}) }}\n"
    );
    let compiled = compile_with_owners(fsl_replay::CompileRequest::new(
        fsl_replay::CompileUnit {
            source: SourceIdentity::new("test", "ir306-wide.native"),
            package_name: "ir306-wide".to_owned(),
            path: "ir306-wide.native",
            bytes: source.as_bytes(),
        },
        &crate::empty_model_packages(),
        &DependencyInput::default(),
        StageLimits::default(),
        ReplayLimits::default(),
    ))
    .expect("wide endpoint fixture compiles through FSL's public facade");
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    match CheckedPackageV2::read(
        compiled.package().bytes(),
        CheckedPackageReadLimits::bounded(),
        &evidence,
    ) {
        CheckedPackageV2ReadResult::Admitted(package) => *package,
        other => panic!("FSL-emitted wide operand package is admitted by IR: {other:?}"),
    }
}

/// The byte ceiling the oversized work fixture is emitted and read under.
const WORK_PACKAGE_BYTES: u64 = 32 << 20;

fn work_fsl_package() -> CheckedPackageV2 {
    fn balanced(start: u64, count: u64) -> String {
        if count == 1 {
            // Internal groups preserve the balanced shape; additive leaves need no extra
            // parentheses, keeping the source inside FSL's default syntax-node limit.
            return format!("x + {start}");
        }
        let half = count / 2;
        format!(
            "({} + {})",
            balanced(start, half),
            balanced(start + half, count - half)
        )
    }
    let expression = format!("({}) + 0", balanced(0, 2049));
    let source = format!(
        "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\nfunction work_nested using v(x: Int[0, 0]): Int[0, 2098176] pure {{ {expression} }}\nfunction sibling using v(x: Int[0, 9]): Int[0, 10] pure {{ x + 1 }}\n"
    );
    let compiled = compile_with_owners(fsl_replay::CompileRequest::new(
        fsl_replay::CompileUnit {
            source: SourceIdentity::new("test", "ir306-work.native"),
            package_name: "ir306-work".to_owned(),
            path: "ir306-work.native",
            bytes: source.as_bytes(),
        },
        &crate::empty_model_packages(),
        &DependencyInput::default(),
        // One value_validity record per application (4097 here) takes this fixture to 20,578,692
        // bytes, past FSL's default 16 MiB emit output limit (16,777,216). 32 MiB is a ceiling with
        // headroom, not the measured size. Only this oversized fixture raises it.
        StageLimits::default()
            .with_named("emit.output_bytes", WORK_PACKAGE_BYTES)
            .expect("emit.output_bytes is a stage limit"),
        ReplayLimits::default(),
    ))
    .expect("high-work operand fixture compiles through FSL's public facade");
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    match CheckedPackageV2::read(
        compiled.package().bytes(),
        CheckedPackageReadLimits {
            bytes: WORK_PACKAGE_BYTES,
            ..CheckedPackageReadLimits::bounded()
        },
        &evidence,
    ) {
        CheckedPackageV2ReadResult::Admitted(package) => *package,
        other => panic!("FSL-emitted high-work operand package is admitted by IR: {other:?}"),
    }
}

fn fsl_function_application(package: &CheckedPackageV2, function: &str) -> CheckedNodeId {
    let declaration = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            node.declaration.as_ref().is_some_and(|declaration| {
                declaration.qualified_name.len() == 1
                    && declaration.qualified_name[0].as_ref() == function
            })
        })
        .unwrap_or_else(|| panic!("FSL output declares {function}"));
    let CheckedTerm::Aggregate { members, .. } = &declaration.body else {
        panic!("FSL function {function} has aggregate members");
    };
    let body_id = members
        .iter()
        .find_map(|member| match member {
            CheckedTerm::Binding { name, value, .. } if name.as_ref() == "body" => {
                reference_target(value)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("FSL function {function} has a body binding"))
        .clone();
    let body_node = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| node.node_id == body_id)
        .unwrap_or_else(|| panic!("FSL function {function} body is in the graph"));
    if body_node.semantic_form.as_ref() == "conversion" {
        application_arguments(&body_node.body)
            .and_then(|arguments| arguments.first())
            .and_then(reference_target)
            .unwrap_or_else(|| panic!("FSL narrowing references its application"))
            .clone()
    } else {
        body_id
    }
}

fn route_fsl_function(package: &CheckedPackageV2, function: &str) -> RoutedGeneration {
    let node_id = fsl_function_application(package, function);
    let routed = [route(0, &node_id)];
    let input = admitted_routing_input(package, &routed);
    let generation = generate_routed(
        input.source,
        &input.package,
        &input.positions,
        &routed,
        &kani_context("crate::subject", 1),
    )
    .expect("FSL-emitted application routes through public generation");
    let [item] = generation.items.as_slice() else {
        panic!("one routed FSL application, got {:?}", generation.items);
    };
    generation
}

fn route_fsl_functions(
    package: &CheckedPackageV2,
    functions: &[&str],
    read_limits: CheckedPackageReadLimits,
) -> RoutedGeneration {
    let routed = functions
        .iter()
        .enumerate()
        .map(|(index, function)| route(index, &fsl_function_application(package, function)))
        .collect::<Vec<_>>();
    let input = admitted_routing_input_with_limits(package, &routed, read_limits, &[]);
    generate_routed(
        input.source,
        &input.package,
        &input.positions,
        &routed,
        &kani_context("crate::subject", 1),
    )
    .expect("FSL-emitted applications route through public generation")
}

/// The FSL compiler emits nested applications as references to plain-Integer expression nodes;
/// only leaves carry the authored bounded parameter or literal. Each routed outer operation must
/// infer a finite range through that graph, while a plain-Integer parameter at any nested depth
/// remains a typed refusal.
#[trace(
    "FR-014-AC-45",
    "FR-014-AC-46",
    "FR-015-AC-103",
    "FR-015-AC-104",
    "TC-024",
    "TC-033"
)]
#[test]
fn tc_033_fsl_emitted_nested_integer_operands_are_bounded_or_require_bounds() {
    let package = nested_fsl_package();
    for (function, identity, expected, result) in [
        (
            "add_nested",
            "filament.op.integer.add",
            vec![(1, 10), (1, 1)],
            (0, 20),
        ),
        (
            "multiply_negative",
            "filament.op.integer.mul",
            vec![(1, 9), (-1, -1)],
            (-9, -1),
        ),
        (
            "negate_nested",
            "filament.op.integer.negate",
            vec![(1, 10)],
            (-10, -1),
        ),
    ] {
        let generation = route_fsl_function(&package, function);
        let (record, harness) = kani_parts(&generation.items[0].output);
        assert!(
            matches!(record.disposition, ObligationDisposition::Supported { .. }),
            "FSL function {function} must be Supported: {record:#?}"
        );
        let harness = harness.expect("Supported nested operation carries a harness");
        assert_eq!(harness.identity.operation_identity, identity, "{function}");
        assert_eq!(ranges(&harness), expected, "{function}");
        let [inferred] = harness.identity.inferred_operands.as_slice() else {
            panic!("{function} records one inferred operand source");
        };
        let inferred_position = usize::from(function == "multiply_negative");
        assert_eq!(
            inferred.position, inferred_position,
            "{function} inferred argument position"
        );
        assert_eq!(
            (inferred.lower.as_str(), inferred.upper.as_str()),
            match function {
                "multiply_negative" => ("-1", "-1"),
                _ => ("1", "10"),
            },
            "{function} exact inferred endpoints"
        );
        let outer = package
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| node.node_id == harness.identity.node_id)
            .expect("routed node is in the admitted graph");
        assert_eq!(
            &inferred.source_node_id,
            application_arguments(&outer.body)
                .and_then(|arguments| arguments.get(inferred_position))
                .and_then(reference_target)
                .expect("outer body references its direct nested expression"),
            "{function} identity names the direct nested expression"
        );
        assert!(
            harness.rust.contents.contains(&format!(
                "exact >= i128::from({}) && exact <= i128::from({});",
                lit(result.0),
                lit(result.1)
            )),
            "{function} asserts the outer declared result interval"
        );
        let claim = generation
            .claim_map
            .as_ref()
            .and_then(|claims| {
                claims
                    .items
                    .iter()
                    .find(|claim| claim.node_id == harness.identity.node_id)
            })
            .expect("the routed outer application has a scalar claim");
        assert!(
            matches!(
                claim.operation.provenance,
                filament_contract_codegen::OperationProvenance::IrConfirmed
            ),
            "{function} claim is IR-confirmed: {claim:#?}"
        );
    }

    for function in ["plain_add_nested", "plain_negate_nested"] {
        let generation = route_fsl_function(&package, function);
        let (record, harness) = kani_parts(&generation.items[0].output);
        assert!(
            matches!(
                record.disposition,
                ObligationDisposition::RequiresBound { .. }
            ),
            "nested plain parameter in {function} requires a bound: {record:#?}"
        );
        assert!(harness.is_none(), "{function} emits no harness");
    }

    let generation = route_fsl_function(&package, "huge_nested");
    let (huge, harness) = kani_parts(&generation.items[0].output);
    assert_eq!(
        huge.disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::DomainNotRepresentableInI64 {
                operation_identity: "filament.op.integer.add".to_owned(),
                lower: "100000000000000000000000".to_owned(),
                upper: "100000000000000000000009".to_owned(),
            }
        }
    );
    assert!(
        harness.is_none(),
        "out-of-i64 inferred range emits no harness"
    );
}

#[trace("FR-014-AC-46", "FR-015-AC-104", "TC-024", "TC-033")]
#[test]
fn tc_033_fsl_nested_operand_depth_limit_is_typed_and_keeps_sibling_supported() {
    let package = deep_fsl_package();
    let generation = route_fsl_function(&package, "deep_nested");
    let (record, harness) = kani_parts(&generation.items[0].output);
    assert!(matches!(
        record.disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::OracleRefused {
                refusal: ExactScalarRefusal::OperandRangeLimitExceeded {
                    resource_kind: filament_contract_codegen::OperandRangeLimitKind::Depth,
                    limit: 64,
                    consumed: 65,
                    ..
                }
            }
        }
    ));
    assert!(harness.is_none(), "a limit refusal emits no harness");

    let package = wide_fsl_package();
    let generation = route_fsl_function(&package, "wide_nested");
    let (record, harness) = kani_parts(&generation.items[0].output);
    assert!(
        matches!(
            record.disposition,
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::OracleRefused {
                    refusal: ExactScalarRefusal::OperandRangeLimitExceeded {
                        resource_kind:
                            filament_contract_codegen::OperandRangeLimitKind::EndpointBits,
                        limit: 4096,
                        consumed: 5050,
                        ..
                    }
                }
            }
        ),
        "wide endpoint disposition: {:#?}",
        record.disposition
    );
    assert!(
        harness.is_none(),
        "an endpoint-width refusal emits no harness"
    );

    let package = work_fsl_package();
    // Count the genuine producer's referenced operand graph, excluding inline literals and
    // type metadata. The fixture must cross the inference budget even when literals have no
    // graph nodes. Its balanced shape stays below the independent depth/endpoint ceilings.
    let work_node = fsl_function_application(&package, "work_nested");
    let graph = package
        .resolved_graph()
        .nodes
        .iter()
        .map(|node| (&node.node_id, node))
        .collect::<std::collections::BTreeMap<_, _>>();
    let operand = application_arguments(&graph[&work_node].body)
        .and_then(|arguments| arguments.first())
        .and_then(reference_target)
        .expect("work fixture has a referenced inference operand")
        .clone();
    let mut pending = vec![operand];
    let mut visited = std::collections::BTreeSet::new();
    while let Some(node_id) = pending.pop() {
        if !visited.insert(node_id.clone()) {
            continue;
        }
        let node = graph
            .get(&node_id)
            .expect("operand belongs to the checked graph");
        for argument in application_arguments(&node.body).into_iter().flatten() {
            if let Some(target) = reference_target(argument) {
                pending.push(target.clone());
            }
        }
    }
    assert_eq!(
        visited.len(),
        4098,
        "actual graph visits include 4097 applications and the shared parameter"
    );
    assert!(
        visited.len() > 4096,
        "the authored operand exceeds the inference work ceiling"
    );
    // This oversized package exists only to cross the scalar inference work ceiling; keep its
    // larger read limit local to this test path. Normal fixture readers retain the default 1 MiB.
    let work_read_limits = CheckedPackageReadLimits {
        bytes: WORK_PACKAGE_BYTES,
        ..CheckedPackageReadLimits::bounded()
    };
    let generation = route_fsl_functions(&package, &["work_nested", "sibling"], work_read_limits);
    let (record, harness) = kani_parts(&generation.items[0].output);
    assert!(
        matches!(
            record.disposition,
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::OracleRefused {
                    refusal: ExactScalarRefusal::OperandRangeLimitExceeded {
                        resource_kind: filament_contract_codegen::OperandRangeLimitKind::Nodes,
                        limit: 4096,
                        consumed: 4097,
                        ..
                    }
                }
            }
        ),
        "work-limit disposition: {:#?}",
        record.disposition
    );
    assert!(harness.is_none(), "a work refusal emits no harness");
    let (sibling_record, sibling_harness) = kani_parts(&generation.items[1].output);
    assert!(matches!(
        sibling_record.disposition,
        ObligationDisposition::Supported { .. }
    ));
    let isolated = route_fsl_functions(&package, &["sibling"], work_read_limits);
    let (isolated_record, isolated_harness) = kani_parts(&isolated.items[0].output);
    assert_eq!(
        sibling_record.disposition, isolated_record.disposition,
        "work refusal leaves sibling disposition unchanged"
    );
    assert_eq!(sibling_record.subject, isolated_record.subject);
    let sibling_node = fsl_function_application(&package, "sibling");
    let combined_claim = generation
        .claim_map
        .as_ref()
        .and_then(|claims| {
            claims
                .items
                .iter()
                .find(|claim| claim.node_id == sibling_node)
        })
        .expect("combined generation retains sibling claim");
    let isolated_claim = isolated
        .claim_map
        .as_ref()
        .and_then(|claims| {
            claims
                .items
                .iter()
                .find(|claim| claim.node_id == sibling_node)
        })
        .expect("isolated generation retains sibling claim");
    assert_eq!(combined_claim.node_id, isolated_claim.node_id);
    assert_eq!(combined_claim.operation, isolated_claim.operation);
    match (&combined_claim.result, &isolated_claim.result) {
        (ClaimDisposition::Generated(combined), ClaimDisposition::Generated(isolated)) => {
            assert_eq!(combined.symbol, isolated.symbol);
            assert_eq!(combined.semantic_form, isolated.semantic_form);
            assert_eq!(combined.semantic_type, isolated.semantic_type);
            assert_eq!(combined.source_map, isolated.source_map);
            assert_eq!(combined.claims, isolated.claims);
            assert_eq!(combined.bounds, isolated.bounds);
            assert_eq!(combined.checked_bounds, isolated.checked_bounds);
            assert_eq!(combined.dependencies, isolated.dependencies);
            assert_eq!(combined.oracle_source, isolated.oracle_source);
            // These identities describe the selected request package and vary with selection.
        }
        (combined, isolated) => assert_eq!(combined, isolated),
    }
    assert_eq!(
        sibling_harness, isolated_harness,
        "work refusal leaves sibling harness unchanged"
    );

    let package = nested_fsl_package();
    let generation = route_fsl_function(&package, "add_nested");
    let (supported, harness) = kani_parts(&generation.items[0].output);
    assert!(matches!(
        supported.disposition,
        ObligationDisposition::Supported { .. }
    ));
    assert!(
        harness.is_some(),
        "a refused sibling cannot suppress a supported harness"
    );
}

/// A literal operand is constrained to its own value, so a FSL-shaped node the literal pushes
/// outside the result bound for every `x` has no harness: `x + 100` over `x: Int[0, 9]` into
/// `Int[0, 10]` reaches only `[100, 109]` and is `result_bound_unreachable`, and `x + 10^23`,
/// whose literal does not fit `i64`, is `domain_not_representable_in_i64` naming it. `x + "a"`
/// (a text literal in an Integer-typed `value` node) and `x + 2`, narrowed and also consumed by
/// `(x + 2) + x`, is `oracle_refused` with `OperandTypeMismatch`; the shared
/// expression's own selected narrow remains unambiguous on the package path.
#[trace(
    "FR-015-AC-17",
    "FR-015-AC-18",
    "FR-014-AC-31",
    "FR-014-AC-34",
    "TC-033"
)]
#[test]
fn tc_033_fsl_shaped_literal_and_consumer_refusals_have_no_harness() {
    let mut builder = package::fsl_shaped_package();
    builder.expression_occurrences();
    let (package, ids) = builder.admit_resolved();
    let routed = |code| route_fsl_shaped_in(&package, &ids, code);
    let generation = routed(package::FSL_PLUS_HUNDRED);
    let (record, harness) = kani_parts(&generation.items[0].output);
    assert_eq!(
        record.disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::ResultBoundUnreachable {
                operation_identity: "filament.op.integer.add".to_owned(),
                lower: 0,
                upper: 10,
                reachable_lower: "100".to_owned(),
                reachable_upper: "109".to_owned(),
            }
        }
    );
    assert!(harness.is_none());
    let huge = "100000000000000000000000".to_owned();
    let generation = routed(package::FSL_PLUS_HUGE);
    let (record, harness) = kani_parts(&generation.items[0].output);
    assert_eq!(
        record.disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::DomainNotRepresentableInI64 {
                operation_identity: "filament.op.integer.add".to_owned(),
                lower: huge.clone(),
                upper: huge,
            }
        }
    );
    assert!(harness.is_none());
    let generation = routed(package::FSL_PLUS_TEXT);
    let (record, harness) = kani_parts(&generation.items[0].output);
    assert_eq!(
        record.disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::OracleRefused {
                refusal: ExactScalarRefusal::OperandTypeMismatch {
                    position: 1,
                    expected: filament_contract_codegen::ScalarForm::Integer,
                    found: Some("text".to_owned()),
                },
            },
        }
    );
    assert!(harness.is_none());
    let generation = routed(package::FSL_SHARED);
    let (record, harness) = kani_parts(&generation.items[0].output);
    assert!(matches!(
        record.disposition,
        ObligationDisposition::Supported { .. }
    ));
    let harness = harness.expect("selected own narrow generates");
    assert!(harness
        .rust
        .contents
        .contains("exact >= i128::from(0_i64) && exact <= i128::from(11_i64);"));
}

/// The corpus package with the nodes derivation refuses, and the claims of what it derives.
struct Derived {
    package: CheckedPackageV2,
    /// The three rendered nodes and one unrendered node, resolved in this package.
    generated: Vec<CheckedNodeId>,
    refused: CheckedNodeId,
    /// The quantity conversion nodes, one per node code.
    quantity_conversions: Vec<CheckedNodeId>,
}

fn derived() -> Derived {
    let fixture = fixture();
    let corpus = package::corpus();
    let selected = fixture
        .rendered
        .iter()
        .chain(std::iter::once(&fixture.unrendered))
        .map(|node| {
            corpus
                .iter()
                .find(|expression| fixture.ids.resolve(&package::code_id(expression.code)) == *node)
                .map(|expression| expression.code)
                .expect("selected scalar expression belongs to corpus")
        })
        .collect::<Vec<_>>();
    let mut builder = package::derivation_package_with(&selected);
    for (index, node) in fixture
        .rendered
        .iter()
        .chain(std::iter::once(&fixture.unrendered))
        .enumerate()
    {
        let expression = corpus
            .iter()
            .find(|expression| fixture.ids.resolve(&package::code_id(expression.code)) == *node)
            .expect("selected scalar expression belongs to corpus");
        let result = builder.bound(expression.bounds.first().expect("selected result bound"));
        builder.narrow(
            49_200 + u32::try_from(index).expect("four selected expressions"),
            &package::key(expression.code),
            &result,
        );
    }
    builder.literal_operands_for(&selected);
    builder.expression_occurrences();
    let (package, ids) = builder.admit_resolved();
    let generated = fixture
        .rendered
        .iter()
        .chain(std::iter::once(&fixture.unrendered))
        .map(|node| {
            let code = corpus
                .iter()
                .find(|expression| fixture.ids.resolve(&package::code_id(expression.code)) == *node)
                .map(|expression| expression.code)
                .expect("generated node belongs to the authored scalar corpus");
            ids.resolve(&package::code_id(code))
        })
        .collect();
    Derived {
        package,
        generated,
        refused: ids.resolve(&package::code_id(package::DERIVE_REFUSED)),
        quantity_conversions: package::QUANTITY_CONVERSIONS
            .iter()
            .map(|code| ids.resolve(&package::code_id(*code)))
            .collect(),
    }
}

/// An underivable item keeps its typed refusal, `no_derivable_claim` naming the node and the
/// derivation refusal, with no harness; the group is not rejected and its siblings' records and
/// harnesses equal what they are without it.
#[trace("FR-022-AC-11", "FR-015-AC-15", "TC-033")]
#[test]
fn tc_033_an_underivable_item_keeps_its_refusal_and_its_siblings_are_unaffected() {
    let derived = derived();
    let contexts = kani_context("crate::subject", 1);
    let with_siblings = derived
        .generated
        .iter()
        .enumerate()
        .map(|(index, node)| route(index, node))
        .collect::<Vec<_>>();
    let (refused, identity) = (&derived.refused, "filament.op.numeric.narrow");
    let mut routed = with_siblings.clone();
    routed.push(route(9, refused));
    let mixed_input = admitted_routing_input(&derived.package, &routed);
    let alone = generate_routed(
        mixed_input.source,
        &mixed_input.package,
        &mixed_input.positions,
        &with_siblings,
        &contexts,
    )
    .expect("generates siblings from the same admitted package");
    let mixed = generate_routed(
        mixed_input.source,
        &mixed_input.package,
        &mixed_input.positions,
        &routed,
        &contexts,
    )
    .expect("generates");
    assert!(
        mixed.rejected.is_empty(),
        "an underivable item must not reject the group"
    );
    let (record, harness) = kani_parts(&mixed.items[4].output);
    assert_eq!(mixed.items[4].request_index, 9);
    assert!(harness.is_none());
    assert_eq!(
        record.disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::NoDerivableClaim {
                node_id: refused.clone(),
                reason: ClaimDerivationRefusal::OperationNotDerivable {
                    operation_identity: identity.to_owned()
                },
            }
        }
    );
    let wire = serde_json::to_value(&record.disposition).expect("serializes");
    assert_eq!(wire["reason"]["code"], "no_derivable_claim");
    assert_eq!(wire["reason"]["reason"]["code"], "operation_not_derivable");
    assert_eq!(wire["reason"]["reason"]["operation_identity"], identity);
    // The siblings are unaffected: record and harness equal the run without the refused item.
    assert_eq!(mixed.items[..4], alone.items[..]);
    assert_eq!(
        mixed.items[..4]
            .iter()
            .filter(|item| kani_parts(&item.output).1.is_some())
            .count(),
        3
    );
}

/// Exact quantity conversions generate an oracle and settle Kani as OperationNotRendered.
#[trace(
    "FR-014-AC-2",
    "FR-014-AC-51",
    "FR-014-AC-55",
    "FR-022-AC-11",
    "FR-022-AC-30",
    "FR-015-AC-15",
    "TC-033"
)]
#[test]
fn tc_033_quantity_conversion_has_an_oracle_and_no_harness() {
    let derived = derived();
    let contexts = kani_context("crate::subject", 1);
    for refused in &derived.quantity_conversions {
        let routed = vec![route(0, refused)];
        let input = admitted_routing_input(&derived.package, &routed);
        let generated = generate_routed(
            input.source,
            &input.package,
            &input.positions,
            &routed,
            &contexts,
        )
        .expect("generates");
        assert!(generated.rejected.is_empty());
        let (record, harness) = kani_parts(&generated.items[0].output);
        assert!(harness.is_none(), "no harness is emitted");
        let claim_map = generated.claim_map.as_ref().expect("claim map");
        assert!(
            claim_map
                .items
                .iter()
                .all(|claim| matches!(claim.result, ClaimDisposition::Generated(_))),
            "quantity conversion must generate every claim: {claim_map:?}"
        );
        let oracle_artifacts = generated.oracle_artifacts.as_ref().expect("oracle crate");
        let oracle_source = oracle_artifacts
            .iter()
            .find(|artifact| artifact.path == "src/lib.rs")
            .expect("oracle lib.rs");
        assert!(
            oracle_source
                .contents
                .contains("quantity_owner::convert_quantity"),
            "the exact conversion oracle is emitted"
        );
        assert!(
            matches!(&record.disposition, ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::OperationNotRendered { operation_identity, .. }
        } if operation_identity == "filament.op.quantity.convert")
        );
        let wire = serde_json::to_value(&record.disposition).expect("serializes");
        assert_eq!(wire["reason"]["code"], "operation_not_rendered");
    }
}

/// A plain V1 read has the same wire and accounting but lacks authenticated operation views.
#[trace(
    "FR-014-AC-51",
    "FR-014-AC-55",
    "FR-022-AC-11",
    "FR-022-AC-30",
    "TC-024",
    "TC-033"
)]
#[test]
fn tc_033_quantity_conversion_requires_authenticated_operation_views() {
    let derived = derived();
    let node_id = derived
        .quantity_conversions
        .first()
        .expect("genuine quantity conversion");
    let routed = [route(0, node_id)];
    let input = admitted_routing_input(&derived.package, &routed);
    let roots = input
        .positions
        .iter()
        .map(|position| position.node_id().clone())
        .collect::<Vec<_>>();
    let lowered = lower_checked(
        &derived.package,
        &roots,
        &routed_contract_lowering_profile(),
    );
    let plain = match ContractPackageWireV1::read(
        lowered.package.canonical_bytes().expect("FR-330 bytes"),
        CheckedPackageReadLimits::bounded(),
        &ContractDependencies::new(),
    ) {
        ContractPackageReadResult::Admitted(package) => package,
        other => panic!("plain V1 package must admit: {other:?}"),
    };
    let contexts = kani_context("crate::subject", 1);
    let authenticated = generate_routed(
        input.source,
        &input.package,
        &input.positions,
        &routed,
        &contexts,
    )
    .expect("source-backed package generates the quantity claim");
    assert!(authenticated
        .claim_map
        .as_ref()
        .expect("quantity claim map")
        .items
        .iter()
        .all(|claim| matches!(claim.result, ClaimDisposition::Generated(_))));
    let claim = authenticated
        .claim_map
        .as_ref()
        .expect("quantity claim map")
        .items
        .iter()
        .find(|claim| claim.node_id == *node_id)
        .expect("routed quantity claim");
    assert_eq!(
        claim.operation.provenance,
        filament_contract_codegen::OperationProvenance::IrConfirmed
    );
    let ClaimDisposition::Generated(oracle) = &claim.result else {
        panic!("source-backed quantity conversion must generate: {claim:?}");
    };
    let Some(CheckedTerm::Application { operation, .. }) = input.package.term(node_id) else {
        panic!("source-backed V1 retains the quantity operation");
    };
    let target = operation
        .member_declaration()
        .expect("authenticated member view")
        .expect("quantity target declaration");
    assert_eq!(oracle.quantity_conversion_target.as_ref(), Some(target));
    assert!(oracle.oracle_source.contains(
        "quantity_owner::convert_quantity(operand, unit.unit(), &quantity_owner::QuantityTarget::Exact, bounds, storage)"
    ));
    assert!(matches!(
        generate_routed(input.source, &plain, &input.positions, &routed, &contexts),
        Err(RoutedGenerationError::UnauthenticatedOperationView {
            request_index: 0,
            node_id: refused,
        }) if refused == *node_id
    ));
}

/// The lowest affected driver index wins even when the caller permutes routed items.
#[trace("FR-014-AC-55", "FR-022-AC-30", "TC-033")]
#[test]
fn tc_033_unauthenticated_view_refusal_uses_lowest_request_index() {
    let derived = derived();
    let conversion = derived
        .quantity_conversions
        .first()
        .expect("genuine quantity conversion");
    let division = &derived
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| operation_identity(&node.body) == Some("filament.op.integer.div"))
        .expect("genuine integer division")
        .node_id;
    let integer = derived.generated.first().expect("genuine integer add");
    let routed = [route(0, integer), route(1, division), route(2, conversion)];
    let input = admitted_routing_input(&derived.package, &routed);
    let roots = input
        .positions
        .iter()
        .map(|position| position.node_id().clone())
        .collect::<Vec<_>>();
    let lowered = lower_checked(
        &derived.package,
        &roots,
        &routed_contract_lowering_profile(),
    );
    let plain = match ContractPackageWireV1::read(
        lowered.package.canonical_bytes().expect("FR-330 bytes"),
        CheckedPackageReadLimits::bounded(),
        &ContractDependencies::new(),
    ) {
        ContractPackageReadResult::Admitted(package) => package,
        other => panic!("plain V1 package must admit: {other:?}"),
    };
    let contexts = kani_context("crate::subject", 1);
    let integer_only = generate_routed(
        input.source,
        &plain,
        &input.positions,
        &routed[..1],
        &contexts,
    )
    .expect("plain-read integer route keeps its result");
    assert_eq!(integer_only.items.len(), 1);
    assert_eq!(integer_only.items[0].request_index, 0);
    assert!(matches!(
        kani_parts(&integer_only.items[0].output).0.disposition,
        ObligationDisposition::Supported { .. }
    ));
    for order in [[2, 0, 1], [1, 2, 0]] {
        let permuted = order.map(|index| routed[index].clone());
        assert!(matches!(
            generate_routed(input.source, &plain, &input.positions, &permuted, &contexts),
            Err(RoutedGenerationError::UnauthenticatedOperationView {
                request_index: 1,
                node_id,
            }) if node_id == *division
        ));
    }
}

/// The record checks run before the per-item operation-view check, so a requirement with no
/// record on the view-independent item refuses before the view-dependent item can.
#[trace("FR-022-AC-37", "TC-033")]
#[test]
fn tc_033_record_refusals_precede_the_unauthenticated_view_refusal() {
    let derived = derived();
    let division = &derived
        .package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| operation_identity(&node.body) == Some("filament.op.integer.div"))
        .expect("genuine integer division")
        .node_id;
    let integer = derived.generated.first().expect("genuine integer add");
    let routed = [route(0, integer), route(1, division)];
    let input = admitted_routing_input(&derived.package, &routed);
    let roots = input
        .positions
        .iter()
        .map(|position| position.node_id().clone())
        .collect::<Vec<_>>();
    let lowered = lower_checked(
        &derived.package,
        &roots,
        &routed_contract_lowering_profile(),
    );
    let plain = match ContractPackageWireV1::read(
        lowered.package.canonical_bytes().expect("FR-330 bytes"),
        CheckedPackageReadLimits::bounded(),
        &ContractDependencies::new(),
    ) {
        ContractPackageReadResult::Admitted(package) => package,
        other => panic!("plain V1 package must admit: {other:?}"),
    };
    let selections = input
        .positions
        .iter()
        .filter_map(|position| match position {
            ContractRequestPosition::DriverItem {
                result_selection, ..
            } => Some(result_selection.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    let bind = |index: usize, with_requirement: bool| {
        let item = routed[index]
            .clone()
            .with_scalar_selection(&plain, selections[index].clone());
        match requirements::requirement_for(input.source, &selections[index]) {
            Some(requirement) if with_requirement => item.with_requirement(requirement),
            _ => item,
        }
    };
    let contexts = kani_context("crate::subject", 1);

    // The integer item is `OwnResult` and carries a requirement with no record.
    assert!(matches!(
        selections[0],
        ContractDriverResultSelection::OwnResult { .. }
    ));
    let requirement = requirements::requirement_for(input.source, &selections[0])
        .expect("an own-result requirement");
    assert_eq!(
        generate_routed_impl(
            crate::generation_context::generation_context!(),
            input.source,
            &plain,
            &input.positions,
            &[bind(0, true), bind(1, false)],
            &contexts,
        ),
        Err(RoutedGenerationError::RequirementRecord {
            request_index: 0,
            occurrence: Some(requirement.occurrence.clone()),
            mismatch: Box::new(filament_contract_codegen::RequirementRecordMismatch::RecordMissing),
        })
    );

    // With its record present, only the view-dependent item refuses.
    let projected = requirements::project(input.source, &input.positions);
    let records = requirements::records(&projected);
    assert!(matches!(
        generate_routed_impl(
            crate::generation_context::generation_context!(),
            input.source,
            &plain,
            &input.positions,
            &[bind(0, true), bind(1, true)],
            &requirements::with_records(&contexts, &records),
        ),
        Err(RoutedGenerationError::UnauthenticatedOperationView {
            request_index: 1,
            ..
        })
    ));

    // The view-independent item routed `NotApplicable` while carrying a requirement refuses as
    // `OccurrenceNotSelected` at its lower index, ahead of the division's view refusal.
    let mut positions = input.positions.clone();
    let mut driver_seen = 0;
    for position in &mut positions {
        if let ContractRequestPosition::DriverItem {
            result_selection, ..
        } = position
        {
            if driver_seen == 0 {
                *result_selection = ContractDriverResultSelection::NotApplicable;
            }
            driver_seen += 1;
        }
    }
    let not_applicable = routed[0]
        .clone()
        .with_scalar_selection(&plain, ContractDriverResultSelection::NotApplicable)
        .with_requirement(requirement.clone());
    assert_eq!(
        generate_routed_impl(
            crate::generation_context::generation_context!(),
            input.source,
            &plain,
            &positions,
            &[not_applicable, bind(1, true)],
            &requirements::with_records(&contexts, &records),
        ),
        Err(RoutedGenerationError::RequirementRecord {
            request_index: 0,
            occurrence: Some(requirement.occurrence.clone()),
            mismatch: Box::new(
                filament_contract_codegen::RequirementRecordMismatch::OccurrenceNotSelected
            ),
        })
    );
}

/// `RoutedGeneration.claim_map` holds the four generated package claims and the
/// `NoDerivableClaim` underivable node, in node-id order; it is `None`
/// with nothing routed.
#[trace("FR-022-AC-12", "TC-033")]
#[test]
fn tc_033_the_returned_claim_map_orders_package_claims_and_refusals() {
    let derived = derived();
    let contexts = kani_context("crate::subject", 1);
    let nodes = derived
        .generated
        .iter()
        .chain([&derived.refused])
        .cloned()
        .collect::<Vec<_>>();
    let routed = nodes
        .iter()
        .enumerate()
        .map(|(index, node)| route(index, node))
        .collect::<Vec<_>>();
    let input = admitted_routing_input(&derived.package, &routed);
    let generation = generate_routed(
        input.source,
        &input.package,
        &input.positions,
        &routed,
        &contexts,
    )
    .expect("generates");
    let claim_map = generation.claim_map.expect("a Kani group ran");

    let mut sorted = nodes.clone();
    sorted.sort();
    assert_eq!(claim_map.items.len(), 5);
    let refused = claim_map
        .items
        .iter()
        .filter(|claim| {
            matches!(
                &claim.result,
                ClaimDisposition::Refused {
                    refusal: ExactScalarRefusal::NoDerivableClaim { .. }
                }
            )
        })
        .map(|claim| claim.node_id.clone())
        .collect::<Vec<_>>();
    let mut underivable = vec![derived.refused.clone()];
    underivable.sort();
    assert_eq!(refused, underivable);
    let generated = claim_map
        .items
        .iter()
        .filter_map(|claim| match &claim.result {
            ClaimDisposition::Generated(value) => Some((claim.node_id.clone(), value)),
            ClaimDisposition::Refused { .. } => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(generated.len(), 4);
    let mut expected_generated = derived.generated.clone();
    expected_generated.sort();
    assert_eq!(
        generated.iter().map(|(node, _)| node).collect::<Vec<_>>(),
        expected_generated.iter().collect::<Vec<_>>()
    );
    assert!(generated.iter().all(|(node, value)| {
        value.node_id == *node
            && value.contract_package_identity == input.package.wire().package.source
    }));
    let ids = claim_map
        .items
        .iter()
        .map(|claim| claim.node_id.clone())
        .collect::<Vec<_>>();
    assert_eq!(ids, sorted, "claims ascend by node id");

    let empty_input = admitted_routing_input(&derived.package, &[]);
    let empty = generate_routed(
        empty_input.source,
        &empty_input.package,
        &empty_input.positions,
        &[],
        &contexts,
    )
    .expect("generates");
    assert_eq!(empty.claim_map, None);
}

/// Which node each lowering and bound refusal is exercised on (TC-025's fixture).
const UNSATISFIABLE: u32 = 3001;

/// The record `generate_routed` returns for `node` routed alone, with whether the group rejected.
fn routed_alone(package: &CheckedPackageV2, node: &CheckedNodeId) -> (RoutedGeneration, bool) {
    let routed = [route(0, node)];
    let input = admitted_routing_input(package, &routed);
    let generation = generate_routed(
        input.source,
        &input.package,
        &input.positions,
        &routed,
        &kani_context("crate::subject", 1),
    )
    .expect("routed generation succeeds");
    let [item] = generation.items.as_slice() else {
        panic!("one routed item, got {:?}", generation.items);
    };
    let (_, harness) = kani_parts(&item.output);
    assert!(harness.is_none(), "a refused item has no harness");
    let rejected = !generation.rejected.is_empty();
    (generation, rejected)
}

/// An item derivation cannot build a descriptor for because its node is absent, does not lower or
/// has a refused bound keeps the FR-015 disposition it had when the caller supplied the claim:
/// a node absent from the graph is `invalid_request` and rejects the group; the others are
/// `requires_bound`, `blocked_on_upstream` or `unsatisfiable_bound`, and reject nothing. The
/// noncanonical `UNREADABLE` shape is tested at the reader boundary in TC-052.
#[trace("FR-022-AC-8", "FR-015-AC-3", "FR-015-AC-5", "FR-015-AC-14", "TC-033")]
#[test]
fn tc_033_lowering_and_bound_refusals_keep_their_fr015_dispositions() {
    let (package, _, ids) = routed_scalar_package();
    let node = |code| ids.resolve(&package::code_id(code));

    let missing = node(package::MISSING);
    let missing_route = [route(0, &missing)];
    let missing_input = admitted_routing_input(&package, &missing_route);
    let missing_generation = generate_routed(
        missing_input.source,
        &missing_input.package,
        &missing_input.positions,
        &missing_route,
        &kani_context("crate::subject", 1),
    )
    .expect("FR-330 accounts the absent request");
    assert_eq!(
        missing_generation.items[0].admitted.record,
        ContractFeatureRecordV1::InvalidInput { node_id: missing }
    );
    assert_eq!(
        missing_generation.items[0].output,
        KindOutput::PackageRefused
    );
    assert!(missing_generation.oracle_artifacts.is_none());

    let requires_bound = |code, unbounded_type: Option<CheckedNodeId>| {
        let (generation, rejected) = routed_alone(&package, &node(code));
        let (record, _) = kani_parts(&generation.items[0].output);
        assert!(!rejected, "node {code} must not reject the group");
        match (&record.disposition, unbounded_type) {
            (
                ObligationDisposition::RequiresBound {
                    unbounded_type: found,
                },
                Some(expected),
            ) => {
                assert_eq!(found, &expected, "node {code}");
            }
            (ObligationDisposition::RequiresBound { .. }, None) => {}
            (other, _) => panic!("node {code}: {other:?}"),
        }
    };
    requires_bound(package::UNBOUNDED, Some(node(package::T_INTEGER)));

    let assert_unsupported = |code, expected: &UnsupportedObligation| {
        let (generation, rejected) = routed_alone(&package, &node(code));
        let (record, _) = kani_parts(&generation.items[0].output);
        assert!(!rejected, "node {code} must not reject the group");
        match &record.disposition {
            ObligationDisposition::Unsupported { reason } => {
                assert_eq!(reason, expected, "node {code}");
            }
            other => panic!("node {code}: {other:?}"),
        }
    };
    assert_unsupported(
        package::FUNCTION,
        &UnsupportedObligation::BlockedOnUpstream {
            node_id: node(package::FUNCTION),
            node_tag: "function",
            issue: filament_contract_codegen::UpstreamBlocker::FilamentContractRuntime34,
        },
    );
    let (generation, rejected) = routed_alone(&package, &node(UNSATISFIABLE));
    let (record, _) = kani_parts(&generation.items[0].output);
    assert!(!rejected, "unsatisfiable bound must not reject the group");
    assert!(matches!(
        &record.disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::UnsatisfiableBound { .. }
        }
    ));
}

/// Repeating one selected application/conversion pair keeps FR-039's typed
/// `DuplicateRequest` claim refusal at both positions. FR-015 still names the
/// first driver's index when it rejects the second item as a duplicate.
#[trace("FR-022-AC-7", "FR-022-AC-12", "TC-033")]
#[test]
fn tc_033_a_selected_pair_routed_twice_retains_its_duplicate_refusal() {
    let fixture = fixture();
    let node = &fixture.rendered[0];
    let routed = [route(5, node), route(3, node)];
    let input = admitted_routing_input(&fixture.package, &routed);
    let generation = generate_routed(
        input.source,
        &input.package,
        &input.positions,
        &routed,
        &kani_context("crate::subject", 1),
    )
    .expect("routed generation succeeds");
    assert_eq!(generation.rejected, [BackendKind::Kani]);
    assert_eq!(
        generation
            .items
            .iter()
            .map(|item| item.request_index)
            .collect::<Vec<_>>(),
        [3, 5]
    );
    let (first, _) = kani_parts(&generation.items[0].output);
    assert_eq!(
        first.disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::OracleRefused {
                refusal: ExactScalarRefusal::DuplicateRequest,
            },
        }
    );
    let (second, _) = kani_parts(&generation.items[1].output);
    assert_eq!(
        second.disposition,
        ObligationDisposition::InvalidRequest {
            reason: InvalidObligationItem::DuplicateItem { first_index: 3 }
        }
    );
    let claim_map = generation.claim_map.expect("a Kani group ran");
    assert_eq!(claim_map.items.len(), 2);
    assert!(claim_map.items.iter().all(|claim| matches!(
        claim.result,
        ClaimDisposition::Refused {
            refusal: ExactScalarRefusal::DuplicateRequest
        }
    )));
}

/// A refused derivation is an `Underived` claim carrying the node's operation
/// identity. An absent sibling keeps IR's prior `InvalidInput` record.
#[trace("FR-014-AC-18", "FR-022-AC-12", "FR-015-AC-109", "TC-033")]
#[test]
fn tc_033_an_underivable_claim_is_underived_and_carries_the_nodes_identity() {
    let derived = derived();
    let routed = [
        route(0, &derived.refused),
        route(1, &package::code_id(package::MISSING)),
    ];
    let input = admitted_routing_input(&derived.package, &routed);
    let generation = generate_routed(
        input.source,
        &input.package,
        &input.positions,
        &routed,
        &kani_context("crate::subject", 1),
    )
    .expect("routed generation succeeds");
    let claim_map = generation.claim_map.expect("a Kani group ran");
    let claim = claim_map
        .items
        .iter()
        .find(|claim| claim.node_id == derived.refused)
        .expect("the refused node has a claim");
    assert_eq!(claim.operation.identity, "filament.op.numeric.narrow");
    assert_eq!(
        claim.operation.provenance,
        filament_contract_codegen::OperationProvenance::Underived
    );
    assert!(
        matches!(claim.result, ClaimDisposition::Refused { .. }),
        "an underivable identity has no generated scalar family"
    );
    let (record, harness) = kani_parts(&generation.items[0].output);
    assert!(harness.is_none(), "underived item emits no harness");
    assert_eq!(
        record.disposition,
        ObligationDisposition::Unsupported {
            reason: UnsupportedObligation::NoDerivableClaim {
                node_id: derived.refused.clone(),
                reason: ClaimDerivationRefusal::OperationNotDerivable {
                    operation_identity: "filament.op.numeric.narrow".to_owned(),
                },
            },
        }
    );
    assert_eq!(claim_map.items.len(), 1);
    assert_eq!(
        generation.items[1].admitted.record,
        ContractFeatureRecordV1::InvalidInput {
            node_id: package::code_id(package::MISSING)
        }
    );
    assert_eq!(generation.items[1].output, KindOutput::PackageRefused);
}

/// `x + 1` over `Int[0, 9]` returns the package-backed oracle crate,
/// defining every `Generated` claim's symbol referenced by its harness.
#[trace("FR-022-AC-14", "TC-033")]
#[test]
fn tc_033_the_oracle_crate_is_returned_and_defines_the_symbol_the_harness_references() {
    let (package, ids) = routed_bounded_increment_package();
    let node_id = ids.resolve(&package::code_id(package::BOUNDED_INCREMENT));
    let routed = [route(0, &node_id)];
    let input = admitted_routing_input(&package, &routed);
    let generation = generate_routed(
        input.source,
        &input.package,
        &input.positions,
        &routed,
        &kani_context("crate::subject", 1),
    )
    .expect("routed generation succeeds");
    let artifacts = generation.oracle_artifacts.expect("a Kani group ran");
    let paths = artifacts
        .iter()
        .map(|artifact| artifact.path.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        paths,
        [
            "Cargo.toml",
            "src/lib.rs",
            "source-maps/lib.json",
            "claim-map.json"
        ]
    );
    let lib = &artifacts[1].contents;

    let claim_map = generation.claim_map.expect("a Kani group ran");
    let symbols = claim_map
        .items
        .iter()
        .filter_map(|claim| match &claim.result {
            ClaimDisposition::Generated(generated) => Some(generated.symbol.clone()),
            ClaimDisposition::Refused { .. } => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(symbols.len(), 1, "the one routed node generates");
    let [item] = generation.items.as_slice() else {
        panic!("one routed item, got {:?}", generation.items);
    };
    let (_, harness) = kani_parts(&item.output);
    let harness = harness.expect("a supported item carries its harness");
    for symbol in &symbols {
        assert!(
            lib.contains(&format!("fn {symbol}(")),
            "src/lib.rs defines {symbol}"
        );
        assert!(
            harness.rust.contents.contains(symbol.as_str()),
            "the harness references {symbol}"
        );
    }
}

/// A group with no generated node still returns its package-backed crate,
/// and nothing routed returns no crate.
#[trace("FR-022-AC-14", "TC-033")]
#[test]
fn tc_033_an_all_underivable_group_returns_package_crate_and_no_group_returns_none() {
    let derived = derived();
    let contexts = kani_context("crate::subject", 1);
    let routed = [route(0, &derived.refused)];
    let input = admitted_routing_input(&derived.package, &routed);
    let generation = generate_routed(
        input.source,
        &input.package,
        &input.positions,
        &routed,
        &contexts,
    )
    .expect("generates");
    let artifacts = generation.oracle_artifacts.expect("a Kani group ran");
    assert!(!artifacts.is_empty());
    assert_eq!(
        generation.claim_map.as_ref().map(|map| map.items.len()),
        Some(1)
    );
    let empty_input = admitted_routing_input(&derived.package, &[]);
    let empty = generate_routed(
        empty_input.source,
        &empty_input.package,
        &empty_input.positions,
        &[],
        &contexts,
    )
    .expect("generates");
    assert_eq!(empty.oracle_artifacts, None);
}

/// The FR-330 package path serializes the complete claim map, including an
/// underivable sibling's typed `NoDerivableClaim` refusal.
#[trace("FR-022-AC-14", "TC-033")]
#[test]
fn tc_033_the_returned_claim_map_file_keeps_underivable_refusals() {
    let derived = derived();
    let routed = [route(0, &derived.generated[0]), route(1, &derived.refused)];
    let input = admitted_routing_input(&derived.package, &routed);
    let generation = generate_routed(
        input.source,
        &input.package,
        &input.positions,
        &routed,
        &kani_context("crate::subject", 1),
    )
    .expect("generates");
    let claim_map = generation.claim_map.expect("a Kani group ran");
    assert_eq!(claim_map.items.len(), 2);
    let artifacts = generation.oracle_artifacts.expect("a Kani group ran");
    let file = artifacts
        .iter()
        .find(|artifact| artifact.path == "claim-map.json")
        .expect("the crate carries its claim map");
    let on_file: serde_json::Value = serde_json::from_str(&file.contents).expect("json");
    assert_eq!(on_file["items"].as_array().map(Vec::len), Some(2));
    assert_eq!(
        on_file,
        serde_json::to_value(&claim_map).expect("typed claim map")
    );
    assert!(claim_map.items.iter().any(|claim| {
        claim.node_id == derived.refused
            && matches!(
                claim.result,
                ClaimDisposition::Refused {
                    refusal: ExactScalarRefusal::NoDerivableClaim { .. }
                }
            )
    }));
}

#[trace("FR-022-AC-39")]
#[test]
fn persisted_routed_generation_restores_only_matching_authority() {
    let fixture = fixture();
    let routed = step_one_routing(fixture);
    let input = admitted_routing_input(&fixture.package, &routed);
    let generated = generate_routed(
        input.source,
        &input.package,
        &input.positions,
        &routed,
        &kani_context("crate::subject", 1),
    )
    .expect("generation succeeds");
    let record = generated
        .to_persisted_json()
        .expect("generated authority can be persisted");
    let regenerate = || {
        generate_routed(
            input.source,
            &input.package,
            &input.positions,
            &routed,
            &kani_context("crate::subject", 1),
        )
        .expect("generation succeeds")
    };

    let mut changed_public_item = regenerate();
    changed_public_item.items[0].request_index += 1;
    assert_eq!(
        changed_public_item.to_persisted_json(),
        Err(filament_contract_codegen::RoutedGenerationReadError::OwnerResultChanged)
    );
    let mut changed_public_backend = regenerate();
    changed_public_backend.items[0].backend =
        Candidate::new(fsl_foundation::BackendId::new("different-backend"));
    assert_eq!(
        changed_public_backend.to_persisted_json(),
        Err(filament_contract_codegen::RoutedGenerationReadError::OwnerResultChanged)
    );
    let mut changed_public_order = regenerate();
    changed_public_order.items.reverse();
    assert_eq!(
        changed_public_order.to_persisted_json(),
        Err(filament_contract_codegen::RoutedGenerationReadError::OwnerResultChanged)
    );
    let mut changed_public_claim_map = regenerate();
    changed_public_claim_map.claim_map = None;
    assert_eq!(
        changed_public_claim_map.to_persisted_json(),
        Err(filament_contract_codegen::RoutedGenerationReadError::OwnerResultChanged)
    );
    let mut changed_public_artifacts = regenerate();
    changed_public_artifacts.oracle_artifacts = None;
    assert_eq!(
        changed_public_artifacts.to_persisted_json(),
        Err(filament_contract_codegen::RoutedGenerationReadError::OwnerResultChanged)
    );
    let mut changed_public_rejected = regenerate();
    changed_public_rejected
        .rejected
        .push(filament_contract_codegen::BackendKind::Kani);
    assert_eq!(
        changed_public_rejected.to_persisted_json(),
        Err(filament_contract_codegen::RoutedGenerationReadError::OwnerResultChanged)
    );

    let restored =
        RoutedGeneration::from_persisted_json(&record, Some(regenerate()), &input.package)
            .expect("the matching generation owner restores its sealed authority");
    assert_eq!(restored, generated);
    assert!(restored.items.iter().any(|item| match &item.output {
        KindOutput::Kani {
            harness: Some(harness),
            ..
        } => harness.original_scalar_limits().is_ok() && harness.scalar_replay_body().is_ok(),
        _ => false,
    }));

    assert_eq!(
        RoutedGeneration::from_persisted_json(&record, None, &input.package),
        Err(filament_contract_codegen::RoutedGenerationReadError::MissingAuthorityContext)
    );
    let other = derived();
    let other_package = admitted_routing_input(&other.package, &[]);
    assert_eq!(
        RoutedGeneration::from_persisted_json(&record, Some(regenerate()), &other_package.package),
        Err(filament_contract_codegen::RoutedGenerationReadError::ContextMismatch)
    );

    let mut changed_records = Vec::new();
    for (path, replacement) in [
        ("requestIndex", serde_json::json!(999)),
        ("identity", serde_json::json!("changed-backend")),
        ("contents", serde_json::json!("changed-artifact")),
        ("claimMap", serde_json::Value::Null),
        ("oracleArtifacts", serde_json::Value::Null),
        ("record", serde_json::json!({"changed": true})),
    ] {
        let mut value: serde_json::Value = serde_json::from_str(&record).expect("owner JSON");
        assert!(
            replace_first_member(&mut value, path, replacement),
            "member {path}"
        );
        changed_records.push(serde_json::to_string(&value).expect("changed JSON"));
    }
    let mut reordered: serde_json::Value = serde_json::from_str(&record).expect("owner JSON");
    let items = reordered["items"]
        .as_array_mut()
        .expect("items are an array");
    assert!(items.len() >= 2, "fixture exercises generation order");
    items.swap(0, 1);
    changed_records.push(serde_json::to_string(&reordered).expect("reordered JSON"));
    for changed in changed_records {
        assert_eq!(
            RoutedGeneration::from_persisted_json(&changed, Some(regenerate()), &input.package),
            Err(filament_contract_codegen::RoutedGenerationReadError::RecordMismatch)
        );
    }

    let changed_owner = generate_routed(
        input.source,
        &input.package,
        &input.positions,
        &routed,
        &kani_context("crate::subject", 2),
    )
    .expect("changed generation option remains valid");
    assert_eq!(
        RoutedGeneration::from_persisted_json(&record, Some(changed_owner), &input.package),
        Err(filament_contract_codegen::RoutedGenerationReadError::RecordMismatch)
    );
    let current_ceilings = crate::common::proof_ceilings::proof_ceilings();
    let changed_ceilings = filament_contract_codegen::ProofCeilings {
        memory_bytes: std::num::NonZeroU64::new(
            current_ceilings.memory_bytes.get().saturating_add(1),
        )
        .expect("the changed ceiling remains nonzero"),
        wall_clock: current_ceilings.wall_clock,
    };
    let changed_limits = GenerationContexts {
        proof_jobs: &[],
        kani: Some(KaniGenerationContext {
            ceilings: changed_ceilings,
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(1),
            requirement_records: &requirements::NO_RECORDS,
        }),
    };
    let changed_owner = generate_routed(
        input.source,
        &input.package,
        &input.positions,
        &routed,
        &changed_limits,
    )
    .expect("changed resource limit remains valid");
    assert_eq!(
        RoutedGeneration::from_persisted_json(&record, Some(changed_owner), &input.package),
        Err(filament_contract_codegen::RoutedGenerationReadError::RecordMismatch)
    );

    assert_eq!(
        RoutedGeneration::from_persisted_json(
            &record.replace(
                "filament.routed-generation/v1",
                "filament.routed-generation/v2"
            ),
            Some(regenerate()),
            &input.package,
        ),
        Err(filament_contract_codegen::RoutedGenerationReadError::RecordMismatch)
    );
    assert_eq!(
        RoutedGeneration::from_persisted_json("{\"items\":7}", Some(regenerate()), &input.package),
        Err(filament_contract_codegen::RoutedGenerationReadError::RecordMismatch)
    );
    let unknown_member = record.replacen(
        "\"schemaVersion\":\"filament.routed-generation/v1\"",
        "\"schemaVersion\":\"filament.routed-generation/v1\",\"unknown\":true",
        1,
    );
    assert_eq!(
        RoutedGeneration::from_persisted_json(&unknown_member, Some(regenerate()), &input.package),
        Err(filament_contract_codegen::RoutedGenerationReadError::RecordMismatch)
    );

    let restored_from_reader = RoutedGeneration::read_persisted_json(
        std::io::Cursor::new(record.as_bytes()),
        Some(regenerate()),
        &input.package,
    )
    .expect("bounded reader preserves the same owner result");
    assert_eq!(restored_from_reader, generated);
    struct FailedRead(std::io::ErrorKind, &'static str);
    impl std::io::Read for FailedRead {
        fn read(&mut self, _buffer: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::new(self.0, self.1))
        }
    }
    for (kind, message) in [
        (std::io::ErrorKind::Interrupted, "cancelled persisted read"),
        (
            std::io::ErrorKind::PermissionDenied,
            "persisted read denied",
        ),
    ] {
        match RoutedGeneration::read_persisted_json(
            FailedRead(kind, message),
            Some(regenerate()),
            &input.package,
        )
        .expect_err("source cancellation and I/O remain distinct from record refusal")
        {
            filament_contract_codegen::RoutedGenerationSourceError::Read(error) => {
                assert_eq!(error.kind(), kind);
                assert_eq!(error.to_string(), message);
            }
            other => panic!("expected original read error, got {other:?}"),
        }
    }
    let deep = format!("{}0{}", "[".repeat(129), "]".repeat(129));
    assert_eq!(
        RoutedGeneration::from_persisted_json(&deep, Some(regenerate()), &input.package),
        Err(filament_contract_codegen::RoutedGenerationReadError::DepthExceeded)
    );

    // The reader compares bytes with the owner's record, so a changed record is only a
    // mismatch. The item and artifact limits belong to the owner serialization.
    let mut over_item_limit = regenerate();
    let request_index = over_item_limit.items[0].request_index;
    let backend = over_item_limit.items[0].backend.clone();
    let admitted = over_item_limit.items[0].admitted.clone();
    over_item_limit.items = (0..=filament_contract_codegen::MAX_PERSISTED_ROUTED_GENERATION_ITEMS)
        .map(|_| filament_contract_codegen::RoutedItemOutput {
            request_index,
            backend: backend.clone(),
            admitted: admitted.clone(),
            output: KindOutput::Process,
        })
        .collect();
    assert_eq!(
        over_item_limit.to_persisted_json(),
        Err(filament_contract_codegen::RoutedGenerationReadError::TooManyItems)
    );
    let mut over_output_limit = regenerate();
    let artifact = over_output_limit
        .oracle_artifacts
        .as_ref()
        .and_then(|artifacts| artifacts.first())
        .expect("a Kani group generated oracle artifacts")
        .clone();
    over_output_limit.oracle_artifacts = Some(vec![
        artifact;
        filament_contract_codegen::MAX_PERSISTED_ROUTED_GENERATION_ITEMS
            + 1
    ]);
    assert_eq!(
        over_output_limit.to_persisted_json(),
        Err(filament_contract_codegen::RoutedGenerationReadError::OutputTooLarge)
    );

    let oversized =
        " ".repeat(filament_contract_codegen::MAX_PERSISTED_ROUTED_GENERATION_BYTES + 1);
    assert_eq!(
        RoutedGeneration::from_persisted_json(&oversized, Some(regenerate()), &input.package),
        Err(filament_contract_codegen::RoutedGenerationReadError::RecordTooLarge)
    );
}

fn replace_first_member(
    value: &mut serde_json::Value,
    name: &str,
    replacement: serde_json::Value,
) -> bool {
    if let Some(object) = value.as_object_mut() {
        if object.contains_key(name) {
            object.insert(name.to_owned(), replacement);
            return true;
        }
        for child in object.values_mut() {
            if replace_first_member(child, name, replacement.clone()) {
                return true;
            }
        }
    } else if let Some(array) = value.as_array_mut() {
        for child in array {
            if replace_first_member(child, name, replacement.clone()) {
                return true;
            }
        }
    }
    false
}
