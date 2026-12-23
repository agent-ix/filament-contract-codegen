//! Crate-internal parity checks for state-frame role negotiation.

// The shared model declares fields beyond those this seam test reads directly.
#[allow(dead_code)]
#[path = "../../../../../tests/state_frame_support/model.rs"]
mod model;
// The FSL twin supplies an admitted CheckedPackageV2; this test uses only its package builder.
#[path = "../../../../../tests/state_frame_support/bound_link.rs"]
pub(super) mod bound_link;
#[allow(dead_code)]
#[path = "../../../../../tests/state_frame_support/native_twin.rs"]
pub(super) mod native_twin;

use crate::kani::generate::collection::{
    lower_collection_claim, take_collection_graph_builds, CollectionDomainRefusal, CollectionGraph,
    CollectionOperationLoweringError,
};
use crate::kani::generate::frame::{
    generate_state_frame_obligations, generate_state_frame_role,
    generate_state_frame_role_with_context, StateFrameRequest, StateFrameRoleIdentities,
};
use crate::kani::generate::negotiate::negotiate_kani_obligations;
use crate::kani::generate::outcome::{
    KaniObligationOutcome, KaniObligationRequest, ObligationDisposition, ObligationItem,
    StateFrameLoweringRefusal, StateFrameRefusal, StateFrameRole, UnsupportedObligation,
};
use crate::kani::identity::StateFrameHarness;
use filament_contract_model::{CheckedNodeId, CheckedSemanticNodeV2, CheckedTerm};
use ix_trace_rs::trace;
use std::cell::Cell;

use crate::core::ir::clause::{ClauseGraphView, ClauseNodeIndex};
use crate::oracle::clause::{
    derive_v2_clause_descriptor, derive_v2_clause_descriptor_with_view, generate_v2_clause_oracle,
    generate_v2_clause_oracle_with_view, V2ClauseRefusal,
};

fn frame_link(
    twin: &native_twin::Twin,
    clause: &str,
) -> (tempfile::TempDir, crate::OwnedRuleFunctionLink) {
    let user = tempfile::tempdir().unwrap();
    std::fs::create_dir(user.path().join("src")).unwrap();
    std::fs::write(
        user.path().join("Cargo.toml"),
        "[package]\nname = \"linked-bank\"\nversion = \"0.0.0\"\n",
    )
    .unwrap();
    std::fs::write(
        user.path().join("src/lib.rs"),
        "pub struct Account { pub balance: i64, pub audit: i64 }\nimpl Account { pub fn deposit(&mut self) {} }",
    ).unwrap();
    let relation = format!(
        r#"
profile link = "filament.model.complete/v1";
abstraction Bindings using link {{
    type Bank::Account to "Account" {{ balance to "balance"{}; audit to "audit"{}; }};
    population Bank::accounts to "accounts";
    operation Bank::Account::deposit to "Account::deposit" receiver "self" ();
}}
"#,
        twin.integer_field_view("balance"),
        twin.integer_field_view("audit"),
    );
    let link = bound_link::link_for(
        twin,
        clause,
        &relation,
        user.path(),
    );
    (user, link)
}

/// Two hand-written role identities that differ in node, model and ordinal.
fn role_identities() -> StateFrameRoleIdentities {
    let bounds = filament_exact::Bounds::new(
        crate::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage = filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 4096);
    let node = |name: &str| {
        filament_exact::NodeKey::construct(
            "fixture".to_owned(),
            vec![filament_exact::PathSegment::Text(name.to_owned())],
            0,
            &bounds,
            &storage,
        )
        .expect("a node key")
    };
    StateFrameRoleIdentities::new(
        fsl_package::ObligationIdentity::new(node("contract"), None, 3),
        fsl_package::ObligationIdentity::new(
            node("frame"),
            Some(fsl_package::ModelIdentity::new("model")),
            4,
        ),
    )
    .expect("distinct identities")
}

#[trace("FR-015-AC-177", "TC-025")]
#[test]
fn cancelled_generation_stops_without_a_verdict() {
    use crate::kani::generate::{
        context::{test_context, GenerationContext},
        outcome::KaniObligationError,
    };
    use filament_exact::{Cancel, CancelCause, Stop};

    let twin = native_twin::Twin::new();
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let (_user, link) = frame_link(&twin, "BalanceNeverDrops");
    let request = StateFrameRequest {
        ceilings: crate::kani::test_support::proof_ceilings::proof_ceilings(),
        package: &package,
        clause: &clause,
        link: link.as_link(),
        unwind: crate::kani::abi::KaniUnwind::Explicit(4),
    };
    let identities = role_identities();
    for role in [StateFrameRole::Contract, StateFrameRole::Frame] {
        let cancel = Cancel::new();
        let obligation = role_identity(&identities, role);
        let expected = generate_state_frame_role(
            crate::generation_context::generation_context!(),
            &request,
            role,
            obligation,
        )
        .unwrap()
        .unwrap();
        let actual = generate_state_frame_role_with_context(
            &request,
            role,
            obligation,
            &mut test_context(cancel.clone(), 1_000_000),
            0,
        )
        .unwrap()
        .unwrap();
        assert_eq!(actual, expected);

        let cancelled = Cancel::new();
        cancelled.cancel(CancelCause::Requested);
        let stopped = generate_state_frame_role_with_context(
            &request,
            role,
            obligation,
            &mut test_context(cancelled, 1_000_000),
            0,
        );
        assert!(
            matches!(
                stopped,
                Err(KaniObligationError::Stopped(Stop::Cancelled {
                    cause: CancelCause::Requested
                }))
            ),
            "{stopped:?}"
        );
    }
}

fn role_identity(
    identities: &StateFrameRoleIdentities,
    role: StateFrameRole,
) -> &fsl_package::ObligationIdentity {
    match role {
        StateFrameRole::Contract => identities.contract(),
        StateFrameRole::Frame => identities.frame(),
    }
}

fn clause_test_id(number: u8) -> CheckedNodeId {
    CheckedNodeId {
        package: "fixture".into(),
        path: vec![filament_contract_model::CheckedNodePathSegment::Name(
            number.to_string().into(),
        )],
        ordinal: 0,
    }
}

fn clause_test_node(number: u8, label: &str) -> CheckedSemanticNodeV2 {
    CheckedSemanticNodeV2 {
        node_id: clause_test_id(number),
        owner_model: None,
        check_mode: None,
        schema_version: "filament.checked-semantic-graph/v2".into(),
        node_tag: "expression".into(),
        semantic_form: "literal".into(),
        semantic_type: clause_test_id(0),
        dependencies: Vec::new(),
        occurrences: Vec::new(),
        recursion_group: None,
        declaration: None,
        owner: None,
        body: CheckedTerm::literal_text(clause_test_id(0), label),
    }
}

#[trace("TC-025")]
#[test]
fn collection_lower_calls_reuse_the_admitted_graph_constructor() {
    let (package, function_id) = native_twin::Twin::new().emitted_package("BalanceNeverDrops");
    let missing_quantifier = clause_test_id(255);
    let bounds = filament_exact::Bounds::new(
        crate::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20);
    let _ = take_collection_graph_builds();
    let graph = CollectionGraph::new(&package);
    for _ in 0..3 {
        assert!(matches!(
            lower_collection_claim(&graph, &function_id, &missing_quantifier, &bounds, &storage),
            Err(CollectionOperationLoweringError::Refused(
                CollectionDomainRefusal::UnsupportedShape
            ))
        ));
    }
    assert_eq!(take_collection_graph_builds(), 1);
}

#[trace("FR-014-AC-38", "TC-024")]
#[test]
fn clause_node_index_preserves_first_node_and_reuses_one_walk() {
    let graph = [
        clause_test_node(1, "first"),
        clause_test_node(2, "other"),
        clause_test_node(1, "later"),
    ];
    let visits = Cell::new(0);
    let mut index = ClauseNodeIndex::new();
    for node in graph.iter().inspect(|_| visits.set(visits.get() + 1)) {
        index.insert(node);
    }
    for _ in 0..3 {
        let Some(CheckedTerm::Literal { value: first, .. }) =
            index.node(&clause_test_id(1)).map(|node| &node.body)
        else {
            panic!("first node is a literal");
        };
        assert_eq!(first.as_str(), Some("first"));
        let Some(CheckedTerm::Literal { value: other, .. }) =
            index.node(&clause_test_id(2)).map(|node| &node.body)
        else {
            panic!("other node is a literal");
        };
        assert_eq!(other.as_str(), Some("other"));
        assert!(index.node(&clause_test_id(3)).is_none());
    }
    assert_eq!(visits.get(), graph.len());

    let (package, clause) = native_twin::Twin::new().emitted_package("BalanceNeverDrops");
    let view = ClauseGraphView::new(&package);
    let generation = crate::generation_context::generation_context!();
    let generated = generate_v2_clause_oracle_with_view(
        &clause,
        &view,
        generation.bounds(),
        generation.storage(),
    )
    .unwrap();
    assert_eq!(generated.descriptor.node_id, clause);
    assert_eq!(
        generated,
        generate_v2_clause_oracle(&package, &clause, generation.bounds(), generation.storage(),)
            .unwrap()
    );
}

#[trace("FR-014-AC-38", "TC-024")]
#[test]
fn clause_planning_and_reading_share_one_graph_walk() {
    // A checked graph is a Vec; guard its whole-graph access in the production call sites.
    let reader = include_str!("../../../../core/src/core/ir/clause.rs");
    let source = format!(
        "{}{}",
        include_str!("../../../../oracle/src/oracle/clause.rs"),
        reader
    );
    assert_eq!(
        source.matches(concat!(".resolved_", "graph()")).count(),
        2,
        "the oracle planner and core reader each resolve their graph once"
    );

    let (package, clause) = native_twin::Twin::new().emitted_package("BalanceNeverDrops");
    let view = ClauseGraphView::new(&package);
    let generation = crate::generation_context::generation_context!();
    let descriptor = derive_v2_clause_descriptor_with_view(
        &clause,
        &view,
        generation.bounds(),
        generation.storage(),
    )
    .unwrap();
    assert_eq!(descriptor.node_id, clause);
    assert_eq!(
        descriptor,
        derive_v2_clause_descriptor(&package, &clause, generation.bounds(), generation.storage(),)
            .unwrap()
    );
    let non_clause = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| node.node_tag.as_ref() == "expression")
        .unwrap();
    assert_eq!(
        generate_v2_clause_oracle_with_view(
            &non_clause.node_id,
            &view,
            generation.bounds(),
            generation.storage(),
        ),
        Err(crate::oracle::clause::V2ClauseError::Refused(
            V2ClauseRefusal::NotClause
        ))
    );
}

fn compare_roles(twin: &native_twin::Twin, refused_role: Option<StateFrameRole>) {
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let (_user, link) = frame_link(twin, "BalanceNeverDrops");
    let ceilings = crate::kani::test_support::proof_ceilings::proof_ceilings();
    let direct = StateFrameRequest {
        ceilings,
        package: &package,
        clause: &clause,
        link: link.as_link(),
        unwind: crate::kani::abi::KaniUnwind::Explicit(4),
    };
    let roles = [StateFrameRole::Frame, StateFrameRole::Contract];
    let identities = role_identities();
    let items = roles.map(|role| ObligationItem::StateFrame {
        package: &package,
        clause: &clause,
        role,
        obligation: role_identity(&identities, role),
        link: link.as_link(),
    });
    let outcome = negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings,
            items: &items,
            unwind: crate::kani::abi::KaniUnwind::Explicit(4),
        },
    )
    .expect("well-formed request");
    let KaniObligationOutcome::Emitted {
        records,
        state_frame_harnesses,
        ..
    } = outcome
    else {
        panic!("one refused role must not reject the whole request");
    };
    assert_eq!(records.len(), roles.len());
    let mut emitted = state_frame_harnesses.iter();
    let mut direct_refusal = None;
    for (role, record) in roles.into_iter().zip(&records) {
        assert_eq!(
            record.request_index,
            if role == StateFrameRole::Frame { 0 } else { 1 }
        );
        assert_eq!(record.kind, Some(role.obligation_kind()));
        match generate_state_frame_role(
            crate::generation_context::generation_context!(),
            &direct,
            role,
            role_identity(&identities, role),
        )
        .expect("role generation completes")
        {
            Ok(expected) => {
                let actual = emitted.next().expect("supported role has a harness");
                assert_eq!(
                    &expected.identity.obligation,
                    role_identity(&identities, role),
                    "generate_state_frame_role carries the identity passed for its role"
                );
                assert_eq!(
                    actual, &expected,
                    "exact identity, record and harness bytes"
                );
                assert_eq!(
                    actual.rust.contents.as_bytes(),
                    expected.rust.contents.as_bytes()
                );
                assert_eq!(
                    record.disposition,
                    ObligationDisposition::Supported {
                        harness_symbol: expected.identity.harness_symbol.clone(),
                    }
                );
            }
            Err(refusal) => {
                assert_eq!(Some(role), refused_role, "only the expected role refuses");
                assert_eq!(
                    record.disposition,
                    ObligationDisposition::Unsupported {
                        reason: UnsupportedObligation::StateFrameRefused {
                            refusal: refusal.clone(),
                        },
                    }
                );
                direct_refusal = Some(refusal);
            }
        }
    }
    assert!(emitted.next().is_none(), "no unaccounted harness");
    assert_eq!(
        state_frame_harnesses.len(),
        2 - usize::from(refused_role.is_some())
    );
    assert_eq!(direct_refusal.is_some(), refused_role.is_some());
    if let Some(refusal) = direct_refusal {
        assert_eq!(
            generate_state_frame_obligations(
                crate::generation_context::generation_context!(),
                &direct,
                identities.clone()
            )
            .expect("obligation generation completes"),
            Err(refusal)
        );
    } else {
        let pair = generate_state_frame_obligations(
            crate::generation_context::generation_context!(),
            &direct,
            identities.clone(),
        )
        .expect("obligation generation completes")
        .expect("both roles generate");
        let expected: [&StateFrameHarness; 2] = [&pair.frame, &pair.postcondition];
        assert_eq!(state_frame_harnesses.iter().collect::<Vec<_>>(), expected);
    }
}

#[trace("FR-015-AC-60", "TC-025")]
#[test]
fn state_frame_both_roles_match_direct_generation() {
    compare_roles(&native_twin::Twin::new(), None);
}

#[trace("FR-015-AC-68", "TC-025")]
#[test]
fn state_frame_one_role_refused_matches_direct_generation() {
    compare_roles(
        &native_twin::Twin::build(&["balance", "audit"], &[native_twin::CLAUSES[0]], 0),
        Some(StateFrameRole::Frame),
    );
    compare_roles(
        &native_twin::Twin::with_negated_balance_clause(),
        Some(StateFrameRole::Contract),
    );

    let twin = native_twin::Twin::with_unbounded_audit_clause();
    let (package, clause) = twin.emitted_package("AuditNeverDrops");
    let (_user, link) = frame_link(&twin, "AuditNeverDrops");
    let ceilings = crate::kani::test_support::proof_ceilings::proof_ceilings();
    let direct = StateFrameRequest {
        ceilings,
        package: &package,
        clause: &clause,
        link: link.as_link(),
        unwind: crate::kani::abi::KaniUnwind::Explicit(4),
    };
    let roles = [StateFrameRole::Frame, StateFrameRole::Contract];
    let identities = role_identities();
    let items = roles.map(|role| ObligationItem::StateFrame {
        package: &package,
        clause: &clause,
        role,
        obligation: role_identity(&identities, role),
        link: link.as_link(),
    });
    let outcome = negotiate_kani_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings,
            items: &items,
            unwind: crate::kani::abi::KaniUnwind::Explicit(4),
        },
    )
    .expect("well-formed request");
    let KaniObligationOutcome::Emitted {
        records,
        state_frame_harnesses,
        ..
    } = outcome
    else {
        panic!("refused lowering must retain both item records");
    };
    assert_eq!(records.len(), roles.len());
    assert!(state_frame_harnesses.is_empty());
    let refusals = roles.map(|role| {
        generate_state_frame_role(
            crate::generation_context::generation_context!(),
            &direct,
            role,
            role_identity(&identities, role),
        )
        .expect("role generation completes")
        .unwrap_err()
    });
    assert_eq!(refusals[0], refusals[1]);
    let StateFrameRefusal::NotLowered { refusal } = &refusals[0] else {
        panic!("direct roles must refuse at lowering");
    };
    let StateFrameLoweringRefusal::RequiresBound { unbounded_type, .. } = &**refusal else {
        panic!("unbounded audit must require a bound");
    };
    for (index, record) in records.iter().enumerate() {
        assert_eq!(record.request_index, index);
        assert_eq!(record.kind, Some(roles[index].obligation_kind()));
        assert_eq!(
            record.disposition,
            ObligationDisposition::RequiresBound {
                unbounded_type: unbounded_type.clone(),
            }
        );
    }
    assert_eq!(records[0].disposition, records[1].disposition);
    assert_eq!(
        generate_state_frame_obligations(
            crate::generation_context::generation_context!(),
            &direct,
            identities.clone(),
        )
        .expect("obligation generation completes"),
        Err(refusals[0].clone())
    );
}
