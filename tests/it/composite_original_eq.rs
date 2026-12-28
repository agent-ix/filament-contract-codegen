// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Constructor and public facade controls, without a claim of generated backend verification.

use std::sync::Arc;

use filament_contract_codegen::{
    CompositeBuildError, CompositePacketMember, DependencyLock, LockedSource,
    OriginalCompositeEqContext, OriginalCompositeEqRequest, ReplayInputs,
};
use filament_contract_model::{
    CheckedCompositeOperandDomain, CheckedCompositeOperandError, CheckedCompositeOperands,
    CheckedNodeId, CheckedNodePathSegment, CheckedOccurrence, CheckedPackageEvidence,
    CheckedPackageReadLimits, CheckedPackageV2, CheckedPackageV2ReadResult,
    CheckedScalarOperandChild, CheckedTerm, CheckedUnsupportedCompositeOperand,
    ContractSourceKeyV1,
};
use fsl_replay::{
    parity_obligation, DependencyInput, Domain, DomainKey, DomainKind, EqualityOperator,
    FiniteBound, InconclusiveCause, Integer, NodeKey, OperandIdentity, Origin, ParityArgument,
    ParityBoundRefusal, ParityPreimage, PathSegment, ProofBound, Refinement, ReplayLimits,
    ReplayRefusal, ReplayRequest, ReplayTarget, ScalarIdentityMismatch, SourceIdentity,
    StageLimits, SuppliedLibrary, TerminalValue, VerifiedShadow, VerifiedShadowResult,
};
use ix_trace_rs::trace;

fn value_limits() -> filament_exact::ValueLimits {
    filament_exact::ValueLimits {
        integer_bits: u64::MAX,
        decimal_digits: u64::MAX,
        scale_expansion: u64::MAX,
        text_input_bytes: u64::MAX,
        text_scalars: u64::MAX,
        normalized_scalars: u64::MAX,
        unit_edges: u64::MAX,
        value_occurrences: u64::MAX,
    }
}

fn node_key(package: &CheckedPackageV2, id: &CheckedNodeId) -> NodeKey {
    let (bounds, storage) = key_owners();
    filament_contract_codegen::checked_function_key(package, id, &bounds, &storage)
        .expect("admitted V2 graph resolves the requested key")
}

fn key_owners() -> (filament_exact::Bounds, filament_exact::StorageBudget) {
    (
        filament_exact::Bounds::new(value_limits(), filament_exact::Cancel::new()),
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24),
    )
}

fn integer_bound(lower: i64, upper: i64) -> FiniteBound {
    let (bounds, storage) = key_owners();
    FiniteBound::integer_range(
        Integer::from(lower),
        Integer::from(upper),
        &bounds,
        &storage,
    )
    .expect("bounded integer interval")
}

fn checked_operation_identity(body: &CheckedTerm) -> Option<&str> {
    let CheckedTerm::Application { operation, .. } = body else {
        return None;
    };
    operation.identity()
}

pub(super) const SOURCE: &str = "language \"ix:native\" edition \"1-draft\";\n\
    profile v = \"filament.value.complete/v1\";\n\
    record Q { x: Integer; }\n\
    function f using v(a: Sequence<Int[0, 9]>[0, 3], b: Sequence<Int[0, 9]>[0, 3]): Boolean pure { a = b }\n\
    function n using v(a: Sequence<Int[0, 9]>[0, 3], b: Sequence<Int[0, 9]>[0, 3]): Boolean pure { a != b }\n\
    function g using v(a: Q): Boolean pure { a = Q { x: 1 } }\n\
    function m using v(a: Q): Boolean pure { a != Q { x: 1 } }\n\
    function h using v(): Boolean pure { Q { x: 1 } = Q { x: 2 } }\n\
    function same using v(a: Q): Boolean pure { a = a }\n\
    function ne_lits using v(): Boolean pure { Q { x: 1 } != Q { x: 2 } }\n\
    function ne_same using v(a: Q): Boolean pure { a != a }\n\
    function opt_none using v(a: Option<Boolean>): Boolean pure { a = none }\n";

const REPEATED_SOURCE: &str = "language \"ix:native\" edition \"1-draft\";\n\
    profile v = \"filament.value.complete/v1\";\n\
    function repeated using v(a: Sequence<Int[0, 9]>[0, 3], b: Sequence<Int[0, 9]>[0, 3]): Boolean pure { (a = b) and (a = b) }\n";

fn inputs(source: &str) -> ReplayInputs {
    ReplayInputs {
        clocks: Default::default(),
        decode_limits: crate::unbounded_decode_limits(),
        package_name: "original-eq".to_owned(),
        invocation: crate::test_invocation_ref(),
        function_observation: Some(crate::function_source_observation(
            &crate::test_invocation_ref(),
            filament_semantic_value::value_path::ObservationIdentity {
                authority: "agent-ix".to_owned(),
                identity: "test:pre-snapshot".to_owned(),
            },
        )),
        source: LockedSource {
            authority: "test".to_owned(),
            identity: "original-eq.native".to_owned(),
            bytes: source.as_bytes().to_vec(),
        },
        dependencies: Vec::new(),
        bounds: Arc::new(filament_exact::Bounds::new(
            value_limits(),
            filament_exact::Cancel::new(),
        )),
        storage: Arc::new(filament_exact::StorageBudget::new(
            filament_exact::StorageClass::Workspace,
            1 << 24,
        )),
        stage_limits: fsl_replay::StageLimits::default(),
        supplied_limits: None,
        declared_domains: Vec::new(),
        replay_limits: ReplayLimits::default(),
    }
}

#[derive(Clone)]
struct OriginalPackage {
    checked: CheckedPackageV2,
    raw: fsl_replay::ReplayPackage,
    acquisition: std::sync::Arc<fsl_replay::CheckedClosureCompilation>,
}
impl std::ops::Deref for OriginalPackage {
    type Target = CheckedPackageV2;
    fn deref(&self) -> &Self::Target {
        &self.checked
    }
}
impl OriginalPackage {
    fn into_context(
        self,
        inputs: ReplayInputs,
        function: &str,
        limits: CheckedPackageReadLimits,
    ) -> Result<OriginalCompositeEqContext, CompositeBuildError> {
        OriginalCompositeEqContext::new(
            self.checked,
            self.raw,
            &self.acquisition,
            inputs,
            function,
            limits,
        )
    }
}

fn checked(source: &str) -> OriginalPackage {
    checked_with_dependencies(source, &DependencyInput::default(), &evidence())
}

fn evidence() -> CheckedPackageEvidence {
    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    evidence
}

fn checked_with_dependencies(
    source: &str,
    dependencies: &DependencyInput,
    evidence: &CheckedPackageEvidence,
) -> OriginalPackage {
    let emitted = compiled(source, dependencies);
    read_checked(&emitted, emitted.context().package_bytes(), evidence)
}

fn compiled(
    source: &str,
    dependencies: &DependencyInput,
) -> std::sync::Arc<fsl_replay::CheckedClosureCompilation> {
    acquire(source, dependencies, StageLimits::default())
}

fn acquire(
    source: &str,
    dependencies: &DependencyInput,
    stage_limits: StageLimits,
) -> std::sync::Arc<fsl_replay::CheckedClosureCompilation> {
    let (bounds, storage) = key_owners();
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage, "storage.builder_bytes"),
    );
    let acquisition = fsl_replay::acquire_checked_closure(
        fsl_replay::CompileUnit {
            source: SourceIdentity::new("test", "original-eq.native"),
            package_name: "original-eq".to_owned(),
            path: "original-eq.native",
            bytes: source.as_bytes(),
        },
        &crate::empty_model_packages(),
        dependencies,
        stage_limits,
        ReplayLimits::default(),
        &exec,
    )
    .expect("fixture compiles through public FSL facade");
    std::sync::Arc::new(acquisition)
}

fn read_checked(
    acquisition: &std::sync::Arc<fsl_replay::CheckedClosureCompilation>,
    bytes: &[u8],
    evidence: &CheckedPackageEvidence,
) -> OriginalPackage {
    match CheckedPackageV2::read(bytes, CheckedPackageReadLimits::bounded(), evidence) {
        CheckedPackageV2ReadResult::Admitted(package) => OriginalPackage {
            checked: *package,
            raw: fsl_replay::ReplayPackage::read(bytes, u64::MAX).unwrap(),
            acquisition: std::sync::Arc::clone(acquisition),
        },
        other => panic!("FSL fixture must admit in IR: {other:?}"),
    }
}

// Adversarial emitted-package metadata is admitted through IR's owning reader; no report is built.
fn checked_with_extra_source(
    source: &str,
    extra: &filament_contract_model::CheckedSourceRef,
) -> OriginalPackage {
    let compiled = compiled(source, &DependencyInput::default());
    let mut wire: serde_json::Value =
        serde_json::from_slice(compiled.context().package_bytes()).unwrap();
    wire["lock"]["sources"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::to_value(extra).unwrap());
    let bytes =
        filament_canonical::to_vec(&wire, filament_canonical::Limits::new(1 << 20)).unwrap();
    read_checked(&compiled, &bytes, &evidence())
}

fn context(package: OriginalPackage, function: &str) -> OriginalCompositeEqContext {
    package
        .into_context(
            inputs(SOURCE),
            function,
            CheckedPackageReadLimits::bounded(),
        )
        .unwrap()
}

fn projected_operands(
    package: &CheckedPackageV2,
    node: &CheckedNodeId,
    occurrence: &CheckedOccurrence,
) -> Result<CheckedCompositeOperands, CheckedCompositeOperandError> {
    let bounds = filament_exact::Bounds::new(value_limits(), filament_exact::Cancel::new());
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24);
    package.composite_application_operands(node, occurrence, &bounds, &storage)
}

// Existing FR-033 controls use the claim producer before invoking the new packet-only request
// boundary. FR-024-AC-44/46 swap packets explicitly in their dedicated control below.
trait OriginalRequestFixture {
    fn request(
        &self,
        node: &CheckedNodeId,
        occurrence: &CheckedOccurrence,
        operator: EqualityOperator,
        harness_bounds: &[ProofBound],
    ) -> Result<OriginalCompositeEqRequest, CompositeBuildError>;
}

impl OriginalRequestFixture for OriginalCompositeEqContext {
    fn request(
        &self,
        node: &CheckedNodeId,
        occurrence: &CheckedOccurrence,
        operator: EqualityOperator,
        harness_bounds: &[ProofBound],
    ) -> Result<OriginalCompositeEqRequest, CompositeBuildError> {
        let packet = self.parity_packet(node, occurrence, operator, harness_bounds)?;
        self.request_from_packet(packet, node, occurrence, operator, harness_bounds)
    }
}

fn application(package: &CheckedPackageV2, function: &str) -> (CheckedNodeId, CheckedOccurrence) {
    application_with_operator(package, function, "filament.op.structural.eq")
}

fn application_with_operator(
    package: &CheckedPackageV2,
    function: &str,
    operator: &str,
) -> (CheckedNodeId, CheckedOccurrence) {
    let declaration = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            node.declaration.as_ref().is_some_and(|declaration| {
                declaration.qualified_name == [Box::<str>::from(function)]
            })
        })
        .unwrap();
    let regions = package
        .source_map()
        .iter()
        .filter(|entry| entry.node_id == declaration.node_id)
        .flat_map(|entry| &entry.regions)
        .collect::<Vec<_>>();
    let application = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            checked_operation_identity(&node.body) == Some(operator)
                && package
                    .source_map()
                    .iter()
                    .filter(|entry| entry.node_id == node.node_id)
                    .any(|entry| {
                        entry.regions.iter().any(|region| {
                            regions.iter().any(|outer| {
                                outer.source == region.source
                                    && outer.start <= region.start
                                    && region.end <= outer.end
                            })
                        })
                    })
        })
        .unwrap();
    (
        application.node_id.clone(),
        application.occurrences[0].clone(),
    )
}

pub(super) fn parameter_bounds(
    package: &CheckedPackageV2,
    node: &CheckedNodeId,
    occurrence: &CheckedOccurrence,
) -> Vec<ProofBound> {
    let operands = projected_operands(package, node, occurrence).unwrap();
    operands
        .operands
        .iter()
        .filter_map(|operand| {
            if let CheckedCompositeOperandDomain::Parameter { .. } = operand.domain {
                let CheckedScalarOperandChild::GraphChild(child) = &operand.child else {
                    panic!("graph child")
                };
                Some(node_key(package, child))
            } else {
                None
            }
        })
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .flat_map(|node| {
            [
                ProofBound::new(
                    DomainKey::Node {
                        node: node.clone(),
                        path: vec![],
                    },
                    Some(DomainKind::Collection),
                    FiniteBound::cardinality(3),
                )
                .unwrap(),
                ProofBound::new(
                    DomainKey::Node {
                        node,
                        path: vec![0],
                    },
                    Some(DomainKind::Integer),
                    integer_bound(0, 9),
                )
                .unwrap(),
            ]
        })
        .collect()
}

/// Original parameter/parameter construction reaches a genuine FSL verified report and converter.
/// This is a constructor control with supplied verified evidence, not a generated-family proof.
#[trace("FR-033-AC-1", "FR-033-AC-18", "TC-048")]
#[test]
fn original_parameter_operands_build_positional_identity_and_public_verified_report() {
    let package = checked(SOURCE);
    let (node, occurrence) = application(&package, "f");
    let bounds = parameter_bounds(&package, &node, &occurrence);
    let mut supplied_bounds = parameter_bounds(&package, &node, &occurrence);
    supplied_bounds.push(
        ProofBound::new(
            DomainKey::Population {
                member_type: node_key(&package, &node),
                ordinal: 0,
            },
            Some(DomainKind::Population),
            FiniteBound::cardinality(7),
        )
        .unwrap(),
    );
    let original = projected_operands(&package, &node, &occurrence).unwrap();
    let request = context(package.clone(), "f")
        .request(
            &node,
            &occurrence,
            EqualityOperator::Equal,
            &supplied_bounds,
        )
        .unwrap();
    assert_eq!(request.operands(), &original);
    assert_eq!(request.preimage().arguments.len(), 2);
    for (argument, operand) in request.preimage().arguments.iter().zip(&original.operands) {
        let CheckedScalarOperandChild::GraphChild(child) = &operand.child else {
            panic!("graph child")
        };
        assert_eq!(
            argument.identity,
            OperandIdentity::GraphChild(node_key(&package, child))
        );
        let Domain::Bounds(entries) = &argument.domain else {
            panic!("composite bounds")
        };
        assert_eq!(entries.entries().len(), 2);
        assert!(entries.entries().iter().all(|entry| matches!(entry.domain(), DomainKey::Node { node, .. } if *node == node_key(&package, child))));
    }
    let obligation = parity_obligation(request.preimage()).unwrap();
    assert_eq!(
        obligation,
        fsl_package::ObligationIdentity::new(
            node_key(&package, &node),
            None,
            u32::try_from(occurrence.ordinal).expect("admitted occurrence ordinal fits"),
        )
    );
    let source_body = request.preimage();
    let (copy_bounds, copy_storage) = key_owners();
    let changed_body = ParityPreimage {
        node: source_body.node.clone(),
        occurrence: Origin::construct(
            source_body.occurrence.role().clone(),
            source_body.occurrence.ordinal(),
            &copy_bounds,
            &copy_storage,
        )
        .unwrap(),
        obligation_kind: "other_kind".to_owned(),
        arguments: source_body
            .arguments
            .iter()
            .map(|argument| ParityArgument {
                identity: match &argument.identity {
                    OperandIdentity::GraphChild(node) => OperandIdentity::GraphChild(node.clone()),
                    OperandIdentity::InlineLiteral => OperandIdentity::InlineLiteral,
                },
                domain: match &argument.domain {
                    Domain::Range(range) => {
                        Domain::Range(range.checked_copy(&copy_bounds, &copy_storage).unwrap())
                    }
                    Domain::Bounds(entries) => Domain::Bounds(
                        fsl_replay::BoundEntries::new(
                            entries
                                .entries()
                                .iter()
                                .map(|entry| {
                                    entry.checked_copy(&copy_bounds, &copy_storage).unwrap()
                                })
                                .collect(),
                            &copy_bounds,
                            &copy_storage,
                        )
                        .unwrap(),
                    ),
                },
            })
            .collect(),
    };
    assert_eq!(parity_obligation(&changed_body).unwrap(), obligation);
    let verified = VerifiedShadow {
        success_checks: 1,
        refinement: Refinement::NotExhausted,
    };
    let report = request.settle_verified(verified).unwrap();
    assert_eq!(report.sent().obligation, obligation);
    assert_eq!(report.sent().harness_bounds, bounds);
    assert_eq!(report.sent().limits, value_limits());
    assert_eq!(report.report().claim(), report.sent());
    let settlement = report.settlement().unwrap();
    assert!(matches!(settlement.result(), VerifiedShadowResult::Tested));
    crate::assert_terminal_value_eq!(settlement.terminal_value(), TerminalValue::Tested);
}

/// Eq literal graph children keep singleton source domains, not parameter-bound substitutions.
#[trace("FR-033-AC-1", "FR-033-AC-11", "TC-048")]
#[test]
fn original_literal_operands_retain_graph_children_and_empty_bounds() {
    for (function, literals) in [("g", 1), ("h", 2)] {
        let package = checked(SOURCE);
        let (node, occurrence) = application(&package, function);
        let original = context(package.clone(), function);
        let baseline = original
            .request(&node, &occurrence, EqualityOperator::Equal, &[])
            .unwrap();
        let bounds = baseline
            .operands()
            .operands
            .iter()
            .map(|operand| {
                let CheckedScalarOperandChild::GraphChild(child) = &operand.child else {
                    panic!("graph child")
                };
                ProofBound::new(
                    DomainKey::Node {
                        node: node_key(&package, child),
                        path: vec![0],
                    },
                    Some(DomainKind::Integer),
                    integer_bound(0, 9),
                )
                .unwrap()
            })
            .collect::<Vec<_>>();
        let request = original
            .request(&node, &occurrence, EqualityOperator::Equal, &bounds)
            .unwrap();
        let mut measured_literals = 0;
        for (operand, argument) in request
            .operands()
            .operands
            .iter()
            .zip(&request.preimage().arguments)
        {
            if operand.domain == CheckedCompositeOperandDomain::Literal {
                measured_literals += 1;
                let CheckedScalarOperandChild::GraphChild(child) = &operand.child else {
                    panic!("literal graph child")
                };
                assert_eq!(
                    argument.identity,
                    OperandIdentity::GraphChild(node_key(&package, child))
                );
                let Domain::Bounds(entries) = &argument.domain else {
                    panic!("literal bounds")
                };
                assert!(entries.entries().is_empty());
            } else {
                let OperandIdentity::GraphChild(ref child) = argument.identity else {
                    panic!("parameter graph child")
                };
                let Domain::Bounds(entries) = &argument.domain else {
                    panic!("parameter bounds")
                };
                assert_eq!(entries.entries().len(), 1);
                assert!(entries.entries().iter().all(
                    |entry| matches!(entry.domain(), DomainKey::Node { node, .. } if node == child)
                ));
            }
        }
        assert_eq!(measured_literals, literals);
        let report = baseline
            .settle_verified(VerifiedShadow {
                success_checks: 1,
                refinement: Refinement::NotExhausted,
            })
            .unwrap();
        assert!(matches!(
            report.settlement().unwrap().result(),
            VerifiedShadowResult::Tested
        ));
    }
}

/// Ne keeps the original parameter order, operator and positional O-09 arguments.
#[trace("FR-033-AC-1", "FR-033-AC-11", "TC-048")]
#[test]
fn original_ne_parameter_operands_keep_order_and_operator() {
    let package = checked(SOURCE);
    let (node, occurrence) = application_with_operator(&package, "n", "filament.op.structural.ne");
    let original = projected_operands(&package, &node, &occurrence).unwrap();
    let bounds = parameter_bounds(&package, &node, &occurrence);
    let request = context(package.clone(), "n")
        .request(&node, &occurrence, EqualityOperator::NotEqual, &bounds)
        .unwrap();
    assert_eq!(request.operands(), &original);
    assert_eq!(request.preimage().arguments.len(), 2);
    for (argument, operand) in request.preimage().arguments.iter().zip(&original.operands) {
        let CheckedScalarOperandChild::GraphChild(child) = &operand.child else {
            panic!("graph child")
        };
        assert_eq!(
            argument.identity,
            OperandIdentity::GraphChild(node_key(&package, child))
        );
    }
    assert_ne!(
        request.preimage().arguments[0].identity,
        request.preimage().arguments[1].identity
    );
    let obligation = parity_obligation(request.preimage()).unwrap();
    let report = request
        .settle_verified(VerifiedShadow {
            success_checks: 1,
            refinement: Refinement::NotExhausted,
        })
        .unwrap();
    assert_eq!(report.sent().operator, EqualityOperator::NotEqual);
    assert_eq!(report.sent().obligation, obligation);
    assert_eq!(report.report().claim(), report.sent());
    crate::assert_terminal_value_eq!(
        report.settlement().unwrap().terminal_value(),
        TerminalValue::Tested
    );
}

/// Ne literal graph children retain their singleton source domain and the real operation.
#[trace("FR-033-AC-1", "FR-033-AC-11", "TC-048")]
#[test]
fn original_ne_literal_operand_keeps_empty_bounds() {
    let package = checked(SOURCE);
    let (node, occurrence) = application_with_operator(&package, "m", "filament.op.structural.ne");
    let request = context(package.clone(), "m")
        .request(&node, &occurrence, EqualityOperator::NotEqual, &[])
        .unwrap();
    assert_eq!(request.operands().operands.len(), 2);
    assert_eq!(
        request.operands().operands[1].domain,
        CheckedCompositeOperandDomain::Literal
    );
    let CheckedScalarOperandChild::GraphChild(child) = &request.operands().operands[1].child else {
        panic!("literal graph child")
    };
    assert_eq!(
        request.preimage().arguments[1].identity,
        OperandIdentity::GraphChild(node_key(&package, child))
    );
    let Domain::Bounds(entries) = &request.preimage().arguments[1].domain else {
        panic!("literal bounds")
    };
    assert!(entries.entries().is_empty());
    let report = request
        .settle_verified(VerifiedShadow {
            success_checks: 1,
            refinement: Refinement::NotExhausted,
        })
        .unwrap();
    assert_eq!(report.sent().operator, EqualityOperator::NotEqual);
    assert_eq!(report.report().claim(), report.sent());
    crate::assert_terminal_value_eq!(
        report.settlement().unwrap().terminal_value(),
        TerminalValue::Tested
    );
}

/// A caller cannot select Eq for a Ne node or Ne for an Eq node.
#[trace("FR-033-AC-1", "TC-048")]
#[test]
fn original_operator_mismatch_refuses_with_typed_operators() {
    for (function, node_operator, requested) in [
        ("f", EqualityOperator::Equal, EqualityOperator::NotEqual),
        ("n", EqualityOperator::NotEqual, EqualityOperator::Equal),
    ] {
        let package = checked(SOURCE);
        let identity = match node_operator {
            EqualityOperator::Equal => "filament.op.structural.eq",
            EqualityOperator::NotEqual => "filament.op.structural.ne",
        };
        let (node, occurrence) = application_with_operator(&package, function, identity);
        assert!(matches!(
            context(package.clone(), function).request(&node, &occurrence, requested, &[]),
            Err(CompositeBuildError::OperatorMismatch { requested: actual_requested, actual })
                if actual_requested == requested && actual == node_operator
        ));
    }
}

/// A non-equality operation is refused by the checked package's operand projection as an
/// ineligible operator, whichever operator the caller requests, with no request.
fn assert_ineligible_operator(extra: &str, function: &str, identity: &str) {
    let source = format!("{SOURCE}{extra}\n");
    let package = checked(&source);
    let (node, occurrence) = application_with_operator(&package, function, identity);
    let context = package
        .clone()
        .into_context(
            inputs(&source),
            function,
            CheckedPackageReadLimits::bounded(),
        )
        .unwrap();
    for requested in [EqualityOperator::Equal, EqualityOperator::NotEqual] {
        assert!(matches!(
            context.request(&node, &occurrence, requested, &[]),
            Err(CompositeBuildError::Operands(cause))
                if matches!(*cause, CheckedCompositeOperandError::IneligibleOperator { .. })
        ));
    }
}

/// A comparison is not an equality operation.
#[trace("FR-014-AC-2", "FR-033-AC-1", "TC-024", "TC-048")]
#[test]
fn a_non_equality_operation_refuses_as_an_ineligible_operator() {
    assert_ineligible_operator(
        "function k using v(a: Int[0, 9], b: Int[0, 9]): Boolean pure { a < b }",
        "k",
        "filament.op.integer.lt",
    );
}

/// A quantity conversion is not an equality operation.
#[trace("FR-014-AC-2", "FR-033-AC-1", "TC-024", "TC-048")]
#[test]
fn a_quantity_conversion_refuses_as_an_ineligible_operator() {
    assert_ineligible_operator(
        "dimension Length;\nunit m : Length = rational(1, 1);\nunit cm : Length = rational(1, 100) * m;\nfunction c using v(a: Quantity<cm, Int[0, 1000]>): Quantity<m> pure { convert<Quantity<m>>(a) }",
        "c",
        "filament.op.quantity.convert",
    );
}

/// One retained context resolves distinct operation nodes across repeated requests.
#[trace("FR-033-AC-1", "TC-048")]
#[test]
fn repeated_requests_keep_each_nodes_original_operation() {
    let package = checked(SOURCE);
    let (equal_node, equal_occurrence) = application(&package, "f");
    let (not_equal_node, not_equal_occurrence) =
        application_with_operator(&package, "n", "filament.op.structural.ne");
    let context = context(package.clone(), "f");

    let equal = context
        .request(&equal_node, &equal_occurrence, EqualityOperator::Equal, &[])
        .unwrap();
    let not_equal = context
        .request(
            &not_equal_node,
            &not_equal_occurrence,
            EqualityOperator::NotEqual,
            &[],
        )
        .unwrap();

    assert_eq!(equal.preimage().node, node_key(&package, &equal_node));
    assert_eq!(
        not_equal.preimage().node,
        node_key(&package, &not_equal_node)
    );
    assert!(matches!(
        context.request(
            &not_equal_node,
            &not_equal_occurrence,
            EqualityOperator::Equal,
            &[],
        ),
        Err(CompositeBuildError::OperatorMismatch {
            requested: EqualityOperator::Equal,
            actual: EqualityOperator::NotEqual,
        })
    ));
}

/// Repeated parameter positions remain distinct O-09 arguments.
#[trace("FR-033-AC-11", "TC-048")]
#[test]
fn self_comparison_keeps_two_positional_arguments() {
    let package = checked(SOURCE);
    let (node, occurrence) = application(&package, "same");
    let request = context(package.clone(), "same")
        .request(&node, &occurrence, EqualityOperator::Equal, &[])
        .unwrap();
    assert_eq!(request.preimage().arguments.len(), 2);
    assert_eq!(
        request.preimage().arguments[0].identity,
        request.preimage().arguments[1].identity
    );
    let report = request
        .settle_verified(VerifiedShadow {
            success_checks: 1,
            refinement: Refinement::NotExhausted,
        })
        .unwrap();
    assert!(matches!(
        report.settlement().unwrap().result(),
        VerifiedShadowResult::Tested
    ));
}

/// Ne over two composite literals keeps NotEqual and two empty-bounds graph children.
#[trace("FR-033-AC-14", "TC-048")]
#[test]
fn original_ne_literal_literal_keeps_two_empty_bounds_children() {
    let package = checked(SOURCE);
    let (node, occurrence) =
        application_with_operator(&package, "ne_lits", "filament.op.structural.ne");
    let request = context(package.clone(), "ne_lits")
        .request(&node, &occurrence, EqualityOperator::NotEqual, &[])
        .unwrap();
    assert_eq!(request.preimage().arguments.len(), 2);
    for (operand, argument) in request
        .operands()
        .operands
        .iter()
        .zip(&request.preimage().arguments)
    {
        assert_eq!(operand.domain, CheckedCompositeOperandDomain::Literal);
        let CheckedScalarOperandChild::GraphChild(child) = &operand.child else {
            panic!("literal graph child")
        };
        assert_eq!(
            argument.identity,
            OperandIdentity::GraphChild(node_key(&package, child))
        );
        let Domain::Bounds(entries) = &argument.domain else {
            panic!("literal bounds")
        };
        assert!(entries.entries().is_empty());
    }
    assert_ne!(
        request.preimage().arguments[0].identity,
        request.preimage().arguments[1].identity
    );
    let report = request
        .settle_verified(VerifiedShadow {
            success_checks: 1,
            refinement: Refinement::NotExhausted,
        })
        .unwrap();
    assert_eq!(report.sent().operator, EqualityOperator::NotEqual);
    crate::assert_terminal_value_eq!(
        report.settlement().unwrap().terminal_value(),
        TerminalValue::Tested
    );
    let wrong = context(package.clone(), "ne_lits").request(
        &node,
        &occurrence,
        EqualityOperator::Equal,
        &[],
    );
    assert!(matches!(
        wrong,
        Err(CompositeBuildError::OperatorMismatch {
            requested: EqualityOperator::Equal,
            actual: EqualityOperator::NotEqual
        })
    ));
}

/// Ne self-comparison keeps two undeduplicated arguments with the same node and drawn bounds.
#[trace("FR-033-AC-15", "TC-048")]
#[test]
fn original_ne_self_comparison_keeps_two_positional_arguments() {
    let package = checked(SOURCE);
    let (node, occurrence) =
        application_with_operator(&package, "ne_same", "filament.op.structural.ne");
    let bounds = vec![ProofBound::new(
        DomainKey::Node {
            node: node_key(&package, &first_child(&package, &node, &occurrence)),
            path: vec![0],
        },
        Some(DomainKind::Integer),
        integer_bound(0, 9),
    )
    .unwrap()];
    let mut bounds = bounds;
    bounds.push(
        ProofBound::new(
            DomainKey::Population {
                member_type: node_key(&package, &node),
                ordinal: 0,
            },
            Some(DomainKind::Population),
            FiniteBound::cardinality(7),
        )
        .unwrap(),
    );
    let wrong = context(package.clone(), "ne_same").request(
        &node,
        &occurrence,
        EqualityOperator::Equal,
        &bounds,
    );
    assert!(matches!(
        wrong,
        Err(CompositeBuildError::OperatorMismatch {
            requested: EqualityOperator::Equal,
            actual: EqualityOperator::NotEqual
        })
    ));
    let request = context(package.clone(), "ne_same")
        .request(&node, &occurrence, EqualityOperator::NotEqual, &bounds)
        .unwrap();
    let arguments = &request.preimage().arguments;
    assert_eq!(arguments.len(), 2);
    assert_eq!(arguments[0].identity, arguments[1].identity);
    for argument in arguments {
        let Domain::Bounds(entries) = &argument.domain else {
            panic!("bounds")
        };
        assert_eq!(entries.entries().len(), 1);
        assert!(entries
            .entries()
            .iter()
            .all(|entry| matches!(entry.domain(), DomainKey::Node { .. })));
    }
    let report = request
        .settle_verified(VerifiedShadow {
            success_checks: 1,
            refinement: Refinement::NotExhausted,
        })
        .unwrap();
    assert_eq!(report.sent().operator, EqualityOperator::NotEqual);
    crate::assert_terminal_value_eq!(
        report.settlement().unwrap().terminal_value(),
        TerminalValue::Tested
    );
}

fn first_child(
    package: &CheckedPackageV2,
    node: &CheckedNodeId,
    occurrence: &CheckedOccurrence,
) -> CheckedNodeId {
    let operands = projected_operands(package, node, occurrence).unwrap();
    let CheckedScalarOperandChild::GraphChild(child) = &operands.operands[0].child else {
        panic!("graph child")
    };
    child.clone()
}

/// Re-reads the compiled `opt_none` package with its `none` operand replaced by an inline
/// `none` literal of the same Option type, the shape IR's production reader admits. The wire
/// numbers each node's operand slots by first occurrence, so the application is rewritten with
/// the row rewritten to match.
fn opt_none_with_inline_operand() -> OriginalPackage {
    let compiled = compiled(SOURCE, &DependencyInput::default());
    let mut wire: serde_json::Value =
        serde_json::from_slice(compiled.context().package_bytes()).unwrap();
    let is_none = |id: &serde_json::Value| {
        id["path"]
            .as_array()
            .is_some_and(|p| p.last() == Some(&serde_json::json!("none")))
    };
    let index = wire["semantic_graph"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .position(|node| {
            node["body"]["operation"]["identity"] == "filament.op.structural.eq"
                && is_none(&node["body"]["arguments"][1]["target"])
        })
        .expect("opt_none application");
    let none_index = wire["semantic_graph"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .position(|node| is_none(&node["node_id"]))
        .expect("none node");
    let row = wire["semantic_graph"]["operand_rows"][index]
        .as_array()
        .unwrap()
        .clone();
    // Row of the original application: [text, integer, option, parameter, none, boolean].
    let [text, integer, option, parameter, _none, boolean] = &row[..] else {
        panic!("unexpected operand row {row:?}")
    };
    wire["semantic_graph"]["operand_rows"][index] =
        serde_json::json!([text, integer, option, boolean, parameter]);
    let id = |path: serde_json::Value| serde_json::json!({"ordinal": 0, "package": "original-eq", "path": path});
    let parameter_id = id(serde_json::json!([
        "value", "parameter", "name", {"operand": 0}, "a", "level", {"operand": 1}, "0", {"operand": 2}
    ]));
    let node = &mut wire["semantic_graph"]["nodes"][index];
    node["body"]["arguments"] = serde_json::json!([
        {"term": "reference", "target": parameter_id.clone()},
        {
            "term": "literal",
            "type": id(serde_json::json!(["composite_type", "option", {"operand": 3}])),
            "value_kind": "none",
            "value": null
        }
    ]);
    node["dependencies"] = serde_json::json!([parameter_id]);
    node["node_id"] = id(serde_json::json!([
        "expression", "binary", {"operand": 4}, "filament.op.structural.eq", "binary", {"operand": 3}, {"operand": 3}
    ]));
    // The function holding the application names it by id; renumber that id and its row.
    let function = wire["semantic_graph"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .position(|node| node["declaration"]["qualified_name"] == serde_json::json!(["opt_none"]))
        .expect("opt_none function");
    let function_row = wire["semantic_graph"]["operand_rows"][function]
        .as_array()
        .unwrap()
        .clone();
    let [f_text, f_integer, f_option, f_parameter, _f_none, f_boolean] = &function_row[..] else {
        panic!("unexpected function row {function_row:?}")
    };
    wire["semantic_graph"]["operand_rows"][function] =
        serde_json::json!([f_text, f_integer, f_option, f_parameter, f_boolean]);
    let application_id = id(serde_json::json!([
        "expression", "binary", {"operand": 3}, "filament.op.structural.eq", "binary", {"operand": 4}, {"operand": 4}
    ]));
    let function_node = &mut wire["semantic_graph"]["nodes"][function];
    function_node["body"]["members"][1]["value"]["target"] = application_id.clone();
    function_node["dependencies"][0] = application_id;
    // Source-map entries name nodes by document index; the application no longer holds `none`.
    let none_index = serde_json::json!({"node": none_index});
    for entry in wire["source_map"].as_array_mut().unwrap() {
        if let Some(path) = entry["node_id"]["path"].as_array_mut() {
            if path.first() == Some(&serde_json::json!("expression")) {
                path.retain(|segment| *segment != none_index);
            }
        }
    }
    // Equality decisions and body locations both carry the application id.
    for table in ["equality_decisions", "body_locations"] {
        for entry in wire["checked_term_data"][table].as_array_mut().unwrap() {
            if let Some(path) = entry["application"]["path"].as_array_mut() {
                path.retain(|segment| *segment != none_index);
            }
        }
    }
    let bytes =
        filament_canonical::to_vec(&wire, filament_canonical::Limits::new(1 << 22)).unwrap();
    read_checked(&compiled, &bytes, &evidence())
}

/// IR's owning projection reports an inline non-integer operand at its exact position.
/// The replay adapter also requires the authentic emission before selecting any operand.
#[trace("TC-048", "FR-033-AC-17")]
#[test]
fn inline_non_integer_operand_refuses_through_operands_without_a_request() {
    let inline = opt_none_with_inline_operand();
    let (node, occurrence) =
        application_with_operator(&inline, "opt_none", "filament.op.structural.eq");
    assert!(matches!(
        projected_operands(&inline, &node, &occurrence),
        Err(CheckedCompositeOperandError::UnsupportedOperand {
            ordinal: 1,
            reason: CheckedUnsupportedCompositeOperand::InlineNonInteger,
            ..
        })
    ));
    assert!(matches!(
        inline.into_context(
            inputs(SOURCE),
            "opt_none",
            CheckedPackageReadLimits::bounded()
        ),
        Err(CompositeBuildError::ContextMismatch)
    ));

    let graph = checked(SOURCE);
    let (node, occurrence) =
        application_with_operator(&graph, "opt_none", "filament.op.structural.eq");
    let Err(control) =
        context(graph, "opt_none").request(&node, &occurrence, EqualityOperator::Equal, &[])
    else {
        panic!("graph none operand refuses")
    };
    assert!(matches!(
        control,
        CompositeBuildError::Operands(ref cause) if matches!(
            **cause,
            CheckedCompositeOperandError::UnsupportedOperand {
                reason: CheckedUnsupportedCompositeOperand::NonliteralGraphValue,
                ..
            }
        )
    ));
}

/// Changed source bytes refuse before recompilation, including semantically equivalent edits.
#[trace("FR-033-AC-1", "TC-048")]
#[test]
fn wrong_source_refuses_before_invocation() {
    let original = checked(SOURCE);
    let mut wrong_source = inputs(SOURCE);
    wrong_source.source.bytes.push(b'\n');
    assert!(matches!(
        original.into_context(wrong_source, "f", CheckedPackageReadLimits::bounded(),),
        Err(CompositeBuildError::SourceMismatch)
    ));
    let mut wrong_revision = inputs(SOURCE);
    wrong_revision.source.identity.push_str("-changed");
    assert!(matches!(
        checked(SOURCE).into_context(wrong_revision, "f", CheckedPackageReadLimits::bounded(),),
        Err(CompositeBuildError::SourceMismatch)
    ));
    let changed_source = SOURCE.replace("Int[0, 9]", "Int[0, 8]");
    let another_package = checked(&changed_source);
    assert!(matches!(
        another_package.into_context(inputs(SOURCE), "f", CheckedPackageReadLimits::bounded(),),
        Err(CompositeBuildError::SourceMismatch)
    ));
}

/// A genuinely different admitted graph retains the supplied source in its lock but refuses recompilation.
/// Malformed package IDs cannot be constructed through IR admission and are not coverage claims.
#[trace("FR-033-AC-1", "TC-048")]
#[test]
fn different_semantic_package_refuses_before_invocation() {
    let original = checked(SOURCE);
    let changed_source = SOURCE.replace("Int[0, 9]", "Int[0, 8]");
    let changed = OriginalPackage {
        checked: checked(&changed_source).checked,
        ..original
    };
    let (node, occurrence) = application(&changed, "f");
    assert!(matches!(
        context(changed, "f").request(&node, &occurrence, EqualityOperator::Equal, &[]),
        Err(CompositeBuildError::ContextMismatch)
    ));
}

/// A caller cannot pair the original admitted graph with another emission's raw document.
#[trace("FR-033-AC-1", "TC-048")]
#[test]
fn another_raw_emission_refuses_before_invocation() {
    let mut original = checked(SOURCE);
    let substituted = checked(&SOURCE.replace("Int[0, 9]", "Int[0, 8]"));
    assert_ne!(
        original.raw, substituted.raw,
        "the changed domain changes emitted bytes"
    );
    original.raw = substituted.raw;
    let result = original.into_context(inputs(SOURCE), "f", CheckedPackageReadLimits::bounded());
    assert!(
        matches!(&result, Err(CompositeBuildError::ContextMismatch)),
        "another raw emission must refuse at context binding: {:?}",
        result.err()
    );
}

/// Extra retained dependency selection and altered admitted source-lock context refuse distinctly.
#[trace("FR-033-AC-1", "TC-048")]
#[test]
fn retained_selection_and_recompiled_context_mismatch_refuse() {
    let package = checked(SOURCE);
    let mut retained = inputs(SOURCE);
    retained.dependencies.push(DependencyLock {
        refinement_internals: None,
        identity: "test/extra".to_owned(),
        source: retained.source.clone(),
    });
    assert!(matches!(
        package.into_context(retained, "f", CheckedPackageReadLimits::bounded()),
        Err(CompositeBuildError::ContextMismatch)
    ));
    let extra = checked(&format!("{SOURCE}\n"));
    let changed = checked_with_extra_source(SOURCE, &extra.lock().sources[0]);
    assert_ne!(changed.lock(), checked(SOURCE).lock());
    assert!(matches!(
        changed.into_context(inputs(SOURCE), "f", CheckedPackageReadLimits::bounded()),
        Err(CompositeBuildError::ContextMismatch)
    ));
}

/// Absent nodes/occurrences refuse structurally before evidence is accepted; no disagreement is supplied.
#[trace("FR-033-AC-1", "TC-048")]
#[test]
fn wrong_node_and_occurrence_refuse_before_invocation() {
    let package = checked(SOURCE);
    let (node, occurrence) = application(&package, "f");
    let context = context(package.clone(), "f");
    let mut absent = node.clone();
    absent
        .path
        .push(CheckedNodePathSegment::Name("absent".into()));
    assert!(
        matches!(context.request(&absent, &occurrence, EqualityOperator::Equal, &[]), Err(CompositeBuildError::Operands(cause)) if matches!(*cause, CheckedCompositeOperandError::UnknownNode { .. }))
    );
    let mut wrong_occurrence = occurrence.clone();
    wrong_occurrence.ordinal = u64::MAX;
    assert!(
        matches!(context.request(&node, &wrong_occurrence, EqualityOperator::Equal, &[]), Err(CompositeBuildError::Operands(cause)) if matches!(*cause, CheckedCompositeOperandError::MissingOccurrence { .. }))
    );
}

/// Operator parity uses the independently produced, admitted packet for its own checked claim.
#[trace("FR-024-AC-44", "FR-024-AC-46", "TC-035")]
#[test]
fn tc_035_original_composite_request_requires_its_own_packet() {
    let package = checked(SOURCE);
    let (node, occurrence) = application(&package, "f");
    let context = context(package.clone(), "f");
    let packet = context
        .parity_packet(&node, &occurrence, EqualityOperator::Equal, &[])
        .expect("the original checked claim supplies a packet");
    let expected_packet = context
        .parity_packet(&node, &occurrence, EqualityOperator::Equal, &[])
        .expect("the original checked claim supplies an independent packet");
    let request = context
        .request_from_packet(packet, &node, &occurrence, EqualityOperator::Equal, &[])
        .expect("the matching packet can build a request");
    assert_eq!(
        request.wire().replay_target.occurrence_key.as_ref(),
        expected_packet.occurrence_key.as_ref()
    );
    assert_eq!(
        request.wire().backend,
        expected_packet.backend.as_deref().unwrap()
    );
    let (wire, _) = request.into_request();
    let readback =
        fsl_replay_certificate_check::request::decoder::decode(wire, ReplayLimits::default())
            .expect("the packet-backed request has a typed FSL readback");
    assert_eq!(
        readback
            .replay_target()
            .and_then(ReplayTarget::occurrence_key),
        expected_packet.occurrence_key.as_ref()
    );

    let mut wrong_arm = context
        .parity_packet(&node, &occurrence, EqualityOperator::Equal, &[])
        .expect("the checked claim supplies an independent packet");
    wrong_arm.source = Some(fsl_replay::EnvelopeSource::Witness(
        fsl_replay::Witness::parse("<<<assertion|h|c|>>>").expect("valid fixture witness"),
    ));
    assert!(matches!(
        context.request_from_packet(wrong_arm, &node, &occurrence, EqualityOperator::Equal, &[],),
        Err(CompositeBuildError::PacketMismatch(
            CompositePacketMember::SourceArm
        ))
    ));

    let mut wrong_subject = context
        .parity_packet(&node, &occurrence, EqualityOperator::Equal, &[])
        .expect("the checked claim supplies another packet");
    let (bounds, storage) = key_owners();
    wrong_subject.clause_node = Some(
        NodeKey::construct(
            "original-eq".to_owned(),
            vec![PathSegment::Text("other".to_owned())],
            0,
            &bounds,
            &storage,
        )
        .unwrap(),
    );
    assert!(matches!(
        context.request_from_packet(
            wrong_subject,
            &node,
            &occurrence,
            EqualityOperator::Equal,
            &[],
        ),
        Err(CompositeBuildError::PacketMismatch(
            CompositePacketMember::Subject
        ))
    ));

    let mut wrong_occurrence = context
        .parity_packet(&node, &occurrence, EqualityOperator::Equal, &[])
        .expect("the checked claim supplies another packet");
    wrong_occurrence.occurrence_key = Some(fsl_replay::OccurrenceKey::new(
        node_key(&package, &node),
        fsl_replay::Origin::construct(
            fsl_replay::Role::construct("expression".to_owned(), &bounds, &storage).unwrap(),
            u64::MAX,
            &bounds,
            &storage,
        )
        .unwrap(),
    ));
    assert!(matches!(
        context.request_from_packet(
            wrong_occurrence,
            &node,
            &occurrence,
            EqualityOperator::Equal,
            &[],
        ),
        Err(CompositeBuildError::PacketMismatch(
            CompositePacketMember::Occurrence
        ))
    ));

    let mut wrong_target = context
        .parity_packet(&node, &occurrence, EqualityOperator::Equal, &[])
        .expect("the checked claim supplies another packet");
    wrong_target.replay_target = fsl_replay::ReplayTargetMembers::function(
        fsl_replay::QualifiedName::new(vec![fsl_replay::Identifier::construct(
            "g".to_owned(),
            &bounds,
            &storage,
        )
        .expect("valid function name")])
        .expect("valid function selection"),
    );
    assert!(matches!(
        context.request_from_packet(
            wrong_target,
            &node,
            &occurrence,
            EqualityOperator::Equal,
            &[],
        ),
        Err(CompositeBuildError::PacketMismatch(
            CompositePacketMember::Target
        ))
    ));

    let mut wrong_obligation = context
        .parity_packet(&node, &occurrence, EqualityOperator::Equal, &[])
        .expect("the checked claim supplies another packet");
    wrong_obligation.obligation_identity = Some(fsl_package::ObligationIdentity::new(
        node_key(&package, &node),
        None,
        1,
    ));
    assert!(matches!(
        context.request_from_packet(
            wrong_obligation,
            &node,
            &occurrence,
            EqualityOperator::Equal,
            &[],
        ),
        Err(CompositeBuildError::PacketMismatch(
            CompositePacketMember::Obligation
        ))
    ));

    let mut missing_key = context
        .parity_packet(&node, &occurrence, EqualityOperator::Equal, &[])
        .expect("the checked claim supplies another packet");
    missing_key.occurrence_key = None;
    assert!(matches!(
        context.request_from_packet(
            missing_key,
            &node,
            &occurrence,
            EqualityOperator::Equal,
            &[],
        ),
        Err(CompositeBuildError::PacketAdmission(ref cause))
            if matches!(**cause, fsl_replay::WitnessRefusal::MissingMember("occurrence_key"))
    ));
}

/// Two independently selected occurrences of one structural-equality node each retain their
/// own admitted packet key, and swapping those complete packets refuses before request creation.
#[trace("FR-024-AC-44", "FR-024-AC-46", "TC-035")]
#[test]
fn tc_035_original_composite_packets_bind_distinct_real_occurrences() {
    let package = checked(REPEATED_SOURCE);
    let application = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            checked_operation_identity(&node.body) == Some("filament.op.structural.eq")
                && node.occurrences.len() >= 2
        })
        .expect("FSL emits one structural equality node with two actual occurrences");
    let node = application.node_id.clone();
    let first = application.occurrences[0].clone();
    let second = application.occurrences[1].clone();
    assert_ne!(first, second);
    assert_ne!(second.ordinal, 0);
    let context = package
        .into_context(
            inputs(REPEATED_SOURCE),
            "repeated",
            CheckedPackageReadLimits::bounded(),
        )
        .expect("the repeated source selects one checked function");
    let first_packet = context
        .parity_packet(&node, &first, EqualityOperator::Equal, &[])
        .expect("the first checked occurrence produces a packet");
    let second_packet = context
        .parity_packet(&node, &second, EqualityOperator::Equal, &[])
        .expect("the second checked occurrence produces a packet");
    assert_ne!(first_packet.occurrence_key, second_packet.occurrence_key);
    for occurrence in [&first, &second] {
        let packet = context
            .parity_packet(&node, occurrence, EqualityOperator::Equal, &[])
            .expect("the checked occurrence produces an owned packet");
        let expected_packet = context
            .parity_packet(&node, occurrence, EqualityOperator::Equal, &[])
            .expect("the checked occurrence produces an independent packet");
        let request = context
            .request_from_packet(packet, &node, occurrence, EqualityOperator::Equal, &[])
            .expect("the matching independently produced packet is accepted");
        let (wire, _) = request.into_request();
        let readback =
            fsl_replay_certificate_check::request::decoder::decode(wire, ReplayLimits::default())
                .expect("FSL reads the packet-backed occurrence");
        assert_eq!(
            readback
                .replay_target()
                .and_then(ReplayTarget::occurrence_key),
            expected_packet.occurrence_key.as_ref()
        );
    }
    assert!(matches!(
        context.request_from_packet(
            context
                .parity_packet(&node, &second, EqualityOperator::Equal, &[])
                .expect("the second occurrence produces an independent packet"),
            &node,
            &first,
            EqualityOperator::Equal,
            &[],
        ),
        Err(CompositeBuildError::PacketMismatch(
            CompositePacketMember::Occurrence
        ))
    ));
}

/// FSL owns body membership and refuses an admitted node from another function before Disagreed.
#[trace("FR-033-AC-1", "FR-033-AC-12", "TC-048")]
#[test]
fn another_functions_node_reaches_binding_checked_fsl_refusal() {
    let package = checked(SOURCE);
    let (node, occurrence) = application(&package, "g");
    let request = context(package.clone(), "f")
        .request(&node, &occurrence, EqualityOperator::Equal, &[])
        .unwrap();
    let obligation = parity_obligation(request.preimage()).unwrap();
    let report = request
        .settle_verified(VerifiedShadow {
            success_checks: 1,
            refinement: Refinement::Disagreed,
        })
        .unwrap();
    assert_eq!(report.sent().obligation, obligation);
    assert_eq!(report.report().claim(), report.sent());
    let settlement = report.settlement().unwrap();
    let VerifiedShadowResult::Refused(refusal) = settlement.result() else {
        panic!("FSL membership refusal: {:?}", settlement.result())
    };
    assert!(
        matches!(&**refusal, ReplayRefusal::ScalarIdentity(cause) if matches!(&**cause, ScalarIdentityMismatch::Function { node: refused, .. } if *refused == node_key(&package, &node)))
    );
    crate::assert_terminal_value_eq!(
        settlement.terminal_value(),
        TerminalValue::Inconclusive(InconclusiveCause::ReplayRefused(refusal.code()))
    );
}

/// An actual nonoperand Node bound survives CG's filter and FSL refuses it before Disagreed.
#[trace("FR-033-AC-11", "FR-033-AC-12", "TC-048")]
#[test]
fn unrelated_node_bound_reaches_binding_checked_fsl_refusal() {
    let package = checked(SOURCE);
    let (node, occurrence) = application(&package, "f");
    let (other_node, other_occurrence) = application(&package, "g");
    let other_operands = projected_operands(&package, &other_node, &other_occurrence).unwrap();
    let other_parameter = other_operands
        .operands
        .iter()
        .find(|operand| {
            matches!(
                &operand.domain,
                CheckedCompositeOperandDomain::Parameter { .. }
            )
        })
        .expect("g has a record parameter with an Integer field");
    let CheckedScalarOperandChild::GraphChild(child) = &other_parameter.child else {
        panic!("parameter graph child")
    };
    let key = DomainKey::Node {
        node: node_key(&package, child),
        path: vec![0],
    };
    let mut bounds = parameter_bounds(&package, &node, &occurrence);
    assert!(bounds.iter().all(|bound| bound.domain() != &key));
    bounds.push(
        ProofBound::new(key.clone(), Some(DomainKind::Integer), integer_bound(0, 9)).unwrap(),
    );
    let request = context(package.clone(), "f")
        .request(&node, &occurrence, EqualityOperator::Equal, &bounds)
        .unwrap();
    let obligation = parity_obligation(request.preimage()).unwrap();
    let report = request
        .settle_verified(VerifiedShadow {
            success_checks: 1,
            refinement: Refinement::Disagreed,
        })
        .unwrap();
    assert_eq!(report.sent().obligation, obligation);
    assert_eq!(report.sent().harness_bounds, bounds);
    assert_eq!(report.report().claim(), report.sent());
    let settlement = report.settlement().unwrap();
    let VerifiedShadowResult::Refused(refusal) = settlement.result() else {
        panic!("FSL bound refusal: {:?}", settlement.result())
    };
    assert!(
        matches!(&**refusal, ReplayRefusal::ParityBound(cause) if matches!(&**cause, ParityBoundRefusal::HarnessUnknownKey { key: refused } if *refused == key))
    );
    crate::assert_terminal_value_eq!(
        settlement.terminal_value(),
        TerminalValue::Inconclusive(InconclusiveCause::ReplayRefused(refusal.code()))
    );
}

/// The sparse stage selection belongs to the original compile, even when
/// substituting an explicit default would result in the same effective bound.
#[trace("FR-033-AC-1", "TC-048")]
#[test]
fn original_stage_selection_rejects_substituted_sparse_defaults_before_projection() {
    let package = checked(SOURCE);
    let mut retained = inputs(SOURCE);
    retained.stage_limits = retained
        .stage_limits
        .with_named("s1.input_bytes", 1_048_576)
        .unwrap();
    let explicitly_staged = acquire(
        SOURCE,
        &DependencyInput::default(),
        retained.stage_limits.clone(),
    );
    assert_eq!(
        package.acquisition.context().package_bytes(),
        explicitly_staged.context().package_bytes()
    );
    assert!(matches!(
        package.into_context(
            inputs_with_stage(retained.stage_limits.clone()),
            "f",
            CheckedPackageReadLimits::bounded()
        ),
        Err(CompositeBuildError::ContextMismatch)
    ));
    let owning = read_checked(
        &explicitly_staged,
        explicitly_staged.context().package_bytes(),
        &evidence(),
    );
    let context = owning
        .into_context(retained, "f", CheckedPackageReadLimits::bounded())
        .unwrap();
    assert_eq!(
        context.original_context().stage_limits(),
        explicitly_staged.stage_limits()
    );
}

fn inputs_with_stage(stage_limits: StageLimits) -> ReplayInputs {
    let mut retained = inputs(SOURCE);
    retained.stage_limits = stage_limits;
    retained
}

/// The public encoder rejects duplicate bounds within an authentic parameter position.
#[trace("FR-033-AC-11", "TC-048")]
#[test]
fn duplicate_positional_bound_refuses_without_an_obligation() {
    let package = checked(SOURCE);
    let (node, occurrence) = application(&package, "f");
    let mut bounds = parameter_bounds(&package, &node, &occurrence);
    bounds.push(
        parameter_bounds(&package, &node, &occurrence)
            .into_iter()
            .next()
            .expect("one original parameter bound"),
    );
    assert!(matches!(
        context(package.clone(), "f").request(&node, &occurrence, EqualityOperator::Equal, &bounds),
        Err(CompositeBuildError::Identity(
            fsl_replay::IdentityEncodeError::DuplicateKey { .. }
        ))
    ));
}

/// The retained root authenticates the direct and transitive source provision.
#[trace("FR-033-AC-1", "TC-048", "FSpec-FR-323-AC-7")]
#[test]
fn original_imported_context_requires_its_locked_dependency_before_projection() {
    let mut source = SOURCE.replace("record Q", "import \"test/eq-library\" as d;\nrecord Q");
    source.push_str("function testImport using v(x: Int[0, 9]): Boolean pure { d::big(x) }\n");
    let library = |identity: &str, path: &str, body: &str| {
        DependencyLock {
        identity: identity.to_owned(),
        refinement_internals: None,
        source: LockedSource {
            authority: "test".to_owned(),
            identity: path.to_owned(),
            bytes: format!(
                "language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\n{body}\n"
            )
            .into_bytes(),
        },
    }
    };
    let direct = library(
        "test/eq-library",
        "eq-library.native",
        "import \"test/eq-leaf\" as leaf;\n\
         function big using v(x: Int[0, 9]): Boolean pure { leaf::large(x) }",
    );
    let leaf = library(
        "test/eq-leaf",
        "eq-leaf.native",
        "function large using v(x: Int[0, 9]): Boolean pure { x > 1 }",
    );
    let dependencies = |leaf: &DependencyLock| {
        DependencyInput::new([&direct, leaf].map(|entry| SuppliedLibrary {
            identity: entry.identity.clone(),
            source: SourceIdentity::new(
                entry.source.authority.as_str(),
                entry.source.identity.as_str(),
            ),
            path: entry.source.identity.clone(),
            bytes: entry.source.bytes.clone(),
        }))
        .unwrap()
    };
    let emitted = compiled(&source, &dependencies(&leaf));
    let mut read_evidence = emitted.package().evidence().clone();
    emitted
        .package()
        .supply_admitted_dependencies(&mut read_evidence, &key_owners().0)
        .expect("the source acquisition retains the selected packages");
    let package = read_checked(&emitted, emitted.context().package_bytes(), &read_evidence);
    let (node, occurrence) = application(&package, "f");
    let read_limits = CheckedPackageReadLimits::bounded();
    assert!(matches!(
        package.clone().into_context(inputs(&source), "f", read_limits),
        Err(CompositeBuildError::DependencyBytesMissing(identity)) if identity == direct.identity
    ));
    let mut missing = inputs(&source);
    missing.dependencies.push(direct.clone());
    assert!(matches!(
        package.clone().into_context(missing, "f", read_limits),
        Err(CompositeBuildError::DependencyBytesMissing(identity)) if identity == leaf.identity
    ));

    let mut empty_library = leaf.clone();
    empty_library.source.bytes.clear();
    let mut empty = inputs(&source);
    empty.dependencies = vec![direct.clone(), empty_library];
    assert!(matches!(
        package.clone().into_context(empty, "f", read_limits),
        Err(CompositeBuildError::DependencyBytesMissing(identity)) if identity == leaf.identity
    ));

    let retained = || {
        let mut input = inputs(&source);
        input.dependencies = vec![direct.clone(), leaf.clone()];
        input
    };
    let context = package
        .clone()
        .into_context(retained(), "f", read_limits)
        .unwrap();
    assert_eq!(
        context.original_context().stage_limits(),
        &StageLimits::default()
    );
    context
        .request(&node, &occurrence, EqualityOperator::Equal, &[])
        .expect("the original imported dependency authorizes a checked request");

    let foreign = compiled(&source, &dependencies(&leaf));
    assert_eq!(
        foreign.context().package_bytes(),
        emitted.context().package_bytes()
    );
    let mut foreign_evidence = foreign.package().evidence().clone();
    foreign
        .package()
        .supply_admitted_dependencies(&mut foreign_evidence, &key_owners().0)
        .unwrap();
    let mut foreign_admission = package.clone();
    foreign_admission.checked =
        read_checked(&foreign, foreign.context().package_bytes(), &foreign_evidence).checked;
    assert_eq!(foreign_admission.checked, package.checked);
    assert!(matches!(
        foreign_admission.into_context(retained(), "f", read_limits),
        Err(CompositeBuildError::ContextMismatch)
    ));

    let other_leaf = library(
        &leaf.identity,
        &leaf.source.identity,
        "function large using v(x: Int[0, 9]): Boolean pure { x > 2 }",
    );
    let other = compiled(&source, &dependencies(&other_leaf));
    let mut other_evidence = other.package().evidence().clone();
    other
        .package()
        .supply_admitted_dependencies(&mut other_evidence, &key_owners().0)
        .unwrap();
    let mut substituted = package.clone();
    substituted.checked =
        read_checked(&other, other.context().package_bytes(), &other_evidence).checked;
    assert!(matches!(
        substituted.into_context(retained(), "f", read_limits),
        Err(CompositeBuildError::ContextMismatch)
    ));

    let mut changed_library = leaf;
    changed_library.source.bytes.push(b' ');
    let mut changed = inputs(&source);
    changed.dependencies = vec![direct, changed_library];
    assert!(matches!(
        package.into_context(changed, "f", read_limits),
        Err(CompositeBuildError::ContextMismatch)
    ));
}

/// The immutable capability is exposed only by a successfully authenticated request.
#[trace("FR-018-AC-33", "TC-029")]
#[test]
fn original_request_retains_the_actual_compilation_context() {
    let package = checked(SOURCE);
    let (node, occurrence) = application(&package, "f");
    let expected_name = package.name().to_owned();
    let request = context(package.clone(), "f")
        .request(&node, &occurrence, EqualityOperator::Equal, &[])
        .expect("authentic original request");
    assert_eq!(
        request.admitted_context().package_name().to_string(),
        expected_name
    );
}

/// A later IR re-read ceiling remains distinct from source compiler limits.
#[trace("FR-018-AC-35", "TC-029")]
#[test]
fn original_request_preserves_the_owning_reader_limit() {
    let package = checked(SOURCE);
    let (node, occurrence) = application(&package, "f");
    let mut read_limits = CheckedPackageReadLimits::bounded();
    read_limits.bytes = 1;
    let original = package
        .into_context(inputs(SOURCE), "f", read_limits)
        .expect("retaining already-admitted inputs does not re-read them");
    assert!(matches!(
        original.request(&node, &occurrence, EqualityOperator::Equal, &[]),
        Err(CompositeBuildError::PackageReadLimit(_))
    ));
}

/// An invalid reader-relative stage request is not relabeled as ill-typed input.
#[trace("FR-018-AC-35", "TC-029")]
#[test]
fn original_request_preserves_the_above_reader_resource_refusal() {
    let mut retained = inputs(SOURCE);
    retained.stage_limits = retained
        .stage_limits
        .with_named("s1.input_bytes", 1_048_576)
        .unwrap();
    let acquisition = acquire(
        SOURCE,
        &DependencyInput::default(),
        retained.stage_limits.clone(),
    );
    let package = read_checked(
        &acquisition,
        acquisition.context().package_bytes(),
        &evidence(),
    );
    let (node, occurrence) = application(&package, "f");
    retained.replay_limits = ReplayLimits::default().with_input_bytes(1);
    let original = package
        .into_context(retained, "f", CheckedPackageReadLimits::bounded())
        .expect("retain authentic source before request-stage validation");
    assert!(
        matches!(original.request(&node, &occurrence, EqualityOperator::Equal, &[]),
        Err(CompositeBuildError::Recompile(cause))
            if matches!(*cause, fsl_replay::AdmittedRefusal::Resource(fsl_replay::AdmittedResource::AboveReader(_))))
    );
}

/// Reusing an admitted context preserves all publicly observable construction data.
/// This is native construction evidence, not supplied backend or verified-shadow evidence.
#[trace("FR-033-AC-1", "TC-048")]
#[test]
fn retained_context_kr_families_preserve_complete_request_outputs_and_refused_siblings() {
    for unrelated in [4, 8, 16] {
        let mut source = SOURCE.to_owned();
        for index in 0..unrelated {
            source.push_str(&format!(
                "function unrelated{index} using v(a: Integer): Integer pure {{ a }}\n"
            ));
        }
        let mut expected_across_request_counts = None;
        for requests in [2, 4, 8] {
            let package = checked(&source);
            let graph_nodes = package.resolved_graph().nodes.len();
            let original_package_name = package.name().to_owned();
            let (equal_node, equal_occurrence) = application(&package, "f");
            let (not_equal_node, not_equal_occurrence) =
                application_with_operator(&package, "n", "filament.op.structural.ne");
            let retained = package
                .into_context(inputs(&source), "f", CheckedPackageReadLimits::bounded())
                .expect("authentic source supplies one retained context");
            let mut expected_in_context = None;
            for _ in 0..requests {
                let equal = retained
                    .request(&equal_node, &equal_occurrence, EqualityOperator::Equal, &[])
                    .expect("equal request from the original admitted package");
                let not_equal = retained
                    .request(
                        &not_equal_node,
                        &not_equal_occurrence,
                        EqualityOperator::NotEqual,
                        &[],
                    )
                    .expect("not-equal request retains its original operation");
                for request in [&equal, &not_equal] {
                    assert_eq!(
                        request.admitted_context().package_name().to_string(),
                        original_package_name
                    );
                }
                let refusal = retained
                    .request(
                        &equal_node,
                        &equal_occurrence,
                        EqualityOperator::NotEqual,
                        &[],
                    )
                    .expect_err(
                        "a wrong operator must not inherit a healthy sibling's disposition",
                    );
                assert!(matches!(
                    refusal,
                    CompositeBuildError::OperatorMismatch {
                        requested: EqualityOperator::NotEqual,
                        actual: EqualityOperator::Equal
                    }
                ));
                // The owned debug snapshots retain typed claim, limits, operands and preimages;
                // this compares the full request without borrowing non-Clone records past each
                // request's lifetime. It is neither wire serialization nor solver evidence.
                let snapshot = (format!("{equal:?}"), format!("{not_equal:?}"));
                if let Some(expected) = &expected_in_context {
                    assert_eq!(&snapshot, expected);
                } else {
                    expected_in_context = Some(snapshot);
                }
            }
            if let Some(expected) = &expected_across_request_counts {
                assert_eq!(&expected_in_context, expected);
            } else {
                expected_across_request_counts = Some(expected_in_context);
            }
            println!(
                "retained composite baseline K={requests} R={unrelated} G={graph_nodes}: Eq/Ne outputs, original package identities and typed refused siblings preserved"
            );
        }
    }
}
