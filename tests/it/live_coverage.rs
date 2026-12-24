//! Live V2 numeric campaign identity checks.

use ix_trace_rs::trace;

#[test]
#[trace("TC-006", "FR-004-AC-10", "FR-011-AC-18")]
fn live_v2_campaign_matches_the_admitted_package_and_selected_claim() {
    use filament_contract_codegen::{
        run_live_v2_numeric_coverage as run_live_v2_numeric_coverage_bounded,
        LiveBoundCoverageError, LiveBoundCoverageLimits, Population, V2NumericPolicy,
        V2SelectedClaimKey,
    };
    fn run_live_v2_numeric_coverage(
        package: &filament_contract_model::CheckedPackageV2,
        key: V2SelectedClaimKey<'_>,
        population: Population,
        policy: V2NumericPolicy,
        fsl_wire: &[u8],
        limits: LiveBoundCoverageLimits,
        bounds: &filament_exact::Bounds,
        storage: &filament_exact::StorageBudget,
    ) -> Result<filament_contract_codegen::LiveV2NumericCoverageRun, LiveBoundCoverageError> {
        run_live_v2_numeric_coverage_bounded(
            package, key, population, policy, fsl_wire, limits, bounds, storage,
        )
    }
    use fsl_package::wire_id::WireGraph;
    use fsl_replay::spine::{write_clause_run_result, ClauseDisposition, RunBinding};
    use fsl_replay::SettlementBasis;
    use fsl_replay::{OccurrenceKey, Origin, Role};
    use fsl_replay_clause::spine::clause::ClauseRunReport;

    let bounds = filament_exact::Bounds::new(
        filament_codegen_kani_gen::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 65_536);
    let origin = |role: &str, ordinal| {
        Origin::construct(
            Role::construct(role.to_owned(), &bounds, &storage)
                .expect("test role fits its request owners"),
            ordinal,
            &bounds,
            &storage,
        )
        .expect("test origin fits its request owners")
    };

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
            member_reads: Vec::new(),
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
        &bounds,
        &storage,
    )
    .expect("the admitted checked graph resolves its own identities");
    let node = graph
        .key(&clause, &bounds, &storage)
        .expect("selected clause has an FSL structural node key");
    let package_source = filament_contract_model::ContractSourceV1 {
        name: package.name().to_owned().into(),
        lock: package.lock().clone(),
    };
    let claim = OccurrenceKey::new(node.clone(), origin("claim", occurrence.ordinal));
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
        &bounds,
        &storage,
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
        &bounds,
        &storage,
    )
    .expect("foreign admitted graph resolves its own identities");
    let foreign_node = foreign_graph
        .key(&foreign_clause, &bounds, &storage)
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
            &bounds,
            &storage,
        ),
        Err(LiveBoundCoverageError::V2IdentityMismatch(_))
    ));

    // Change the structural claim only; the admitted package remains exact.
    let foreign_claim = OccurrenceKey::new(foreign_node, origin("claim", occurrence.ordinal));
    let foreign_claim_wire = make_wire(package_source.clone(), foreign_claim);
    assert!(matches!(
        run_live_v2_numeric_coverage(
            &package,
            selection,
            Population::Broad,
            policy,
            foreign_claim_wire.as_slice(),
            limits,
            &bounds,
            &storage,
        ),
        Err(LiveBoundCoverageError::V2IdentityMismatch(_))
    ));

    // Keep the admitted package, selected structural node, and claim role exact;
    // only the occurrence ordinal differs in this valid /2 identity.
    let wrong_ordinal = OccurrenceKey::new(
        node.clone(),
        origin(
            "claim",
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
            &bounds,
            &storage,
        ),
        Err(LiveBoundCoverageError::V2IdentityMismatch(_))
    ));

    // Change the occurrence role only; package and structural claim remain exact.
    let wrong_role = OccurrenceKey::new(node, origin("expression", occurrence.ordinal));
    let wrong_role_wire = make_wire(package_source, wrong_role);
    assert!(matches!(
        run_live_v2_numeric_coverage(
            &package,
            selection,
            Population::Broad,
            policy,
            wrong_role_wire.as_slice(),
            limits,
            &bounds,
            &storage,
        ),
        Err(LiveBoundCoverageError::FslWire(_))
    ));
}
