//! FR-015-AC-152 to FR-015-AC-173: `let`, `if` and `case` in a V2 clause harness.
//!
//! Each fixture is a clause compiled from FSL source through `Twin`, or a constructed package where
//! the criterion needs a shape FSL refuses. The default lane measures the generated source and the
//! typed refusals; the `kani` lane (`#[ignore]`) runs the installed controls through CG's
//! two-phase runner.

#![allow(clippy::result_large_err)]

use super::decode_v2_clause_falsification_with_test_owners as decode_v2_clause_falsification;
use filament_contract_codegen::{
    negotiate_kani_native_obligations, KaniInconclusiveReason, KaniObligationOutcome,
    KaniObligationRequest, KaniRunOutcome, KaniV2ClauseObligationHarness, ObligationDisposition,
    ObligationItem, ProofCeilings, UnsupportedObligation, V2ClauseControlReason,
};
use ix_trace_rs::trace;

use super::kani_obligations_state_frame::native_twin::Twin;

#[path = "../checked_package_support/rekey.rs"]
#[allow(dead_code, clippy::duplicate_mod)]
mod rekey;

#[allow(clippy::duplicate_mod)]
#[path = "../checked_package_support/draft_rows.rs"]
mod draft_rows;

use filament_contract_model::{
    CheckedNodeId, CheckedNodeOwner, CheckedPackageEvidence, CheckedPackageReadLimits,
    CheckedPackageV2, CheckedPackageV2ReadResult, CheckedTerm,
};
use serde_json::json;

fn ceilings() -> ProofCeilings {
    ProofCeilings {
        memory_bytes: std::num::NonZeroU64::new(24 * 1024 * 1024 * 1024).unwrap(),
        wall_clock: std::time::Duration::from_secs(30 * 60),
    }
}

fn native_oracle_source(package: &CheckedPackageV2, clause: &CheckedNodeId) -> String {
    let mut context = crate::generation_context::generation_context!();
    filament_contract_codegen::generate_v2_clause_native_oracle(
        package,
        clause,
        context.bounds(),
        context.storage(),
    )
    .expect("the native clause oracle is generated")
    .source
}

/// What the generator makes of the clause `result = (condition)` over the bounded amount fixture.
pub(crate) fn negotiate_twin(
    twin: &Twin,
) -> Result<KaniV2ClauseObligationHarness, UnsupportedObligation> {
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let link = result_clause_link(twin);
    negotiate_package_with_link(&package, &clause, link.as_link())
}

pub(crate) fn result_clause_link(twin: &Twin) -> filament_contract_codegen::OwnedRuleFunctionLink {
    let relation = r#"
profile links = "filament.model.complete/v1";
abstraction Bindings using links {
    type Bank::Account to "Account" { balance to "balance" means Int[0, 1000]; audit to "audit" means Int[0, 1000]; };
    population Bank::accounts to "accounts";
    operation Bank::Account::deposit to "Account::deposit_by_amount_result" receiver "self" (amount to "amount"DEPOSIT_VIEW);
}
"#;
    super::kani_obligations_state_frame::capture_recipe::bound_link::link_for(
        twin,
        "BalanceNeverDrops",
        relation,
        std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/state_frame_support"
        )),
    )
}

pub(crate) fn negotiate_package(
    package: &CheckedPackageV2,
    clause: &CheckedNodeId,
) -> Result<KaniV2ClauseObligationHarness, UnsupportedObligation> {
    negotiate_packages_with_links(&[(package, clause)], &[None])
        .remove(0)
        .map(|harness| harness.expect("a single item emits its harness"))
}

pub(crate) fn negotiate_package_with_link(
    package: &CheckedPackageV2,
    clause: &CheckedNodeId,
    link: filament_contract_codegen::RuleFunctionLink<'_>,
) -> Result<KaniV2ClauseObligationHarness, UnsupportedObligation> {
    negotiate_packages_with_links(&[(package, clause)], &[Some(link)])
        .remove(0)
        .map(|harness| harness.expect("a single item emits its harness"))
}

/// One request holding every `(package, clause)` item: per item, its refusal or its harness
/// (`None` when the item is neither refused nor emitted as a V2 clause harness).
pub(crate) fn negotiate_packages(
    items: &[(&CheckedPackageV2, &CheckedNodeId)],
) -> Vec<Result<Option<KaniV2ClauseObligationHarness>, UnsupportedObligation>> {
    let links = vec![None; items.len()];
    negotiate_packages_with_links(items, &links)
}

fn negotiate_packages_with_links<'a>(
    items: &[(&'a CheckedPackageV2, &'a CheckedNodeId)],
    links: &[Option<filament_contract_codegen::RuleFunctionLink<'a>>],
) -> Vec<Result<Option<KaniV2ClauseObligationHarness>, UnsupportedObligation>> {
    assert_eq!(items.len(), links.len(), "one optional link per item");
    let claims: Vec<_> = items
        .iter()
        .map(|(package, clause)| crate::common::v2_claim::claim_for(package, clause))
        .collect();
    let requests: Vec<_> = items
        .iter()
        .zip(&claims)
        .zip(links)
        .map(
            |(((package, clause), claim), link)| ObligationItem::V2Clause {
                package,
                clause,
                claim,
                link: *link,
                dependencies: None,
            },
        )
        .collect();
    let outcome = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: ceilings(),
            items: &requests,
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
        },
    )
    .expect("the clauses negotiate");
    match outcome {
        KaniObligationOutcome::Emitted {
            v2_clause_harnesses,
            records,
            ..
        } => {
            let mut harnesses = v2_clause_harnesses.into_iter();
            records
                .into_iter()
                .map(|record| match record.disposition {
                    ObligationDisposition::Unsupported { reason } => Err(reason),
                    _ => Ok(harnesses.next()),
                })
                .collect()
        }
        KaniObligationOutcome::Rejected { records } => panic!("rejected: {records:?}"),
    }
}

pub(crate) fn negotiate_condition(
    condition: &str,
) -> Result<KaniV2ClauseObligationHarness, UnsupportedObligation> {
    negotiate_twin(&Twin::with_bounded_amount_implication_condition(condition))
}

// ---- constructed fixtures: an arithmetic node bounded by its own result type ----------------

/// The clause of `twin` with every integer addition node typed by the `amount` range, the shape of
/// FR-015-AC-168, FR-015-AC-169 and FR-015-AC-172. FSL types its arithmetic as mathematical
/// integers, so a bounded node is a constructed package, admitted through Contract IR.
fn bounded_addition(twin: &Twin, maximum: i64) -> (CheckedPackageV2, CheckedNodeId) {
    // The package holds one integer range per typed field; only the amount's ends at `maximum`.
    let maximum = maximum.to_string();
    let mut changed = 0;
    let package = rewrite_nodes(
        twin,
        "BalanceNeverDrops",
        |frame, nodes, _, node, bounds, storage| {
            if node["body"]["operation"]["identity"] != "filament.op.integer.add" {
                return false;
            }
            let bound_position = nodes
                .iter()
                .position(|node| {
                    node["node_tag"] == "bounded_domain"
                        && node["semantic_form"] == "integer_range"
                        && node["body"]["members"].as_array().is_some_and(|members| {
                            members.iter().any(|member| {
                                member["name"] == "max"
                                    && member["value"]["value"].as_str() == Some(maximum.as_str())
                            })
                        })
                })
                .expect("the amount range");
            let bound = frame
                .document_value_with_identity_bounds(
                    &nodes[bound_position]["node_id"],
                    filament_semantic_value::identity_limits::IdentityLimits::default(),
                    bounds,
                    storage,
                )
                .unwrap();
            node["semantic_type"] = bound.clone();
            node["body"]["result_type"] = bound;
            changed += 1;
            true
        },
    );
    assert_eq!(changed, 1, "one addition node is bounded");
    package
}

/// The clause `clause_name` of `twin`'s emitted package with every node `edit` changes rewritten
/// on the wire (its operand row re-authored), admitted again through Contract IR. `edit` gets the
/// original holding rows, the original nodes, the node position and the node's document value.
pub(crate) fn rewrite_nodes(
    twin: &Twin,
    clause_name: &str,
    mut edit: impl FnMut(
        &fsl_package::wire_id::WireGraph,
        &[serde_json::Value],
        usize,
        &mut serde_json::Value,
        &filament_exact::Bounds,
        &filament_exact::StorageBudget,
    ) -> bool,
) -> (CheckedPackageV2, CheckedNodeId) {
    let (package, clause) = twin.emitted_package(clause_name);
    let mut wire = twin.emitted_wire(clause_name);
    let bounds = filament_exact::Bounds::new(
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1_000_000);
    let frame = fsl_package::wire_id::WireGraph::of_package_value(&wire, &bounds, &storage)
        .expect("original holding rows");
    let nodes = wire["semantic_graph"]["nodes"].as_array().unwrap().clone();
    let package_name = wire["name"].as_str().unwrap().to_owned();
    for (position, node) in nodes.iter().enumerate() {
        let mut node = frame
            .document_value_with_identity_bounds(
                node,
                filament_semantic_value::identity_limits::IdentityLimits::default(),
                &bounds,
                &storage,
            )
            .unwrap();
        if !edit(&frame, &nodes, position, &mut node, &bounds, &storage) {
            continue;
        }
        let mut row = Vec::new();
        draft_rows::author_row(&package_name, &mut node, &mut row);
        wire["semantic_graph"]["nodes"][position] = node;
        wire["semantic_graph"]["operand_rows"][position] = json!(row);
    }
    let inputs = twin.state_clause_inputs(&package, &clause, clause_name, (0, 0), (0, 0));
    let [document] = inputs.packages.as_slice() else {
        panic!("one original model document")
    };
    let selected_model = package
        .resolved_graph()
        .nodes
        .iter()
        .find_map(|node| match &node.owner {
            Some(CheckedNodeOwner::ModelRoot { identity }) => Some(identity.to_string()),
            _ => None,
        })
        .expect("the twin selects one model document");
    let mut evidence = CheckedPackageEvidence::new();
    evidence
        .insert_domain_package_document(selected_model, document.bytes.clone())
        .unwrap();
    evidence.support_feature("filament.value.complete/v1");
    let resolved = rekey::resolve_wire(&wire, &evidence, CheckedPackageReadLimits::bounded());
    let CheckedPackageV2ReadResult::Admitted(constructed) = resolved.outcome else {
        panic!("the rewritten package is admitted: {:?}", resolved.outcome)
    };
    (*constructed, resolved.ids.resolve(&clause))
}

fn renamed_let_package(
    condition: &str,
    replacement: &str,
) -> (Twin, CheckedPackageV2, CheckedNodeId) {
    let twin = Twin::with_bounded_amount_implication_condition(condition).with_amount_maximum(999);
    let mut changes = 0;
    let (package, clause) = rewrite_nodes(&twin, "BalanceNeverDrops", |_, _, _, node, _, _| {
        let body = &mut node["body"];
        if body["operation"]["identity"] == "filament.op.control.let"
            && body["arguments"][0]["name"] == "renamed"
        {
            body["arguments"][0]["name"] = json!(replacement);
        } else if node["semantic_form"] == "parameter"
            && node["body"]["members"][0]["name"] == "name"
            && node["body"]["members"][0]["value"]["value"] == "renamed"
        {
            node["body"]["members"][0]["value"]["value"] = json!(replacement);
        } else {
            return false;
        }
        changes += 1;
        true
    });
    assert_eq!(
        changes, 2,
        "the let and its parameter declaration were renamed"
    );
    (twin, package, clause)
}

fn renamed_let_harness(condition: &str, replacement: &str) -> KaniV2ClauseObligationHarness {
    let (twin, package, clause) = renamed_let_package(condition, replacement);
    let link = result_clause_link(&twin);
    negotiate_package_with_link(&package, &clause, link.as_link())
        .expect("the admitted lexical scope lowers")
}

fn check_renamed_let(condition: &str, replacement: &str, label: &str) {
    let (_, package, clause) = renamed_let_package(condition, replacement);
    let oracle = native_oracle_source(&package, &clause);
    let result = |value| {
        super::kani_obligations_v2_option::direct_oracle_result(
            &format!("{label}-{value}"),
            &oracle,
            &format!(
                "oracle_clause(&nx::NativeInteger::new(999_i128), {value}, &bounds, &storage)"
            ),
        )
    };
    assert_eq!(result(false), "Ok(true)", "the bound result at 999");
    assert_eq!(
        result(true),
        "Ok(false)",
        "the result read from the shadowed input is wrong"
    );
}

#[trace("FR-015-AC-170", "TC-025")]
#[test]
fn tc_025_a_constructed_let_shadows_its_operation_parameter() {
    check_renamed_let(
        "result = (let renamed = amount + 2 in renamed <= 1000)",
        "amount",
        "ir1546-parameter-shadow",
    );
}

#[trace("FR-015-AC-173", "TC-025")]
#[test]
fn tc_025_a_constructed_let_shadows_its_enclosing_let() {
    check_renamed_let(
        "result = (let outer = amount + 1 in (let renamed = outer + 1 in renamed <= 1000))",
        "outer",
        "ir1546-enclosing-shadow",
    );
}

fn constructed_harness(condition: &str, maximum: i64) -> KaniV2ClauseObligationHarness {
    let twin =
        Twin::with_bounded_amount_implication_condition(condition).with_amount_maximum(maximum);
    let (package, clause) = bounded_addition(&twin, maximum);
    let link = result_clause_link(&twin);
    negotiate_package_with_link(&package, &clause, link.as_link())
        .expect("the constructed clause lowers")
}

fn constructed_native_source(condition: &str, maximum: i64) -> String {
    let twin =
        Twin::with_bounded_amount_implication_condition(condition).with_amount_maximum(maximum);
    let (package, clause) = bounded_addition(&twin, maximum);
    native_oracle_source(&package, &clause)
}

// ---- default lane: the generated source and the typed refusals -----------------------------

fn oracle_of(condition: &str) -> String {
    let twin = Twin::with_bounded_amount_implication_condition(condition);
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    native_oracle_source(&package, &clause)
}

fn obligation_source(condition: &str) -> String {
    negotiate_condition(condition)
        .expect("the linked control clause lowers")
        .rust
        .contents
        .clone()
}

#[trace("FR-015-AC-154", "FR-015-AC-164", "FR-025-AC-19", "TC-025")]
#[test]
fn tc_025_a_case_inside_let_links_the_nullary_union_index_and_lowers_an_if_arm() {
    let harness = case_harness();
    let [filament_contract_codegen::V2ClauseArgumentGroup::Union {
        parameter,
        draw,
        members,
        ..
    }] = harness.identity.argument_groups.as_slice()
    else {
        panic!(
            "sealed union argument: {:?}",
            harness.identity.argument_groups
        );
    };
    assert_eq!(parameter, "amount");
    assert_eq!(members, &["A", "B", "C"]);
    let argument = harness
        .identity
        .arguments
        .iter()
        .find(|argument| argument.identifier == *draw)
        .unwrap();
    assert_eq!((argument.minimum, argument.maximum), (0, 2));
    let source = &harness.rust.contents;
    assert!(
        source.contains("check_case(&mut linked_state, parameter_amount_current"),
        "{source}"
    );
    assert!(
        source.contains("match parameter_amount_current"),
        "{source}"
    );
}

fn case_harness() -> KaniV2ClauseObligationHarness {
    let twin = Twin::with_bounded_amount_implication_condition(
        "result = (let selected = (case amount { A: false; B: if self.balance >= 0 then true else false; C: false; }) in selected)",
    ).with_union_amount("ix://filament/native/Clock");
    super::kani_obligations_v2_option::linked_harness(&twin, "check_case")
}

#[trace("FR-025-AC-19", "FR-025-AC-22", "TC-036")]
#[test]
fn tc_036_payload_case_preserves_nullary_wire_and_playback() {
    use filament_contract_codegen::{
        kani::output::playback::RenderedValue, Playback, V2ClauseArgumentGroup, WitnessDecodeLimits,
    };
    use fsl_replay_base::witness::WitnessValue;
    let harness = case_harness();
    let [group @ V2ClauseArgumentGroup::Union {
        parameter,
        draw,
        declaration,
        members,
        ..
    }] = harness.identity.argument_groups.as_slice()
    else {
        panic!("{:?}", harness.identity.argument_groups);
    };
    #[derive(serde::Serialize)]
    struct LegacyUnion<'a> {
        kind: &'a str,
        parameter: &'a str,
        draw: &'a str,
        declaration: &'a CheckedNodeId,
        members: &'a [String],
    }
    let legacy = LegacyUnion {
        kind: "union",
        parameter,
        draw,
        declaration,
        members,
    };
    let old_wire = serde_json::to_string(&legacy).unwrap();
    assert_eq!(serde_json::to_string(group).unwrap(), old_wire);
    assert!(harness
        .rust
        .contents
        .contains(&format!("let {draw}: i64 = kani::any();")));
    assert_eq!(harness.identity.arguments.len(), 1);
    let entries = harness
        .identity
        .state_fields
        .iter()
        .map(|field| field.minimum)
        .chain([1_i64])
        .map(|value| {
            (
                RenderedValue {
                    boolean: None,
                    integer: Some(value),
                },
                value.to_le_bytes().to_vec(),
            )
        })
        .collect();
    let path = format!(
        "{}::{}",
        harness.identity.module_symbol, harness.identity.harness_symbol
    );
    let playback = Playback {
        source_len: 0,
        harness: &path,
        check_text: RESULT_CHECK,
        check_clause: "",
        entries,
    };
    let limits = WitnessDecodeLimits {
        bytes: 4096,
        values: 32,
    };
    let values = decode_v2_clause_falsification(&harness, &playback, limits).unwrap();
    assert!(values.iter().any(|(name, value)| name == parameter
        && matches!(value,
        WitnessValue::Union { member, components, .. } if member == "B" && components.is_empty())));
}

const PAYLOAD_CASE: &str = "result = (let selected = (case amount { A(n): (n >= other and other >= n); B(flag): flag; C: false; }) in selected)";
const RETURN_CASE: &str = "case result { A(n): if amount <= 0 then (n <= 1 and n >= 1) else (n <= amount and amount <= n); B(flag): false; C: false; }";

#[trace("FR-015-AC-162", "FR-025-AC-22", "TC-025", "TC-036")]
#[test]
fn tc_036_payload_case_in_authored_precondition_keeps_the_clause_occurrence() {
    let twin = Twin::with_bounded_amount_condition(
        "(case amount { A(n): n >= 1; B(flag): flag; C: false; }) and self.balance >= 0",
    )
    .with_finite_payload_union(false)
    .with_clause_head("pre BalanceNeverDrops using v on Bank::Account::deposit");
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let harness = negotiate_package(&package, &clause).expect("payload precondition emits a cover");
    assert_eq!(harness.identity.clause, clause);
    assert_eq!(
        harness.identity.kind,
        filament_contract_codegen::ObligationKind::Precondition
    );
    assert!(harness.has_valid_provenance());
    assert_eq!(harness.identity.arguments.len(), 3);
}

fn payload_case_twin() -> Twin {
    Twin::with_bounded_amount_implication_condition(PAYLOAD_CASE)
        .with_finite_payload_union(false)
        .with_additional_integer_parameter()
}

fn returned_payload_case_harness() -> KaniV2ClauseObligationHarness {
    let twin = Twin::with_bounded_amount_implication_condition(RETURN_CASE)
        .with_finite_payload_union(true);
    super::kani_obligations_v2_option::linked_harness_with_parameters(
        &twin,
        "return_payload_case",
        "amount to \"amount\" means Int[0, 1000]",
    )
}

#[trace("FR-015-AC-162", "FR-025-AC-22", "TC-025", "TC-036")]
#[test]
fn tc_036_payload_case_preserves_checked_occurrence_and_sealed_positions() {
    use filament_contract_codegen::{
        kani::output::playback::RenderedValue, Playback, V2ClauseArgumentGroup, WitnessDecodeLimits,
    };
    use fsl_replay_base::witness::WitnessValue;
    let twin = payload_case_twin();
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let harness = super::kani_obligations_v2_option::linked_harness_with_parameters(
        &twin,
        "check_payload_case",
        "amount to \"amount\", other to \"other\" means Int[0, 1000]",
    );
    assert!(harness.has_valid_provenance());
    assert_eq!(harness.identity.clause, clause);
    let bounds = filament_exact::Bounds::new(
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1_000_000);
    assert_eq!(
        package
            .structural_key(&clause)
            .and_then(|id| fsl_package::wire_id::structural_key(id, &bounds, &storage).ok())
            .as_ref(),
        Some(harness.obligation.node()),
    );
    let [V2ClauseArgumentGroup::Union {
        draw,
        parameter_node_id: Some(_),
        parameter_slot: Some(0),
        payloads: Some(payloads),
        ..
    }] = harness.identity.argument_groups.as_slice()
    else {
        panic!("{:?}", harness.identity.argument_groups);
    };
    assert_eq!(
        payloads
            .iter()
            .map(|member| member.member.as_str())
            .collect::<Vec<_>>(),
        ["A", "B", "C"]
    );
    assert!(payloads[2].components.is_empty());
    let a = &payloads[0].components[0].draw;
    let b = &payloads[1].components[0].draw;
    let identifiers = harness
        .identity
        .arguments
        .iter()
        .map(|argument| argument.identifier.as_str())
        .collect::<Vec<_>>();
    assert_eq!(identifiers, [draw, a, b, "parameter_other_current"]);
    let rust = &harness.rust.contents;
    assert!(
        rust.contains(&format!(
            "check_payload_case(&mut linked_state, parameter_other_current, match {draw}"
        )),
        "{rust}"
    );
    assert!(rust.contains(&format!("{a} >= 1_i64")), "{rust}");
    assert!(rust.contains(&format!("{a} == 0")), "{rust}");
    assert!(rust.contains(&format!("|| !{b}")), "{rust}");

    let integer = |value: i64| {
        (
            RenderedValue {
                boolean: None,
                integer: Some(value),
            },
            value.to_le_bytes().to_vec(),
        )
    };
    let boolean = |value: bool| {
        (
            RenderedValue {
                boolean: Some(value),
                integer: None,
            },
            vec![u8::from(value)],
        )
    };
    let path = format!(
        "{}::{}",
        harness.identity.module_symbol, harness.identity.harness_symbol
    );
    let playback = |tag, a, b, other| {
        let mut entries = harness
            .identity
            .state_fields
            .iter()
            .map(|field| integer(field.minimum))
            .collect::<Vec<_>>();
        entries.extend([integer(tag), integer(a), boolean(b), integer(other)]);
        Playback {
            source_len: 0,
            harness: &path,
            check_text: RESULT_CHECK,
            check_clause: "",
            entries,
        }
    };
    let limits = WitnessDecodeLimits {
        bytes: 4096,
        values: 32,
    };
    let decode = |value: &Playback<'_>| decode_v2_clause_falsification(&harness, value, limits);
    let audit_slot = harness
        .identity
        .state_fields
        .iter()
        .position(|field| field.field_name == "audit")
        .unwrap();
    let amount_slot = harness.identity.state_fields.len() + 1;
    let mut original = playback(0, 7, false, 5);
    original.entries[audit_slot] = integer(9);
    let mut permuted = original.clone();
    permuted.entries.swap(audit_slot, amount_slot);
    for (entry, member, components) in [
        (original, "A", vec![WitnessValue::Integer(7)]),
        (permuted, "A", vec![WitnessValue::Integer(9)]),
        (
            playback(1, 0, true, 9),
            "B",
            vec![WitnessValue::Boolean(true)],
        ),
        (playback(2, 0, false, 9), "C", vec![]),
    ] {
        assert!(decode(&entry).unwrap().iter().any(|(name, value)| {
            name == "amount"
                && matches!(value, WitnessValue::Union { member: actual, components: values, .. }
                if actual == member && values == &components)
        }));
    }
    let valid = playback(1, 0, true, 9);
    let mut missing = valid.clone();
    missing.entries.pop();
    let mut extra = valid.clone();
    extra.entries.push(integer(0));
    let mut width = valid.clone();
    width.entries[harness.identity.state_fields.len() + 2] = integer(1);
    for invalid in [
        missing,
        extra,
        width,
        playback(3, 0, false, 9),
        playback(0, 0, false, 9),
        playback(1, 7, true, 9),
        playback(0, 7, true, 9),
    ] {
        assert!(decode(&invalid).is_err(), "{invalid:?}");
    }
    for tamper in 0..5 {
        let mut detached = harness.clone();
        match tamper {
            0 => detached.identity.argument_groups.clear(),
            1 => {
                let V2ClauseArgumentGroup::Union { payloads, .. } =
                    &mut detached.identity.argument_groups[0]
                else {
                    unreachable!()
                };
                *payloads = None;
            }
            2 => {
                let V2ClauseArgumentGroup::Union {
                    payloads: Some(payloads),
                    ..
                } = &mut detached.identity.argument_groups[0]
                else {
                    unreachable!()
                };
                payloads[0].components.clear();
            }
            3 => detached.record.contents.push('\n'),
            _ => detached.rust.contents.push('\n'),
        }
        assert!(
            matches!(decode_v2_clause_falsification(&detached, &valid, limits), Err(error)
            if error.code == "cg_witness_harness_provenance_mismatch")
        );
    }
    let mut no_layout = harness.identity.clone();
    no_layout.argument_groups.clear();
    let detached = KaniV2ClauseObligationHarness::generated_for_test(
        no_layout,
        harness.obligation.clone(),
        harness.rust.clone(),
        harness.record.clone(),
    );
    assert!(!detached.has_valid_provenance());
}

#[trace("FR-015-AC-162", "FR-025-AC-23", "TC-025", "TC-036")]
#[test]
fn tc_036_payload_case_reads_one_actual_return_and_refuses_wrong_component_family() {
    let harness = returned_payload_case_harness();
    assert!(harness.has_valid_provenance());
    assert!(harness.identity.argument_groups.is_empty());
    assert!(harness
        .identity
        .arguments
        .iter()
        .all(|draw| !draw.identifier.contains("result")));
    let rust = &harness.rust.contents;
    assert_eq!(rust.matches("return_payload_case(").count(), 1, "{rust}");
    assert!(rust.contains("match &subject_result"), "{rust}");
    assert!(
        rust.contains("the returned V2 union payload lies in its admitted domain"),
        "{rust}"
    );
    assert!(rust.contains("let expected ="), "{rust}");
    let twin = Twin::with_bounded_amount_implication_condition(RETURN_CASE)
        .with_finite_payload_union(true);
    assert!(matches!(
        super::kani_obligations_v2_option::try_linked_harness_with_parameters(
            &twin, "return_wrong_payload_case", "amount to \"_amount\" means Int[0, 1000]",
        ),
        Err(UnsupportedObligation::RuleFunction { source })
            if format!("{:?}", source.code) == "UnsupportedResultAbi"
    ));
}

#[trace(
    "FR-015-AC-162",
    "FR-025-AC-22",
    "FR-025-AC-23",
    "FR-017-AC-63",
    "TC-025",
    "TC-036"
)]
#[test]
#[ignore = "kani lane: installed Kani proof and concrete playback"]
fn tc_036_installed_payload_union_healthy_and_mutant() {
    use filament_contract_codegen::{parse_assertion_playback, WitnessDecodeLimits};
    use fsl_replay_base::witness::WitnessValue;
    const CLAUSE: &str = r#"
        (case result {
            A(n): (case amount { A(a): (a <= n and n <= a); B(b): false; C: false; });
            B(flag): (case amount { A(a): false; B(b): flag = b; C: false; });
            C: (case amount { A(a): false; B(b): false; C: true; });
        }) and self.balance >= 0
    "#;
    const RETURN_CHECK: &str = "the V2 postcondition holds for the produced state";
    const SUBJECT: &str = r#"
extern crate self as filament_user_crate;
pub enum PayloadKind { A(i64), B(bool), C }
pub struct Account { pub balance: i64, pub audit: i64 }
impl Account {
    pub fn map_payload_case(&mut self, amount: PayloadKind) -> PayloadKind {
        /* BODY */
    }
}
"#;
    let twin = Twin::with_bounded_amount_implication_condition(CLAUSE)
        .with_finite_payload_union(true)
        .with_same_payload_union_argument();
    let harness = super::kani_obligations_v2_option::linked_harness(&twin, "map_payload_case");
    let healthy_subject = SUBJECT.replace("/* BODY */", "amount");
    let healthy = ScratchCrate::new_native(
        "payload-union-healthy",
        &format!("{}{healthy_subject}", harness.rust.contents),
    );
    let run = run_installed(&healthy, &harness);
    assert_eq!(run.evidence.outcome, KaniRunOutcome::Verified);
    assert!(run
        .evidence
        .checks
        .iter()
        .any(|check| format!("{:?}", check.status) == "Satisfied"));

    let mutant_subject = SUBJECT.replace(
        "/* BODY */",
        "match amount { PayloadKind::A(7) => PayloadKind::A(8), value => value }",
    );
    let mutant = ScratchCrate::new_native(
        "payload-union-mutant",
        &format!("{}{mutant_subject}", harness.rust.contents),
    );
    let run = run_installed(&mutant, &harness);
    let counterexample = super::kani_obligations_v2_clause_controls::assert_two_phase_structure(
        &run,
        &harness,
        RETURN_CHECK,
    );
    let limits = WitnessDecodeLimits {
        bytes: 65_536,
        values: 16,
    };
    let playback = parse_assertion_playback(
        counterexample,
        harness.identity.harness_symbol.as_str(),
        harness.identity.module_symbol.as_str(),
        limits.bytes,
        limits.values,
    )
    .unwrap();
    let values = decode_v2_clause_falsification(&harness, &playback, limits).unwrap();
    let Some((
        _,
        WitnessValue::Union {
            member, components, ..
        },
    )) = values.iter().find(|(name, _)| name == "amount")
    else {
        panic!("{values:?}");
    };
    assert_eq!(member, "A");
    assert_eq!(components, &[WitnessValue::Integer(7)]);
    let [WitnessValue::Integer(input)] = components.as_slice() else {
        unreachable!()
    };
    let receiver_field = |name: &str| {
        let field = harness
            .identity
            .state_fields
            .iter()
            .find(|field| field.field_name == name)
            .unwrap();
        let Some((_, WitnessValue::Integer(value))) =
            values.iter().find(|(name, _)| name == &field.identifier)
        else {
            panic!("missing replayed receiver field {name}");
        };
        i64::try_from(*value).unwrap()
    };
    let balance = receiver_field("balance");
    let audit = receiver_field("audit");
    let replay = ScratchCrate::new_native(
        "payload-union-replay",
        &format!(
            "{mutant_subject}\n#[test] fn replay_return() {{\n\
         let mut account = Account {{ balance: {balance}, audit: {audit} }};\n\
         assert!(matches!(account.map_payload_case(PayloadKind::A({input})), PayloadKind::A(8)));\n}}"
        ),
    );
    let (passed, output) = replay.host_test("replay_return");
    assert!(passed, "{output}");
    println!("Payload playback selected A({input}); the same mutant subject returned A(8)");
}

fn case_subject(body: &str) -> String {
    format!(
        r#"
extern crate self as filament_user_crate;
pub struct Account {{ pub balance: i64, pub audit: i64 }}
impl Account {{
    pub fn check_case_arithmetic(&mut self, amount: i64, other: i64) -> bool {{ {body} }}
}}
"#
    )
}

fn arithmetic_case_harness() -> KaniV2ClauseObligationHarness {
    let twin = Twin::with_bounded_amount_implication_condition(
        "result = (((case amount { A: other + 1; B: other * 2; C: 0; }) >= 1000) and self.balance >= 0)",
    ).with_union_amount("ix://filament/native/Clock").with_additional_integer_parameter();
    super::kani_obligations_v2_option::linked_harness_with_parameters(
        &twin,
        "check_case_arithmetic",
        "amount to \"amount\", other to \"other\"",
    )
}

#[trace("FR-015-AC-154", "FR-015-AC-158", "FR-017-AC-63", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_installed_linked_case_healthy_verifies() {
    let harness = arithmetic_case_harness();
    let scratch = ScratchCrate::new(
        "ir1447-case-healthy",
        &format!(
            "{}{}",
            harness.rust.contents,
            case_subject("(match amount { 0 => other + 1, 1 => other * 2, _ => 0 }) >= 1000",)
        ),
        None,
    );
    let run = run_installed(&scratch, &harness);
    assert_eq!(run.evidence.outcome, KaniRunOutcome::Verified);
    assert!(run
        .evidence
        .checks
        .iter()
        .any(|check| format!("{:?}", check.status) == "Satisfied"));
}

#[trace(
    "FR-015-AC-154",
    "FR-015-AC-158",
    "FR-025-AC-19",
    "FR-017-AC-63",
    "TC-025"
)]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_installed_linked_case_mutant_is_falsified_at_member_b() {
    use filament_contract_codegen::{parse_assertion_playback, WitnessDecodeLimits};
    use fsl_replay_base::witness::WitnessValue;
    let harness = arithmetic_case_harness();
    let scratch = ScratchCrate::new(
        "ir1447-case-mutant",
        &format!(
            "{}{}",
            harness.rust.contents,
            case_subject(
                "(match amount { 0 => other + 1, 1 if other == 400 => other * 3, 1 => other * 2, _ => 0 }) >= 1000",
            )
        ),
        None,
    );
    let run = run_installed(&scratch, &harness);
    let counterexample = super::kani_obligations_v2_clause_controls::assert_two_phase_structure(
        &run,
        &harness,
        RESULT_CHECK,
    );
    let limits = WitnessDecodeLimits {
        bytes: 65_536,
        values: 4,
    };
    let playback = parse_assertion_playback(
        counterexample,
        harness.identity.harness_symbol.as_str(),
        harness.identity.module_symbol.as_str(),
        limits.bytes,
        limits.values,
    )
    .expect("selected assertion playback");
    let values =
        decode_v2_clause_falsification(&harness, &playback, limits).expect("typed union playback");
    assert!(values.iter().any(|(name, value)| name == "amount" &&
        matches!(value, WitnessValue::Union { member, components, .. } if member == "B" && components.is_empty())));
    assert!(values
        .iter()
        .any(|(name, value)| name == "parameter_other_current"
            && matches!(value, WitnessValue::Integer(400))));
}

#[trace("FR-015-AC-162", "FR-015-AC-167", "TC-025")]
#[test]
fn tc_025_a_case_with_an_unbounded_integer_payload_refuses_at_the_case_node() {
    let twin = Twin::with_bounded_amount_implication_condition(
        "result = ((case amount { A(n): n >= 0; B: true; C: false; }) and self.balance >= 0)",
    )
    .with_union_amount("ix://filament/native/Integer");
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let Err(UnsupportedObligation::V2ClauseControlNotSupported {
        node_id,
        control_node_id,
        operation_identity,
        reason,
    }) = negotiate_package(&package, &clause)
    else {
        panic!("the payload-bearing case must refuse");
    };
    assert_eq!(node_id, clause);
    assert_ne!(control_node_id, node_id);
    assert_eq!(operation_identity, "filament.op.control.case");
    assert_eq!(reason, V2ClauseControlReason::CaseUnionPayloadNotSupported);
}

fn expect_control_refusal(twin: &Twin, operation: &str, expected: V2ClauseControlReason) {
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let Err(UnsupportedObligation::V2ClauseControlNotSupported {
        node_id,
        control_node_id,
        operation_identity,
        reason,
    }) = negotiate_package(&package, &clause)
    else {
        panic!("expected typed control refusal {expected:?}");
    };
    assert_eq!(node_id, clause);
    assert_ne!(control_node_id, node_id);
    assert_eq!(operation_identity, operation);
    assert_eq!(reason, expected);
}

#[trace("FR-015-AC-161", "FR-015-AC-167", "TC-025")]
#[test]
fn tc_025_an_if_whose_branches_are_options_refuses_at_the_if_node() {
    let twin = Twin::with_bounded_amount_implication_condition(
        "result = present(if self.balance >= 0 then amount else amount)",
    )
    .with_option_amount();
    expect_control_refusal(
        &twin,
        "filament.op.control.if",
        V2ClauseControlReason::IfBranchNotNativeScalar,
    );
}

#[trace("FR-015-AC-163", "FR-015-AC-167", "TC-025")]
#[test]
fn tc_025_a_case_with_option_arms_refuses_at_the_case_node() {
    let twin = Twin::with_bounded_amount_implication_condition(
        "result = present(case amount { A: other; B: other; C: other; })",
    )
    .with_union_amount("ix://filament/native/Clock")
    .with_additional_option_parameter();
    expect_control_refusal(
        &twin,
        "filament.op.control.case",
        V2ClauseControlReason::CaseArmNotNativeScalar,
    );
}

#[trace("FR-015-AC-167", "FR-015-AC-171", "TC-025")]
#[test]
fn tc_025_a_case_with_a_computed_union_scrutinee_refuses_at_the_case_node() {
    let twin = Twin::with_bounded_amount_implication_condition(
        "result = (case (if self.balance >= 0 then amount else amount) { A: false; B: true; C: false; })",
    ).with_union_amount("ix://filament/native/Clock");
    expect_control_refusal(
        &twin,
        "filament.op.control.case",
        V2ClauseControlReason::CaseScrutineeNotParameter,
    );
}

#[trace("FR-015-AC-166", "TC-025")]
#[test]
fn tc_025_a_let_of_a_guarded_option_value_passes_the_control_gate() {
    let twin = Twin::with_bounded_amount_implication_condition(
        "result = ((present(amount) implies (let payload = value(amount) in payload <= 1000)) and self.balance >= 0)",
    ).with_option_amount();
    let harness = super::kani_obligations_v2_option::linked_harness(&twin, "check_option");
    assert!(harness
        .rust
        .contents
        .contains("parameter_amount_value_current"));
}

fn expectation_of(source: &str) -> String {
    source
        .lines()
        .find(|line| line.starts_with("let expected = "))
        .expect("the harness carries the independent expectation")
        .to_owned()
}

#[trace("FR-015-AC-152", "TC-025")]
#[test]
fn tc_025_a_let_renders_a_native_binding_and_a_substituted_expectation() {
    let source = oracle_of(LET);
    assert!(source.contains("let bound_0 = value_3("), "{source}");
    assert!(source.contains("value_6(parameter_amount, result_result, &bound_0, bounds, storage)"));
    let expected = expectation_of(&obligation_source(LET));
    assert!(expected.contains("(i128 :: from (parameter_amount_current) + 1_i128) <= 1000_i128"));
    assert!(
        !expected.contains("bound_"),
        "the expectation substitutes the bound value"
    );
}

#[trace("FR-015-AC-153", "TC-025")]
#[test]
fn tc_025_an_if_renders_a_native_if_and_a_selecting_expectation() {
    let source = oracle_of(IF);
    assert!(source.contains("if value_"), "{source}");
    assert!(source.contains("} else {"));
    let expected = expectation_of(&obligation_source(IF));
    assert!(expected.contains("match (i128 :: from (parameter_amount_current) < 500_i128)"));
    assert!(expected.contains("true =>") && expected.contains("false =>"));
}

#[trace("FR-015-AC-164", "TC-025")]
#[test]
fn tc_025_a_let_over_an_if_and_an_if_over_a_let_each_yield_one_harness() {
    for condition in [
        NESTED,
        "result = ((if amount < 500 then (let y = amount + 1 in y) else amount - 1) >= 500)",
        "result = ((let y = amount + 1 in y <= 1000) and (if amount < 500 then amount >= 0 else amount < 900))",
    ] {
        let harness = negotiate_condition(condition)
            .unwrap_or_else(|reason| panic!("{condition}: {reason:?}"));
        assert_eq!(harness.rust.contents.matches("#[kani::proof]").count(), 1);
    }
}

/// The reason, node and operation identity of a refused control clause.
fn control_refusal(condition: &str) -> (V2ClauseControlReason, String) {
    match negotiate_condition(condition) {
        Err(UnsupportedObligation::V2ClauseControlNotSupported {
            reason,
            operation_identity,
            ..
        }) => (reason, operation_identity),
        other => panic!("{condition}: expected a control refusal, got {other:?}"),
    }
}

fn operator_refusal(condition: &str) -> String {
    match negotiate_condition(condition) {
        Err(UnsupportedObligation::V2ClauseOperatorNotSupported {
            operation_identity, ..
        }) => operation_identity,
        other => panic!("{condition}: expected an operator refusal, got {other:?}"),
    }
}

/// A twin whose clause `result = (let q = amount in true)` binds the nullable `amount`.
fn optional_binding() -> Twin {
    Twin::with_bounded_amount_implication_condition("result = (let q = amount in true)")
        .with_option_amount()
}

#[trace("FR-015-AC-160", "FR-015-AC-167", "TC-025")]
#[test]
fn tc_025_a_let_binding_a_non_native_value_is_a_typed_control_refusal_and_spares_a_sibling() {
    let sibling_twin = Twin::with_bounded_amount_implication_condition(LET);
    let (sibling_package, sibling_clause) = sibling_twin.emitted_package("BalanceNeverDrops");
    let sibling_link = result_clause_link(&sibling_twin);
    for (family, twin) in [
        (
            "text",
            Twin::with_bounded_amount_implication_condition(r#"result = (let q = "a" in true)"#),
        ),
        ("option", optional_binding()),
    ] {
        let (package, clause) = twin.emitted_package("BalanceNeverDrops");
        let links = [None, Some(sibling_link.as_link())];
        let mut outcomes = negotiate_packages_with_links(
            &[(&package, &clause), (&sibling_package, &sibling_clause)],
            &links,
        );
        let sibling = outcomes
            .remove(1)
            .expect("the supported sibling is unaffected");
        assert!(sibling.is_some(), "{family}: the sibling keeps its harness");
        match outcomes.remove(0) {
            Err(UnsupportedObligation::V2ClauseControlNotSupported {
                node_id,
                control_node_id,
                operation_identity,
                reason,
            }) => {
                assert_eq!(
                    reason,
                    V2ClauseControlReason::LetValueNotNativeScalar,
                    "{family}"
                );
                assert_eq!(operation_identity, "filament.op.control.let", "{family}");
                assert_eq!(node_id, clause, "{family}: the clause node");
                let Some(CheckedTerm::Application { operation, .. }) =
                    package.term(&control_node_id)
                else {
                    panic!("{family}: the control node holds an application")
                };
                assert_eq!(
                    operation.identity(),
                    Some("filament.op.control.let"),
                    "{family}"
                );
            }
            other => panic!("{family}: expected a control refusal, got {other:?}"),
        }
    }
}

#[trace("FR-015-AC-166", "TC-025")]
#[test]
fn tc_025_the_first_refusal_the_walk_meets_decides() {
    // An unsupported operator met before a failing control.
    assert_eq!(
        operator_refusal(r#"result = (("a" = "a") and (let q = "a" in true))"#),
        "filament.op.string.eq"
    );
    // A failing control met before an unsupported operator: the control's shape check runs on
    // entering its node, before its operands are walked.
    let (reason, _) = control_refusal(r#"result = ((let q = "a" in true) and ("a" = "a"))"#);
    assert_eq!(reason, V2ClauseControlReason::LetValueNotNativeScalar);
    // Two failing controls report the first met.
    let (reason, _) =
        control_refusal(r#"result = ((let p = "a" in true) and (let q = "b" in true))"#);
    assert_eq!(reason, V2ClauseControlReason::LetValueNotNativeScalar);
}

#[trace("FR-015-AC-166", "TC-025")]
#[test]
fn tc_025_a_let_of_an_option_parameter_is_a_control_refusal_not_an_option_refusal() {
    match negotiate_twin(&optional_binding()) {
        Err(UnsupportedObligation::V2ClauseControlNotSupported { reason, .. }) => {
            assert_eq!(reason, V2ClauseControlReason::LetValueNotNativeScalar)
        }
        other => panic!("expected the control refusal, got {other:?}"),
    }
}

// ---- kani lane ---------------------------------------------------------------------------

use super::kani_obligations_v2_clause_controls::{
    assert_two_phase_falsified, run_installed, subject_module, ScratchCrate, RESULT_CHECK,
};

const LET: &str = "result = (let y = amount + 1 in y <= 1000)";
const IF: &str = "result = ((if amount < 500 then amount + 1 else amount - 1) >= 500)";
const NESTED: &str =
    "result = (let y = (if amount < 500 then amount + 1 else amount - 1) in y >= 500)";

const LET_HEALTHY: &str = "amount + 1 <= 1000";
const LET_MUTANT: &str = "amount + 2 <= 1000";
const IF_HEALTHY: &str = "(if amount < 500 { amount + 1 } else { amount - 1 }) >= 500";
const IF_MUTANT: &str = "(if amount <= 500 { amount + 1 } else { amount - 1 }) >= 500";

const INTEGER_CONVERT: &str = "result = (convert<Integer>(amount) >= 1 and self.balance >= 0)";
const INTEGER_NARROW: &str = "result = ((if amount >= 1 and amount <= 999 then convert<Int[1,999]>(amount) >= 999 else false) and self.balance >= 0)";

fn kani_crate(
    label: &str,
    condition: &str,
    subject_body: &str,
) -> (ScratchCrate, KaniV2ClauseObligationHarness) {
    let harness = negotiate_condition(condition).expect("the control clause lowers");
    let scratch = kani_crate_for_harness(label, &harness, subject_body);
    (scratch, harness)
}

fn kani_crate_for_harness(
    label: &str,
    harness: &KaniV2ClauseObligationHarness,
    subject_body: &str,
) -> ScratchCrate {
    kani_crate_for_harness_with_account(
        label,
        harness,
        subject_body,
        super::kani_obligations_v2_clause_controls::linked_account_module().to_owned(),
    )
}

fn kani_crate_for_renamed_let_harness(
    label: &str,
    harness: &KaniV2ClauseObligationHarness,
    subject_body: &str,
) -> ScratchCrate {
    kani_crate_for_harness_with_account(
        label,
        harness,
        subject_body,
        linked_account_module_with_balance_maximum(999),
    )
}

fn kani_crate_for_harness_with_account(
    label: &str,
    harness: &KaniV2ClauseObligationHarness,
    subject_body: &str,
    account_module: String,
) -> ScratchCrate {
    let lib = format!(
        "{}{}{}",
        harness.rust.contents,
        account_module,
        subject_module(subject_body)
    );
    ScratchCrate::new(label, &lib, None)
}

/// This AC-170/173 fixture uses the same inclusive balance maximum admitted by the constructed
/// package; the generic clause-control account fixture retains its separate 1000 cap.
fn linked_account_module_with_balance_maximum(maximum: i64) -> String {
    format!(
        r#"
extern crate self as filament_user_crate;
pub struct Account {{ pub balance: i64, pub audit: i64 }}
impl Account {{
    pub fn deposit_by_amount_result(&mut self, amount: i64) -> bool {{
        self.balance = self.balance.saturating_add(amount).min({maximum});
        crate::subject::check(amount)
    }}
}}
"#
    )
}

const ORDERED_FUNCTION: &str = "function before_pair using v(left: Int[0, 1000], right: Int[0, 1000]): Boolean pure { left < right }\n";
const UNDER_ONE_PREDICATE: &str =
    "predicate UnderOne using v (x: Int[0, 1000]): Boolean { x < 1 }\n";
const RECURSIVE_PREDICATE_SMALL: &str = "function countdown using v(x: Int[0, 3]): Boolean pure decreases(x) { if x < 1 then true else countdown(x - 1) }\n";
const MUTUALLY_RECURSIVE_PREDICATES: &str = concat!(
    "function countdown using v(x: Int[0, 3]): Boolean pure decreases(x) { if x < 1 then true else under(x - 1) }\n",
    "function under using v(x: Int[0, 3]): Boolean pure decreases(x) { if x < 1 then false else countdown(x - 1) }\n",
);

fn recursive_function_harness() -> KaniV2ClauseObligationHarness {
    let twin = Twin::with_bounded_other_precondition_condition("countdown(3)")
        .with_model_profile_declaration(RECURSIVE_PREDICATE_SMALL);
    let (package, clause) = twin.emitted_package("OtherBelowLimit");
    negotiate_package(&package, &clause).expect("bounded recursion lowers with its exact bound")
}

fn recursive_function_harness_with_unwind(unwind: u32) -> KaniV2ClauseObligationHarness {
    recursive_function_harness().with_unwind_for_test(unwind)
}

fn function_call_harness(condition: &str, declaration: &str) -> KaniV2ClauseObligationHarness {
    let twin = Twin::with_bounded_amount_result_postcondition(1000, condition)
        .with_model_profile_declaration(declaration);
    let relation = r#"
profile links = "filament.model.complete/v1";
abstraction Bindings using links {
    type Bank::Account to "Account" { balance to "balance" means Int[0, 1000]; audit to "audit" means Int[0, 1000]; };
    population Bank::accounts to "accounts";
    operation Bank::Account::deposit to "Account::deposit_by_amount_result" receiver "self" (amount to "amount" means Int[0, 1000]);
}
"#;
    let link = super::kani_obligations_state_frame::capture_recipe::bound_link::link_for(
        &twin,
        "BalanceNeverDrops",
        relation,
        std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/state_frame_support"
        )),
    );
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    function_call_linked_harness(&package, &clause, &link)
}

fn function_call_linked_harness(
    package: &CheckedPackageV2,
    clause: &CheckedNodeId,
    link: &filament_contract_codegen::OwnedRuleFunctionLink,
) -> KaniV2ClauseObligationHarness {
    let claims = crate::common::v2_claim::claims_for(package, std::slice::from_ref(clause));
    let outcome = filament_contract_codegen::negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: crate::common::proof_ceilings::proof_ceilings_with_wall_clock(
                std::time::Duration::from_secs(30 * 60),
            ),
            items: &[ObligationItem::V2Clause {
                package,
                clause,
                claim: &claims[0],
                link: Some(link.as_link()),
                dependencies: None,
            }],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(3),
        },
    )
    .expect("the checked call clause negotiates");
    match outcome {
        filament_contract_codegen::KaniObligationOutcome::Emitted {
            v2_clause_harnesses,
            records,
            ..
        } => {
            assert!(
                matches!(
                    records[0].disposition,
                    ObligationDisposition::Supported { .. }
                ),
                "checked function-call clause disposition: {records:#?}"
            );
            v2_clause_harnesses
                .into_iter()
                .next()
                .expect("one call clause harness")
        }
        filament_contract_codegen::KaniObligationOutcome::Rejected { records } => {
            panic!("the checked call clause is admitted: {records:?}")
        }
    }
}

fn function_call_crate(
    label: &str,
    condition: &str,
    declaration: &str,
    subject_body: &str,
) -> (ScratchCrate, KaniV2ClauseObligationHarness) {
    let harness = function_call_harness(condition, declaration);
    let lib = format!(
        "{}{}{}",
        harness.rust.contents,
        super::kani_obligations_v2_clause_controls::linked_account_module(),
        subject_module(subject_body)
    );
    (ScratchCrate::new(label, &lib, None), harness)
}

const IMPORTED_PREDICATE_SOURCE: &str = concat!(
    "language \"ix:native\" edition \"1-draft\";\n",
    "profile v = \"filament.value.complete/v1\";\n",
    "predicate UnderOne using v (x: Int[0, 1000]): Boolean { x < 1 }\n",
);

fn imported_predicate_package(twin: &Twin, clause_name: &str) -> (CheckedPackageV2, CheckedNodeId) {
    imported_package_from_libraries(
        twin,
        clause_name,
        "import \"test/function-library\" as lib;",
        &[(
            "test/function-library",
            "function-library.native",
            IMPORTED_PREDICATE_SOURCE,
        )],
    )
}

fn imported_package_from_libraries(
    twin: &Twin,
    clause_name: &str,
    imports: &str,
    libraries: &[(&str, &str, &str)],
) -> (CheckedPackageV2, CheckedNodeId) {
    use filament_contract_model::{CheckedPackageEvidence, CheckedPackageReadLimits};
    use fsl_replay::{
        acquire_checked_closure, call_site, CallSiteInputs, CallSiteUnit, CompileUnit,
        DependencyInput, ReplayLimits, SourceIdentity, StageLimits, SuppliedLibrary,
    };
    use std::sync::Arc;

    let bounds = filament_exact::Bounds::new(
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1_000_000);
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage.clone(), "test.v2_control_import"),
    );

    let (_, package_name, original_unit, domain) = twin.link_fixture_inputs();
    let original_unit = std::str::from_utf8(original_unit).expect("native unit");
    let unit = original_unit.replacen(
        "profile v = \"filament.value.complete/v1\";",
        &format!("profile v = \"filament.value.complete/v1\";\n{imports}"),
        1,
    );
    assert_ne!(
        unit, original_unit,
        "the fixture selects the import in source"
    );

    let mut supplied = Vec::new();
    let mut checked_libraries = Vec::new();
    for (library, path, source) in libraries {
        let source_identity = SourceIdentity::new("agent-ix", library.replace('/', "-"));
        let compiled = acquire_checked_closure(
            CompileUnit {
                source: source_identity.clone(),
                package_name: (*library).to_owned(),
                path,
                bytes: source.as_bytes(),
            },
            &crate::empty_model_packages(),
            &DependencyInput::default(),
            StageLimits::default(),
            ReplayLimits::default(),
            &exec,
        )
        .expect("FSL admits each standalone dependency library");
        supplied.push(SuppliedLibrary {
            identity: (*library).to_owned(),
            source: source_identity,
            path: (*path).to_owned(),
            bytes: source.as_bytes().to_vec(),
        });
        let library_bytes = compiled.package().package().bytes().to_vec();
        let mut library_evidence = CheckedPackageEvidence::new();
        library_evidence.support_feature("filament.value.complete/v1");
        let read = CheckedPackageV2::read(
            &library_bytes,
            CheckedPackageReadLimits::bounded(),
            &library_evidence,
        );
        let CheckedPackageV2ReadResult::Admitted(package) = read else {
            panic!("strict reader rejected dependency {library}: {read:?}");
        };
        checked_libraries.push(((*library).to_owned(), Arc::new(*package)));
    }
    let dependency = DependencyInput::new(supplied)
        .expect("the source selects the admitted dependency libraries");
    let packages = fsl_model_intake::package_input([domain], &bounds, &storage)
        .expect("the selected model package is valid");
    let clocks = fsl_replay::RequestClocks::default();
    let located = call_site(
        &fsl_cst::ParserContext::new(),
        SourceIdentity::new("agent-ix", package_name.clone()),
        CallSiteUnit::new(package_name.to_owned(), package_name, unit.as_bytes()),
        CallSiteInputs {
            packages: &packages,
            dependencies: &dependency,
            clocks: &clocks,
        },
        &fsl_replay::ClauseName(
            filament_exact::Identifier::construct(clause_name.to_owned(), &bounds, &storage)
                .expect("fixture clause identifier is bounded"),
        ),
        &exec,
    )
    .expect("FSL emits the source-selected clause with its imported call");

    let mut evidence = CheckedPackageEvidence::new();
    evidence.support_feature("filament.value.complete/v1");
    for (identity, package) in checked_libraries {
        evidence
            .insert_dependency_package(identity.as_str(), package)
            .expect("retain each exact selected dependency package");
    }
    evidence
        .insert_domain_package_document("test/bank", domain)
        .expect("retain the selected model document");
    let CheckedPackageV2ReadResult::Admitted(package) = CheckedPackageV2::read(
        &located.package,
        CheckedPackageReadLimits::bounded(),
        &evidence,
    ) else {
        panic!("the strict reader admits the checked importer");
    };
    let clause = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            package.structural_key(&node.node_id).is_some_and(|key| {
                super::kani_obligations_state_frame::native_twin::node_matches_site(
                    key,
                    located.site.node.view(),
                )
            })
        })
        .expect("the located clause is in the admitted graph")
        .node_id
        .clone();
    (*package, clause)
}

fn imported_predicate_harness(condition: &str) -> KaniV2ClauseObligationHarness {
    let twin = Twin::with_bounded_other_precondition_condition(condition);
    let (package, clause) = imported_predicate_package(&twin, "OtherBelowLimit");
    negotiate_package(&package, &clause).expect("the imported predicate lowers")
}

fn nested_imported_predicate_package(
    twin: &Twin,
    clause_name: &str,
) -> (CheckedPackageV2, CheckedNodeId) {
    use filament_contract_model::{CheckedPackageEvidence, CheckedPackageReadLimits};
    use fsl_replay::{
        acquire_checked_closure, call_site, CallSiteInputs, CallSiteUnit, CompileUnit,
        DependencyInput, ReplayLimits, SourceIdentity, StageLimits, SuppliedLibrary,
    };
    use std::sync::Arc;

    let bounds = filament_exact::Bounds::new(
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1_000_000);
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(storage.clone(), "test.v2_control_nested_import"),
    );

    const LEAF: &str = "test/function-leaf";
    const ENTRY: &str = "test/function-entry";
    const LEAF_PATH: &str = "leaf.native";
    const ENTRY_PATH: &str = "entry.native";
    const LEAF_SOURCE: &str = concat!(
        "language \"ix:native\" edition \"1-draft\";\n",
        "profile v = \"filament.value.complete/v1\";\n",
        "predicate UnderOne using v (x: Int[0, 1000]): Boolean { x < 1 }\n",
    );
    const ENTRY_SOURCE: &str = concat!(
        "language \"ix:native\" edition \"1-draft\";\n",
        "profile v = \"filament.value.complete/v1\";\n",
        "import \"test/function-leaf\" as leaf;\n",
        "predicate ViaLeaf using v (x: Int[0, 1000]): Boolean { leaf::UnderOne(x) }\n",
    );

    let leaf_source = SourceIdentity::new("agent-ix", "function-leaf");
    let compiled_leaf = acquire_checked_closure(
        CompileUnit {
            source: leaf_source.clone(),
            package_name: LEAF.to_owned(),
            path: LEAF_PATH,
            bytes: LEAF_SOURCE.as_bytes(),
        },
        &crate::empty_model_packages(),
        &DependencyInput::default(),
        StageLimits::default(),
        ReplayLimits::default(),
        &exec,
    )
    .expect("FSL admits the leaf dependency");
    let mut leaf_evidence = CheckedPackageEvidence::new();
    leaf_evidence.support_feature("filament.value.complete/v1");
    let CheckedPackageV2ReadResult::Admitted(leaf_package) = CheckedPackageV2::read(
        compiled_leaf.package().package().bytes(),
        CheckedPackageReadLimits::bounded(),
        &leaf_evidence,
    ) else {
        panic!("the strict reader admits the leaf package");
    };
    let leaf_package = Arc::new(*leaf_package);

    let leaf_dependency = DependencyInput::new([SuppliedLibrary {
        identity: LEAF.to_owned(),
        source: leaf_source,
        path: LEAF_PATH.to_owned(),
        bytes: LEAF_SOURCE.as_bytes().to_vec(),
    }])
    .expect("the entry selects its leaf");
    let entry_source = SourceIdentity::new("agent-ix", "function-entry");
    let compiled_entry = acquire_checked_closure(
        CompileUnit {
            source: entry_source.clone(),
            package_name: ENTRY.to_owned(),
            path: ENTRY_PATH,
            bytes: ENTRY_SOURCE.as_bytes(),
        },
        &crate::empty_model_packages(),
        &leaf_dependency,
        StageLimits::default(),
        ReplayLimits::default(),
        &exec,
    )
    .expect("FSL admits the entry library calling a second library");
    let mut entry_evidence = CheckedPackageEvidence::new();
    entry_evidence.support_feature("filament.value.complete/v1");
    entry_evidence
        .insert_dependency_package(LEAF, leaf_package.clone())
        .expect("the entry retains its exact selected leaf package");
    let CheckedPackageV2ReadResult::Admitted(entry_package) = CheckedPackageV2::read(
        compiled_entry.package().package().bytes(),
        CheckedPackageReadLimits::bounded(),
        &entry_evidence,
    ) else {
        panic!("the strict reader admits the entry package");
    };

    let entry_dependency = DependencyInput::new([
        SuppliedLibrary {
            identity: LEAF.to_owned(),
            source: SourceIdentity::new("agent-ix", "function-leaf"),
            path: LEAF_PATH.to_owned(),
            bytes: LEAF_SOURCE.as_bytes().to_vec(),
        },
        SuppliedLibrary {
            identity: ENTRY.to_owned(),
            source: entry_source,
            path: ENTRY_PATH.to_owned(),
            bytes: ENTRY_SOURCE.as_bytes().to_vec(),
        },
    ])
    .expect("the importer selects the entry library");
    let (_, package_name, original_unit, domain) = twin.link_fixture_inputs();
    let original_unit = std::str::from_utf8(original_unit).expect("native unit");
    let unit = original_unit.replacen(
        "profile v = \"filament.value.complete/v1\";",
        "profile v = \"filament.value.complete/v1\";\nimport \"test/function-entry\" as lib;",
        1,
    );
    assert_ne!(unit, original_unit);
    let packages = fsl_model_intake::package_input([domain], &bounds, &storage)
        .expect("the selected model package is valid");
    let clocks = fsl_replay::RequestClocks::default();
    let located = call_site(
        &fsl_cst::ParserContext::new(),
        SourceIdentity::new("agent-ix", package_name.clone()),
        CallSiteUnit::new(package_name.to_owned(), package_name, unit.as_bytes()),
        CallSiteInputs {
            packages: &packages,
            dependencies: &entry_dependency,
            clocks: &clocks,
        },
        &fsl_replay::ClauseName(
            filament_exact::Identifier::construct(clause_name.to_owned(), &bounds, &storage)
                .expect("fixture clause identifier is bounded"),
        ),
        &exec,
    )
    .expect("FSL emits the clause with a nested imported predicate call");
    let mut importer_evidence = CheckedPackageEvidence::new();
    importer_evidence.support_feature("filament.value.complete/v1");
    importer_evidence
        .insert_dependency_package(ENTRY, Arc::new(*entry_package))
        .expect("the importer retains the exact selected entry package");
    importer_evidence
        .insert_domain_package_document("test/bank", domain)
        .expect("retain the selected model document");
    let CheckedPackageV2ReadResult::Admitted(package) = CheckedPackageV2::read(
        &located.package,
        CheckedPackageReadLimits::bounded(),
        &importer_evidence,
    ) else {
        panic!("the strict reader admits the importer");
    };
    let clause = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|node| {
            package.structural_key(&node.node_id).is_some_and(|key| {
                super::kani_obligations_state_frame::native_twin::node_matches_site(
                    key,
                    located.site.node.view(),
                )
            })
        })
        .expect("the located clause is in the admitted graph")
        .node_id
        .clone();
    (*package, clause)
}

fn imported_predicate_kani_harness(
    label: &str,
    subject_body: &str,
) -> (ScratchCrate, KaniV2ClauseObligationHarness) {
    use fsl_replay::{CompileUnit, DependencyInput, ReplayLimits, SourceIdentity, StageLimits};
    use fsl_semantics::{check::AdmittedImport, library::LibraryName};

    let bounds = filament_exact::Bounds::new(
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    );
    let storage =
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1_000_000);
    let exec = fsl_foundation::exec::Exec::route_root(
        &bounds,
        fsl_foundation::exec::StorageOwner::new(
            storage.clone(),
            "test.v2_control_imported_harness",
        ),
    );

    let twin = Twin::with_bounded_amount_result_postcondition(1000, "lib::UnderOne(amount)");
    let (package, clause) = imported_predicate_package(&twin, "BalanceNeverDrops");
    let (identity, name, unit, domain) = twin.link_fixture_inputs();
    let library_name = "test/function-library";
    let models = crate::empty_model_packages();
    let imported = fsl_replay::acquire_checked_closure(
        CompileUnit {
            source: SourceIdentity::new("agent-ix", "test-function-library"),
            package_name: library_name.to_owned(),
            path: "function-library.native",
            bytes: IMPORTED_PREDICATE_SOURCE.as_bytes(),
        },
        &models,
        &DependencyInput::default(),
        StageLimits::default(),
        ReplayLimits::default(),
        &exec,
    )
    .expect("compile the imported predicate library");
    let checked_library = imported.handle().fixture_package();
    let library = LibraryName::new(library_name).expect("library name");
    let view = fsl_package::test_support::read_import_view(
        imported.package().package(),
        checked_library.checker_record().source().clone(),
        library.clone(),
        &models,
        &mut Default::default(),
        fsl_package::V2ReadLimits::bounded(1 << 24),
        &Default::default(),
        &bounds,
        exec.storage().budget(),
    )
    .expect("admit the imported predicate interface");
    let unit = std::str::from_utf8(unit).expect("native unit");
    let (language, body) = unit.split_once('\n').expect("language header");
    let (value_profile, body) = body.split_once('\n').expect("value profile");
    let source = format!(
        r#"{language}
profile links = "filament.model.complete/v1";
{value_profile}
import "test/function-library" as lib;
{body}
abstraction Bindings using links {{
    type Bank::Account to "Account" {{ balance to "balance" means Int[0, 1000]; audit to "audit" means Int[0, 1000]; }};
    population Bank::accounts to "accounts";
    operation Bank::Account::deposit to "Account::deposit_by_amount_result" receiver "self" (amount to "amount" means Int[0, 1000]);
}}
"#
    );
    let link = super::kani_obligations_state_frame::capture_recipe::bound_link::export_link::export_from_source_with_imports(
        identity,
        name,
        &source,
        domain,
        &["BalanceNeverDrops"],
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/state_frame_support")),
        vec![AdmittedImport { identity: library, view, graph: checked_library.shared_graph() }],
    ).pop().expect("linked imported predicate");
    let harness = function_call_linked_harness(&package, &clause, &link);
    let source = format!(
        "{}{}{}",
        harness.rust.contents,
        super::kani_obligations_v2_clause_controls::linked_account_module(),
        subject_module(subject_body),
    );
    (ScratchCrate::new_native(label, &source), harness)
}

#[test]
#[trace("FR-015-AC-190", "TC-025")]
fn tc_1456_function_call_checks_arguments_before_a_refusing_body() {
    const REFUSING_DECLARATIONS: &str = concat!(
        "function countdown using v(x: Int[0, 1000]): Int[0, 1000] pure decreases(x) { if x < 1 then 0 else under(x - 1) }\n",
        "function under using v(x: Int[0, 1000]): Int[0, 1000] pure decreases(x) { if x < 1 then 0 else countdown(x - 1) }\n",
        "predicate HasEven using v (x: Int[0, 1000]): Boolean { x mod 2 = 0 }\n",
    );
    let twin = Twin::with_bounded_other_precondition_condition("HasEven(countdown(other))")
        .with_model_profile_declaration(REFUSING_DECLARATIONS);
    let (package, clause) = twin.emitted_package("OtherBelowLimit");
    let refusal = negotiate_package(&package, &clause);
    assert!(
        matches!(
            &refusal,
            Err(UnsupportedObligation::V2ClauseFunctionNotSupported {
                function_name,
                reason: filament_contract_codegen::V2ClauseFunctionRefusalReason::Recursive,
                ..
            }) if function_name == "under"
        ),
        "{refusal:?}"
    );
}

#[test]
#[trace("FR-015-AC-190", "TC-025")]
fn tc_1456_function_call_refuses_unsupported_operator_in_checked_body() {
    const MODULO_BODY: &str = concat!(
        "language \"ix:native\" edition \"1-draft\";\n",
        "profile v = \"filament.value.complete/v1\";\n",
        "predicate HasEven using v (x: Int[0, 1000]): Boolean { x mod 2 = 0 }\n",
    );
    let twin = Twin::with_bounded_other_precondition_condition("lib::HasEven(other)");
    let (package, clause) = imported_package_from_libraries(
        &twin,
        "OtherBelowLimit",
        "import \"test/function-library\" as lib;",
        &[(
            "test/function-library",
            "function-library.native",
            MODULO_BODY,
        )],
    );
    let refusal = match negotiate_package(&package, &clause) {
        Err(refusal) => refusal,
        Ok(_) => panic!("unsupported imported callee operator was emitted"),
    };
    assert!(
        matches!(
            &refusal,
            UnsupportedObligation::V2ClauseOperatorNotSupported {
                operation_identity,
                operator_node_id: Some(operator_node_id),
                ..
            } if operation_identity == "filament.op.integer.mod"
                && operator_node_id.package.as_ref() == "test/function-library"
        ),
        "{refusal:?}"
    );
}

#[trace("FR-015-AC-190", "TC-025")]
#[test]
fn tc_1456_precondition_function_call_preserves_declaration_identity_and_argument_order() {
    let twin = Twin::with_bounded_other_precondition_condition("before_pair(other, 1)")
        .with_model_profile_declaration(ORDERED_FUNCTION);
    let (package, clause) = twin.emitted_package("OtherBelowLimit");
    let harness = negotiate_package(&package, &clause).expect("the precondition call lowers");
    let source = &harness.rust.contents;
    assert_eq!(source.matches("fn __fsl_function_before_pair_").count(), 1);
    assert!(
        source.contains("i128 :: from (other) , 1_i128"),
        "the checked call retains its ordered actuals: {source}"
    );
    assert!(
        source.contains("i128::from(__fsl_arg_0) < i128::from(__fsl_arg_1)"),
        "{source}"
    );
}

#[test]
#[trace("FR-015-AC-190", "TC-025")]
fn tc_1456_precondition_predicate_call_emits_its_own_checked_helper() {
    let twin = Twin::with_bounded_other_precondition_condition("UnderOne(other)")
        .with_model_profile_declaration(UNDER_ONE_PREDICATE);
    let (package, clause) = twin.emitted_package("OtherBelowLimit");
    let harness = negotiate_package(&package, &clause).expect("the precondition predicate lowers");
    let source = &harness.rust.contents;
    assert_eq!(source.matches("fn __fsl_function_UnderOne_").count(), 1);
    assert!(source.contains("__fsl_arg_0) < 1_i128"), "{source}");
}

#[test]
#[trace("FR-015-AC-190", "TC-025")]
fn tc_1456_result_function_call_declares_and_lowers_its_amount_argument() {
    let harness = function_call_harness("UnderOne(amount)", UNDER_ONE_PREDICATE);
    let source = &harness.rust.contents;
    assert!(source.contains("parameter_amount_current"), "{source}");
    assert_eq!(
        source.matches("fn __fsl_function_UnderOne_").count(),
        1,
        "{source}"
    );
    assert!(
        source.contains("__fsl_function_UnderOne_0 (i128 :: from (parameter_amount_current))"),
        "the checked helper receives the declared amount parameter: {source}"
    );
}

#[test]
#[trace("FR-015-AC-190", "TC-025")]
fn tc_1456_result_ordered_function_call_emits_its_helper_once() {
    let harness = function_call_harness("before_pair(amount, 1)", ORDERED_FUNCTION);
    let source = &harness.rust.contents;
    assert_eq!(
        source.matches("fn __fsl_function_before_pair_").count(),
        1,
        "{source}"
    );
    assert!(
        source.contains(
            "__fsl_function_before_pair_0 (i128 :: from (parameter_amount_current) , 1_i128)"
        ),
        "the result route retains ordered arguments and calls its emitted helper: {source}"
    );
}

#[test]
#[trace("FR-015-AC-190", "TC-025")]
fn tc_1456_selected_imported_predicate_lowers_under_its_lock_identity() {
    let harness = imported_predicate_harness("lib::UnderOne(other)");
    let source = &harness.rust.contents;
    assert!(source.contains("fn __fsl_function_"), "{source}");
    assert!(
        source.contains("i128::from(__fsl_arg_0) < 1_i128"),
        "{source}"
    );
    assert!(source.contains("parameter_other"), "{source}");
}

#[test]
#[trace("FR-015-AC-190", "TC-025")]
fn tc_1456_imported_integer_convert_uses_the_selected_package_types() {
    const LIBRARY: &str = concat!(
        "language \"ix:native\" edition \"1-draft\";\n",
        "profile v = \"filament.value.complete/v1\";\n",
        "predicate Converted using v (x: Int[0, 1000]): Boolean { convert<Integer>(x) >= 1 }\n",
    );
    let twin = Twin::with_bounded_other_precondition_condition("lib::Converted(other)");
    let (package, clause) = imported_package_from_libraries(
        &twin,
        "OtherBelowLimit",
        "import \"test/function-library\" as lib;",
        &[("test/function-library", "function-library.native", LIBRARY)],
    );
    let harness = negotiate_package(&package, &clause)
        .expect("the imported integer conversion uses its selected package's types");
    let source = &harness.rust.contents;
    assert!(source.contains("fn __fsl_function_"), "{source}");
    assert!(source.contains("__fsl_arg_0"), "{source}");
    assert!(source.contains(">= 1_i128"), "{source}");
}

#[test]
#[trace("FR-015-AC-190", "TC-025")]
fn tc_1456_imported_integer_narrow_checks_a_literal_in_its_selected_package() {
    const LIBRARY: &str = concat!(
        "language \"ix:native\" edition \"1-draft\";\n",
        "profile v = \"filament.value.complete/v1\";\n",
        "predicate Narrowed using v (x: Int[0, 1000]): Boolean { convert<Int[1,999]>(1) <= x }\n",
    );
    let twin = Twin::with_bounded_other_precondition_condition("lib::Narrowed(other)");
    let (package, clause) = imported_package_from_libraries(
        &twin,
        "OtherBelowLimit",
        "import \"test/function-library\" as lib;",
        &[("test/function-library", "function-library.native", LIBRARY)],
    );
    let harness = negotiate_package(&package, &clause)
        .expect("the imported literal narrowing uses its selected package's types");
    let source = &harness.rust.contents;
    assert!(source.contains("fn __fsl_function_"), "{source}");
    assert!(source.contains("__fsl_arg_0"), "{source}");
    assert!(source.contains("1_i128"), "{source}");
}

#[test]
#[trace("FR-015-AC-190", "TC-025")]
fn tc_1456_imported_decimal_formula_refuses_at_its_unsupported_comparison() {
    const LIBRARY: &str = concat!(
        "language \"ix:native\" edition \"1-draft\";\n",
        "profile v = \"filament.value.complete/v1\";\n",
        "predicate Decimalized using v (x: Int[0, 1000]): Boolean { ",
        "convert<Decimal[-1000,1000;0,3;nearest-even]>(x) >= ",
        "convert<Decimal[-1000,1000;0,3;nearest-even]>(x) }\n",
    );
    let twin = Twin::with_bounded_other_precondition_condition("lib::Decimalized(other)");
    let (package, clause) = imported_package_from_libraries(
        &twin,
        "OtherBelowLimit",
        "import \"test/function-library\" as lib;",
        &[("test/function-library", "function-library.native", LIBRARY)],
    );
    let result = negotiate_package(&package, &clause);
    assert!(
        matches!(
            &result,
            Err(UnsupportedObligation::V2ClauseOperatorNotSupported {
                operation_identity,
                operator_node_id: Some(node),
                ..
            }) if operation_identity == "filament.op.decimal.ge"
                && node.package.as_ref() == "test/function-library"
        ),
        "expected the imported Decimal comparison refusal, got {result:?}"
    );
}

#[test]
#[trace("FR-015-AC-190", "TC-025")]
fn tc_1456_same_named_predicates_in_two_libraries_keep_distinct_helpers() {
    const LEFT: &str = concat!(
        "language \"ix:native\" edition \"1-draft\";\n",
        "profile v = \"filament.value.complete/v1\";\n",
        "predicate UnderOne using v (x: Int[0, 1000]): Boolean { x < 1 }\n",
    );
    const RIGHT: &str = concat!(
        "language \"ix:native\" edition \"1-draft\";\n",
        "profile v = \"filament.value.complete/v1\";\n",
        "predicate UnderOne using v (x: Int[0, 1000]): Boolean { x > 999 }\n",
    );
    let twin = Twin::with_bounded_other_precondition_condition(
        "left::UnderOne(other) and right::UnderOne(other)",
    );
    let (package, clause) = imported_package_from_libraries(
        &twin,
        "OtherBelowLimit",
        "import \"test/function-left\" as left;\nimport \"test/function-right\" as right;",
        &[
            ("test/function-left", "left.native", LEFT),
            ("test/function-right", "right.native", RIGHT),
        ],
    );
    let harness = negotiate_package(&package, &clause).expect("both selected calls lower");
    let helpers = harness
        .rust
        .contents
        .lines()
        .filter(|line| line.starts_with("fn __fsl_function_"))
        .collect::<Vec<_>>();
    assert_eq!(helpers.len(), 2, "each package/node pair gets a helper");
    assert_ne!(
        helpers[0], helpers[1],
        "same names do not alias across libraries"
    );
}

#[test]
#[trace("FR-015-AC-190", "TC-025")]
fn tc_1456_imported_library_can_call_its_own_selected_dependency() {
    let twin = Twin::with_bounded_other_precondition_condition("lib::ViaLeaf(other)");
    let (package, clause) = nested_imported_predicate_package(&twin, "OtherBelowLimit");
    let harness = negotiate_package(&package, &clause).expect("nested selected calls lower");
    let helpers = harness
        .rust
        .contents
        .lines()
        .filter(|line| line.starts_with("fn __fsl_function_"))
        .count();
    assert_eq!(
        helpers, 2,
        "both exact package/node identities emit helpers"
    );
}

#[test]
#[trace("FR-015-AC-190", "TC-025")]
#[ignore = "kani lane: Titan lane: run serially after the IR-1456 compile and review"]
fn tc_1456_imported_predicate_correct_case_verifies_through_kani() {
    let (scratch, harness) = imported_predicate_kani_harness("ir1456-import-healthy", "amount < 1");
    let run = run_installed(&scratch, &harness);
    assert_eq!(
        run.evidence.outcome,
        KaniRunOutcome::Verified,
        "the correct imported predicate has a Kani verdict; diagnostics: {:?}",
        run.evidence.diagnostics
    );
}

#[test]
#[trace("FR-015-AC-190", "TC-025")]
#[ignore = "kani lane: Titan lane: run serially after the IR-1456 compile and review"]
fn tc_1456_imported_predicate_wrong_case_is_falsified_through_kani() {
    let (scratch, harness) = imported_predicate_kani_harness("ir1456-import-mutant", "amount <= 1");
    let run = run_installed(&scratch, &harness);
    assert!(
        matches!(run.evidence.outcome, KaniRunOutcome::Falsified { .. }),
        "the wrong imported predicate is a Kani counterexample; outcome: {:?}; diagnostics: {:?}",
        run.evidence.outcome,
        run.evidence.diagnostics
    );
}

#[test]
#[trace("FR-015-AC-190", "TC-025")]
fn tc_1456_recursive_function_call_is_a_typed_name_refusal() {
    let twin = Twin::with_bounded_other_precondition_condition("countdown(3)")
        .with_model_profile_declaration(MUTUALLY_RECURSIVE_PREDICATES);
    let (package, clause) = twin.emitted_package("OtherBelowLimit");
    let refusal = negotiate_package(&package, &clause);
    assert!(
        matches!(
            &refusal,
            Err(UnsupportedObligation::V2ClauseFunctionNotSupported {
                function_name,
                reason: filament_contract_codegen::V2ClauseFunctionRefusalReason::Recursive,
                ..
            }) if function_name == "under"
        ),
        "{refusal:?}"
    );
}

#[test]
#[trace("FR-015-AC-190", "TC-025")]
fn tc_1456_nonrecursive_wrapper_can_call_bounded_recursive_function() {
    const DECLARATIONS: &str = concat!(
        "function countdown using v(x: Int[0, 3]): Boolean pure decreases(x) { if x < 1 then true else countdown(x - 1) }\n",
        "function wrapper using v(x: Int[0, 3]): Boolean pure { countdown(x) }\n",
    );
    let twin = Twin::with_bounded_other_precondition_condition("wrapper(3)")
        .with_model_profile_declaration(DECLARATIONS);
    let (package, clause) = twin.emitted_package("OtherBelowLimit");
    let harness = negotiate_package(&package, &clause)
        .expect("a nonrecursive wrapper may select a bounded recursive callee");
    assert_eq!(
        harness.identity.unwind,
        filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4)
    );
    assert!(harness.rust.contents.contains("fn __fsl_function_wrapper_"));
    assert!(harness
        .rust
        .contents
        .contains("fn __fsl_function_countdown_"));
}

#[test]
#[trace("FR-015-AC-190", "TC-025")]
fn tc_1456_imported_recursive_function_call_is_a_typed_name_refusal() {
    const LIBRARY: &str = concat!(
        "language \"ix:native\" edition \"1-draft\";\n",
        "profile v = \"filament.value.complete/v1\";\n",
        "function countdown using v(x: Int[0, 3]): Boolean pure decreases(x) { if x < 1 then true else countdown(x - 1) }\n",
    );
    let twin = Twin::with_bounded_other_precondition_condition("lib::countdown(3)");
    let (package, clause) = imported_package_from_libraries(
        &twin,
        "OtherBelowLimit",
        "import \"test/function-library\" as lib;",
        &[("test/function-library", "function-library.native", LIBRARY)],
    );
    assert!(matches!(
        negotiate_package(&package, &clause),
        Err(UnsupportedObligation::V2ClauseFunctionNotSupported {
            function_name,
            reason: filament_contract_codegen::V2ClauseFunctionRefusalReason::Recursive,
            ..
        }) if function_name == "countdown"
    ));
}

#[test]
#[trace("FR-015-AC-190", "TC-025")]
fn tc_1456_bounded_recursive_function_derives_unwind_and_emits_descent_check() {
    let harness = recursive_function_harness();
    assert_eq!(
        harness.identity.unwind,
        filament_contract_codegen::kani::abi::KaniUnwind::Explicit(4)
    );
    assert!(harness
        .rust
        .contents
        .contains("decreases on every recursive edge"));
    assert!(harness
        .rust
        .contents
        .contains("__fsl_recursive_arg_0 < __fsl_arg_0"));
}

#[test]
#[trace("FR-015-AC-190", "TC-025")]
#[ignore = "kani lane: Titan lane: run serially with the IR-1456 proof envelope"]
fn tc_1456_bounded_recursive_function_verifies_through_kani() {
    let harness = recursive_function_harness();
    let scratch = ScratchCrate::new_native("ir1456-recursive-healthy", &harness.rust.contents);
    let run = run_installed(&scratch, &harness);
    assert_eq!(
        run.evidence.outcome,
        KaniRunOutcome::Verified,
        "bounded recursion has a Kani proof verdict; diagnostics: {:?}",
        run.evidence.diagnostics
    );
}

#[test]
#[trace("FR-015-AC-190", "TC-025")]
#[ignore = "kani lane: Titan lane: run serially with the IR-1456 proof envelope"]
fn tc_1456_too_small_recursive_unwind_fails_the_unwinding_assertion() {
    let under_unwound = recursive_function_harness_with_unwind(2);
    let scratch = ScratchCrate::new_native(
        "ir1456-recursive-under-unwound",
        &under_unwound.rust.contents,
    );
    let run = run_installed(&scratch, &under_unwound);
    assert_eq!(
        run.evidence.outcome,
        KaniRunOutcome::Inconclusive {
            reason: KaniInconclusiveReason::UnwindBoundExhausted
        },
        "a too-small recursive bound is inconclusive; diagnostics: {:?}",
        run.evidence.diagnostics
    );
}

#[test]
#[ignore = "kani lane: Titan lane: run serially with the IR-1456 proof envelope"]
fn tc_1456_function_call_correct_subject_verifies() {
    let (scratch, harness) = function_call_crate(
        "ir1456-fc-correct",
        "before_pair(amount, 1)",
        ORDERED_FUNCTION,
        "amount < 1",
    );
    let run = run_installed(&scratch, &harness);
    assert_eq!(
        run.evidence.outcome,
        KaniRunOutcome::Verified,
        "Kani must produce a verdict; diagnostics: {:?}",
        run.evidence.diagnostics
    );
}

#[test]
#[ignore = "kani lane: Titan lane: run serially with the IR-1456 proof envelope"]
fn tc_1456_predicate_call_wrong_subject_is_falsified_at_one() {
    let (scratch, harness) = function_call_crate(
        "ir1456-fc-wrong",
        "UnderOne(amount)",
        UNDER_ONE_PREDICATE,
        "amount <= 1",
    );
    let run = run_installed(&scratch, &harness);
    assert!(
        matches!(run.evidence.outcome, KaniRunOutcome::Falsified { .. }),
        "Kani must produce the expected falsified verdict; outcome: {:?}; diagnostics: {:?}",
        run.evidence.outcome,
        run.evidence.diagnostics
    );
    let values = assert_two_phase_falsified(
        &run,
        &harness,
        "the produced V2 result agrees with the machine-integer clause",
    );
    assert_eq!(values, vec![1]);
}

fn assert_verified(label: &str, condition: &str, subject_body: &str) {
    let (scratch, harness) = kani_crate(label, condition, subject_body);
    let run = run_installed(&scratch, &harness);
    assert_eq!(run.evidence.outcome, KaniRunOutcome::Verified);
    assert!(
        run.evidence.proof_phase.is_none(),
        "a verified proof makes one launch"
    );
    assert!(
        run.evidence
            .checks
            .iter()
            .any(|check| format!("{:?}", check.status) == "Satisfied"),
        "the final cover is satisfied"
    );
}

fn assert_falsified_at(label: &str, condition: &str, subject_body: &str, input: i64) {
    let (scratch, harness) = kani_crate(label, condition, subject_body);
    let run = run_installed(&scratch, &harness);
    let values = assert_two_phase_falsified(&run, &harness, RESULT_CHECK);
    assert_eq!(values, vec![input]);
}

fn assert_verified_renamed_let(
    label: &str,
    condition: &str,
    replacement: &str,
    subject_body: &str,
) {
    let harness = renamed_let_harness(condition, replacement);
    let scratch = kani_crate_for_renamed_let_harness(label, &harness, subject_body);
    let run = run_installed(&scratch, &harness);
    assert_eq!(run.evidence.outcome, KaniRunOutcome::Verified);
    assert!(run.evidence.proof_phase.is_none());
    assert!(run
        .evidence
        .checks
        .iter()
        .any(|check| format!("{:?}", check.status) == "Satisfied"));
}

fn assert_falsified_renamed_let_at(
    label: &str,
    condition: &str,
    replacement: &str,
    subject_body: &str,
    input: i64,
) {
    let harness = renamed_let_harness(condition, replacement);
    let scratch = kani_crate_for_renamed_let_harness(label, &harness, subject_body);
    let run = run_installed(&scratch, &harness);
    let values = assert_two_phase_falsified(
        &run,
        &harness,
        "the produced V2 result agrees with the machine-integer clause",
    );
    assert_eq!(values, vec![input]);
}

#[trace("FR-015-AC-182", "TC-025")]
#[test]
fn tc_025_integer_conversions_generate_linkable_clause_harnesses() {
    for (source, identity) in [
        (INTEGER_CONVERT, "filament.op.numeric.convert"),
        (INTEGER_NARROW, "filament.op.numeric.narrow"),
    ] {
        let twin = Twin::with_bounded_amount_implication_condition(source);
        let (package, _) = twin.emitted_package("BalanceNeverDrops");
        assert!(package.resolved_graph().nodes.iter().any(|node| matches!(
            package.term(&node.node_id),
            Some(CheckedTerm::Application { operation, .. }) if operation.identity() == Some(identity)
        )));
        let harness = super::kani_obligations_v2_option::linked_harness(&twin, "check_case");
        assert!(harness
            .rust
            .contents
            .contains("check_case(&mut linked_state"));
    }
}

#[trace("FR-015-AC-182", "TC-025")]
#[test]
fn tc_025_integer_narrow_oracle_checks_the_two_endpoints_and_adjacent_values() {
    let twin = Twin::with_bounded_amount_implication_condition(INTEGER_NARROW);
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    let mut context = crate::generation_context::generation_context!();
    let oracle = filament_contract_codegen::generate_v2_clause_native_oracle(
        &package,
        &clause,
        context.bounds(),
        context.storage(),
    )
    .expect("the native clause oracle is generated");
    let stop = oracle
        .source
        .find("return Err(ClauseStop::IntegerOutOfDomain);")
        .expect("the conversion has its own range stop");
    let signature = oracle.source[..stop]
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix("fn value_"))
        .expect("the checked conversion step");
    let (step, _) = signature.split_once('(').expect("the step has inputs");
    // Call the narrowing step directly to test the boundary independently of the
    // authored guard that proves the source expression is in range.
    let calls = [0, 1, 999, 1000].map(|amount| {
        let mut arguments = oracle
            .descriptor
            .inputs
            .iter()
            .map(|input| {
                if input.boolean {
                    "true".to_owned()
                } else {
                    let value = if input.declared_name == "amount" {
                        amount
                    } else {
                        0
                    };
                    format!("&nx::NativeInteger::new({value}_i128)")
                }
            })
            .collect::<Vec<_>>();
        arguments.push("&bounds".to_owned());
        arguments.push("&storage".to_owned());
        format!("value_{step}({})", arguments.join(", "))
    });
    let call = format!("[{}]", calls.join(", "));
    assert_eq!(
        super::kani_obligations_v2_option::direct_oracle_result(
            "ir1452-narrow-edges",
            &oracle.source,
            &call,
        ),
        "[Err(IntegerOutOfDomain), Ok(NativeInteger(1)), Ok(NativeInteger(999)), Err(IntegerOutOfDomain)]"
    );
}

#[trace("FR-015-AC-183", "TC-025")]
#[test]
fn tc_025_decimal_comparison_refusal_preserves_its_nested_conversion_identity() {
    let condition = "result = (convert<Decimal[-1000, 1000; 0, 3; nearest-even]>(amount) >= convert<Decimal[-1000, 1000; 0, 3; nearest-even]>(amount))";
    let twin = Twin::with_bounded_amount_implication_condition(condition);
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    assert!(package.resolved_graph().nodes.iter().any(|node| matches!(
        package.term(&node.node_id),
        Some(CheckedTerm::Application { operation, .. })
            if operation.identity() == Some("filament.op.numeric.convert")
    )));

    let refusal = negotiate_packages(&[(&package, &clause)]).remove(0);
    assert!(
        matches!(
            &refusal,
            Err(UnsupportedObligation::V2ClauseOperatorNotSupported {
                operation_identity,
                ..
            }) if operation_identity == "filament.op.decimal.ge"
        ),
        "the outer Decimal comparison refusal is reported and no clause harness is emitted: {refusal:?}"
    );
}

#[trace("FR-015-AC-183", "TC-025")]
#[test]
fn tc_025_decimal_rounding_let_refusal_preserves_its_nested_conversion_identity() {
    let condition = "result = ((let ignored = convert<Decimal[-1000, 1000; 0, 0; nearest-even]>(convert<Decimal[-1000, 1000; 0, 3; nearest-even]>(amount)) in true) and self.balance >= 0)";
    let twin = Twin::with_bounded_amount_implication_condition(condition);
    let (package, clause) = twin.emitted_package("BalanceNeverDrops");
    assert!(package.resolved_graph().nodes.iter().any(|node| matches!(
        package.term(&node.node_id),
        Some(CheckedTerm::Application { operation, .. })
            if operation.identity() == Some("filament.op.numeric.convert_rounding")
    )));

    let refusal = negotiate_packages(&[(&package, &clause)]).remove(0);
    assert!(
        matches!(
            &refusal,
            Err(UnsupportedObligation::V2ClauseControlNotSupported {
                operation_identity,
                reason: V2ClauseControlReason::LetValueNotNativeScalar,
                ..
            }) if operation_identity == "filament.op.control.let"
        ),
        "the outer let refusal is reported and no clause harness is emitted: {refusal:?}"
    );
}

fn run_integer_conversion(label: &str, source: &str, subject: &str, counterexample: Option<i64>) {
    let twin = Twin::with_bounded_amount_implication_condition(source);
    let harness = super::kani_obligations_v2_option::linked_harness(&twin, "check_case");
    let source = format!(
        r#"{}
extern crate self as filament_user_crate;
pub struct Account {{ pub balance: i64, pub audit: i64 }}
impl Account {{
    pub fn check_case(&mut self, amount: i64) -> bool {{ {subject} }}
}}
"#,
        harness.rust.contents
    );
    let scratch = ScratchCrate::new(label, &source, None);
    let run = run_installed(&scratch, &harness);
    if let Some(amount) = counterexample {
        assert_eq!(
            assert_two_phase_falsified(&run, &harness, RESULT_CHECK),
            vec![amount]
        );
    } else {
        assert_eq!(run.evidence.outcome, KaniRunOutcome::Verified);
        assert!(run.evidence.proof_phase.is_none());
        assert!(run
            .evidence
            .checks
            .iter()
            .any(|check| format!("{:?}", check.status) == "Satisfied"));
    }
}

#[trace("FR-015-AC-182", "TC-025")]
#[test]
#[ignore = "kani lane: one installed proof job at a time"]
fn tc_025_installed_integer_convert_healthy_subject_verifies() {
    run_integer_conversion(
        "ir1452-convert-healthy",
        INTEGER_CONVERT,
        "amount >= 1",
        None,
    );
}

#[trace("FR-015-AC-182", "TC-025")]
#[test]
#[ignore = "kani lane: one installed proof job at a time"]
fn tc_025_installed_integer_convert_mutant_is_falsified_at_zero() {
    run_integer_conversion(
        "ir1452-convert-mutant",
        INTEGER_CONVERT,
        "amount >= 0",
        Some(0),
    );
}

#[trace("FR-015-AC-182", "TC-025")]
#[test]
#[ignore = "kani lane: one installed proof job at a time"]
fn tc_025_installed_integer_narrow_healthy_subject_verifies() {
    run_integer_conversion(
        "ir1452-narrow-healthy",
        INTEGER_NARROW,
        "amount == 999",
        None,
    );
}

#[trace("FR-015-AC-182", "TC-025")]
#[test]
#[ignore = "kani lane: one installed proof job at a time"]
fn tc_025_installed_integer_narrow_mutant_is_falsified_at_upper_bound() {
    run_integer_conversion(
        "ir1452-narrow-mutant",
        INTEGER_NARROW,
        "let _ = amount; false",
        Some(999),
    );
}

#[trace("FR-015-AC-156", "FR-015-AC-152", "FR-017-AC-63", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_installed_let_healthy_subject_verifies() {
    assert_verified("ir1447-let-healthy", LET, LET_HEALTHY);
}

#[trace("FR-015-AC-156", "FR-015-AC-152", "FR-017-AC-63", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_installed_let_mutant_is_falsified_at_999() {
    assert_falsified_at("ir1447-let-mutant", LET, LET_MUTANT, 999);
}

#[trace("FR-015-AC-157", "FR-015-AC-153", "FR-017-AC-63", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_installed_if_healthy_subject_verifies() {
    assert_verified("ir1447-if-healthy", IF, IF_HEALTHY);
}

#[trace("FR-015-AC-157", "FR-015-AC-153", "FR-017-AC-63", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_installed_if_mutant_is_falsified_at_500() {
    assert_falsified_at("ir1447-if-mutant", IF, IF_MUTANT, 500);
}

#[trace("FR-015-AC-165", "FR-015-AC-164", "FR-017-AC-63", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_installed_nested_healthy_subject_verifies() {
    assert_verified("ir1447-nested-healthy", NESTED, IF_HEALTHY);
}

#[trace("FR-015-AC-165", "FR-015-AC-164", "FR-017-AC-63", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_installed_nested_mutant_is_falsified_at_500() {
    assert_falsified_at("ir1447-nested-mutant", NESTED, IF_MUTANT, 500);
}

#[trace("FR-015-AC-170", "FR-017-AC-63", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_installed_parameter_shadow_healthy_verifies() {
    assert_verified_renamed_let(
        // Keep the original long crate label as a regression control for Kani output names.
        "ir1546-parameter-shadow-healthy",
        "result = (let renamed = amount + 2 in renamed <= 1000)",
        "amount",
        "amount + 2 <= 1000",
    );
}

#[trace("FR-015-AC-170", "FR-017-AC-63", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_installed_parameter_shadow_mutant_is_falsified_at_999() {
    assert_falsified_renamed_let_at(
        "ir1546-p-m",
        "result = (let renamed = amount + 2 in renamed <= 1000)",
        "amount",
        "amount <= 1000",
        999,
    );
}

#[trace("FR-015-AC-173", "FR-017-AC-63", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_installed_nested_shadow_healthy_verifies() {
    assert_verified_renamed_let(
        "ir1546-n-h",
        "result = (let outer = amount + 1 in (let renamed = outer + 1 in renamed <= 1000))",
        "outer",
        "amount + 2 <= 1000",
    );
}

#[trace("FR-015-AC-173", "FR-017-AC-63", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_installed_nested_shadow_mutant_is_falsified_at_999() {
    assert_falsified_renamed_let_at(
        "ir1546-n-m",
        "result = (let outer = amount + 1 in (let renamed = outer + 1 in renamed <= 1000))",
        "outer",
        "amount + 1 <= 1000",
        999,
    );
}

// ---- lazy branches and strict initializers (FR-015-AC-168, AC-169, AC-172) -----------------

const LAZY: &str = "result = ((if amount < 1000 then amount else amount + 1000) >= 0)";
const LAZY_SUBJECT: &str = "(if amount < 1000 { amount } else { amount + 1000 }) >= 0";
const SELECTED: &str = "result = ((if amount < 1000 then amount else amount + 1) >= 0)";
const SELECTED_SUBJECT: &str = "(if amount < 1000 { amount } else { amount + 1 }) >= 0";
const UNREAD: &str = "result = (let y = amount + 1 in amount >= 0)";
const UNREAD_SUBJECT: &str = "amount >= 0";
const POSTCONDITION_CHECK: &str = "the V2 postcondition holds for the produced result";

/// The generated source with the one `if` step evaluating both branches before it selects.
fn eager_branches(source: &str) -> String {
    let start = source
        .find("    if value_")
        .expect("the generated `if` step");
    let end = start
        + source[start..]
            .find("\n}\n")
            .expect("the end of the `if` step");
    let step = &source[start..end];
    let [condition, then, other] = step
        .split(['\n'])
        .map(str::trim)
        .filter(|line| line.starts_with("if value_") || line.starts_with("value_"))
        .collect::<Vec<_>>()[..]
    else {
        panic!("the `if` step has a condition and two branches: {step}");
    };
    let condition = condition.trim_start_matches("if ").trim_end_matches(" {");
    let eager = format!(
        "    let selected = {condition};\n    let then_value = {then}?;\n    let other_value = {other}?;\n    if selected {{ Ok(then_value) }} else {{ Ok(other_value) }}"
    );
    format!("{}{eager}{}", &source[..start], &source[end..])
}

/// The generated source with the unread `let` initializer replaced by a constant.
fn skip_initializer(source: &str) -> String {
    let start = source
        .find("    let bound_0 = value_")
        .expect("the generated `let` step");
    let end = start + source[start..].find('\n').unwrap();
    format!(
        "{}    let bound_0 = nx::NativeInteger::new(0_i128);{}",
        &source[..start],
        &source[end..]
    )
}

/// The generated source with an out-of-domain refusal of the whole oracle mapped to a completed `false`.
fn refusal_as_false(source: &str) -> String {
    let call = "    value_";
    let at = source.rfind("pub fn oracle_clause(").unwrap();
    let start = at + source[at..].find(call).unwrap();
    let end = start + source[start..].find('\n').unwrap();
    let inner = &source[start..end];
    format!(
        "{}    match {} {{ Err(ClauseStop::IntegerOutOfDomain) => Ok(false), other => other }}{}",
        &source[..start],
        inner.trim(),
        &source[end..]
    )
}

fn kani_crate_from(label: &str, rust: &str, subject_body: &str) -> ScratchCrate {
    ScratchCrate::new(
        label,
        &format!("{rust}{}", subject_module(subject_body)),
        None,
    )
}

fn stop_of_oracle_at(label: &str, rust: &str, amount: i64) -> String {
    let test = format!(
        "\n#[cfg(test)]\nmod stop_probe {{\n    use super::*;\n    #[test]\n    fn stop_at() {{\n        let bounds = filament_exact::Bounds::new(filament_exact::ValueLimits {{ integer_bits: 1000, decimal_digits: 1000, scale_expansion: 1000, text_input_bytes: 1000, text_scalars: 1000, normalized_scalars: 1000, unit_edges: 1000, value_occurrences: 1000 }}, filament_exact::Cancel::new());\n        let storage = filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20);\n        let outcome = oracle_clause(&nx::NativeInteger::new({amount}_i128), true, &bounds, &storage);\n        println!(\"STOP {{outcome:?}}\");\n    }}\n}}\n"
    );
    let scratch = ScratchCrate::new(label, &format!("{rust}{test}"), None);
    let (success, output) = scratch.host_test("stop_probe::stop_at");
    assert!(success, "{output}");
    output
        .lines()
        .find_map(|line| line.split_once("STOP ").map(|(_, rest)| rest.trim()))
        .unwrap_or_else(|| panic!("no stop line: {output}"))
        .to_owned()
}

#[trace("FR-015-AC-168", "TC-025")]
#[test]
fn tc_025_the_oracle_evaluates_only_the_selected_branch() {
    let source = constructed_native_source(LAZY, 999);
    // At amount 0 the else branch `amount + 1000` is never selected: the oracle returns `Ok(true)`.
    assert_eq!(
        stop_of_oracle_at("ir1447-lazy-host", &source, 0),
        "Ok(true)"
    );
    // The eager mutant evaluates `amount + 1000` outside Int[0, 999] on every draw.
    let eager = eager_branches(&source);
    assert_eq!(
        stop_of_oracle_at("ir1447-eager-host", &eager, 0),
        "Err(IntegerOutOfDomain)"
    );
}

#[trace("FR-015-AC-169", "TC-025")]
#[test]
fn tc_025_a_selected_refusing_branch_stops_the_oracle_and_is_not_assumed_away() {
    let source = constructed_native_source(SELECTED, 1000);
    assert_eq!(
        stop_of_oracle_at("ir1447-selected-host", &source, 1000),
        "Err(IntegerOutOfDomain)"
    );
    // The `false`-mapping mutant is told apart only by this recorded stop.
    assert_eq!(
        stop_of_oracle_at(
            "ir1447-selected-false-host",
            &refusal_as_false(&source),
            1000
        ),
        "Ok(false)"
    );
}

#[trace("FR-015-AC-172", "TC-025")]
#[test]
fn tc_025_an_unread_let_initializer_is_still_evaluated_once() {
    let source = constructed_native_source(UNREAD, 1000);
    assert_eq!(
        stop_of_oracle_at("ir1447-unread-host", &source, 1000),
        "Err(IntegerOutOfDomain)"
    );
    assert_eq!(
        stop_of_oracle_at("ir1447-unread-skip-host", &skip_initializer(&source), 1000),
        "Ok(true)"
    );
}

#[trace("FR-015-AC-168", "FR-017-AC-63", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_installed_lazy_branch_healthy_verifies() {
    let harness = constructed_harness(LAZY, 999);
    let scratch = kani_crate_from("ir1447-lazy-healthy", &harness.rust.contents, LAZY_SUBJECT);
    let run = run_installed(&scratch, &harness);
    assert_eq!(run.evidence.outcome, KaniRunOutcome::Verified);
    assert!(run
        .evidence
        .checks
        .iter()
        .any(|check| format!("{:?}", check.status) == "Satisfied"));
}

#[trace("FR-015-AC-169", "FR-017-AC-63", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_installed_selected_refusing_branch_is_falsified_at_1000() {
    let harness = constructed_harness(SELECTED, 1000);
    let scratch = kani_crate_from("ir1447-selected", &harness.rust.contents, SELECTED_SUBJECT);
    let run = run_installed(&scratch, &harness);
    assert_eq!(
        assert_two_phase_falsified(&run, &harness, POSTCONDITION_CHECK),
        vec![1000]
    );
}

#[trace("FR-015-AC-172", "FR-017-AC-63", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_installed_unread_initializer_is_falsified_at_1000() {
    let harness = constructed_harness(UNREAD, 1000);
    let scratch = kani_crate_from("ir1447-unread", &harness.rust.contents, UNREAD_SUBJECT);
    let run = run_installed(&scratch, &harness);
    assert_eq!(
        assert_two_phase_falsified(&run, &harness, POSTCONDITION_CHECK),
        vec![1000]
    );
}

/// The eager evaluation FR-015-AC-168 describes, as a package: each branch value is bound by a
/// strict `let` before the selection, so the never-selected `amount + 1000` is evaluated on every
/// draw. The runner refuses a mutated generated source, so the mutant is the equivalent clause.
const EAGER: &str =
    "result = (let e = amount + 1000 in (if amount < 1000 then amount else e) >= 0)";
/// The unread-initializer skip FR-015-AC-172 describes, as a package: the same clause without the
/// unread `let`.
const SKIPPED: &str = "result = (amount >= 0)";

#[trace("FR-015-AC-168", "FR-017-AC-63", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_installed_eager_branch_equivalent_is_falsified_at_the_postcondition() {
    let harness = constructed_harness(EAGER, 999);
    let scratch = kani_crate_from("ir1447-eager", &harness.rust.contents, LAZY_SUBJECT);
    let run = run_installed(&scratch, &harness);
    let witness = assert_two_phase_falsified(&run, &harness, POSTCONDITION_CHECK);
    assert!(
        witness.iter().all(|amount| (0..=999).contains(amount)),
        "an in-domain input: {witness:?}"
    );
}

#[trace("FR-015-AC-172", "FR-017-AC-63", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_installed_clause_without_the_unread_initializer_verifies() {
    let harness = negotiate_twin(
        &Twin::with_bounded_amount_implication_condition(SKIPPED).with_amount_maximum(1000),
    )
    .expect("the clause lowers");
    let scratch = kani_crate_from("ir1447-skipped", &harness.rust.contents, UNREAD_SUBJECT);
    let run = run_installed(&scratch, &harness);
    assert_eq!(run.evidence.outcome, KaniRunOutcome::Verified);
}
