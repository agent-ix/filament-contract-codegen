//! Genuine FSL-emitted source/package routes with explicitly synthetic playback, not Kani evidence.

use std::{num::NonZeroU64, time::Duration};

use filament_contract_codegen::{
    replay_retained_frame, FrameReplay, ProofCeilings, RetainedFrameMember as Member,
    RetainedFrameReplayError as Error,
};
use filament_exact::{Cancel, CancelCause, Identifier, Origin, Role};
use filament_semantic_value::catalog::Category;
use fsl_package::{ModelIdentity, ObligationIdentity};
use fsl_replay::{
    prepare_frame_replay_selection, CallerLimits, CanonicalAssignment, ClaimedChange,
    DeclaredDomain, DisagreementCause, DomainKey, DomainKind, EnvelopeSource, EvaluatedValue,
    FiniteBound, FrameChange, FrameReplayAssociationReason, FrameReplayPreparationRefusal,
    FrameReplayResult, InputSettlement, Integer, OccurrenceKey, ProfileSelection, ProofBound,
    ReplayOverBinding, ReplayRequestRefusal, ReplayResult, ReplaySource, TracePosition, Witness,
    WitnessSettlement, WitnessValue,
};
use ix_trace_rs::trace;

use crate::kani_obligations_state_frame::{
    capture_recipe, frame_harness,
    native_twin::{self, Run, Twin},
    run_of,
};

const CHECK: &str = "operation `deposit` changed `audit`, which its frame does not modify";
type Mutation = fn(&mut FrameReplay);

fn pair(permitted: bool) -> FrameReplay {
    let harness = capture_recipe::forbidden_harness(ProofCeilings {
        memory_bytes: NonZeroU64::new(4 * 1024 * 1024 * 1024).unwrap(),
        wall_clock: Duration::from_secs(120),
    })
    .expect("the native emitted frame generates");
    let transcript = native_twin::playback_text(&harness.identity, CHECK, &[5, 0]);
    let build = if permitted {
        capture_recipe::permitted_pair
    } else {
        capture_recipe::forbidden_pair
    };
    let (pair, pre, post) = build(
        &harness.identity,
        &transcript,
        native_twin::frame_decode_limits(),
    )
    .expect("the original producer constructs the pair");
    assert_eq!(pre, (5, 0));
    assert_eq!(post, if permitted { (6, 0) } else { (6, 1) });
    pair
}

fn read(pair: FrameReplay, caller: &CallerLimits) -> Result<FrameReplayResult, Error> {
    replay_retained_frame(pair.wire, pair.packet, caller, &Cancel::new())
}

fn assert_violation(result: &FrameReplayResult, input: bool) {
    match result.result() {
        ReplayResult::Input(arm) if input => {
            assert_eq!(arm.settlement(), InputSettlement::ReproducedWithoutWitness);
            assert_eq!(arm.category(), Category::Violation);
            assert_eq!(arm.value(), Some(EvaluatedValue::Boolean(false)));
            assert!(arm.disagreement().is_none());
        }
        ReplayResult::Witness(arm) if !input => {
            assert_eq!(
                arm.settlement(),
                WitnessSettlement::ReproducedWithEvaluatedWitness
            );
            assert_eq!(arm.category(), Category::Violation);
            assert_eq!(arm.value(), Some(EvaluatedValue::Boolean(false)));
            assert!(arm.disagreement().is_none());
        }
        other => panic!("the native arm/settlement must be retained: {other:?}"),
    }
    assert!(matches!(result.found().map(|found| &found.change),
        Some(FrameChange::FieldWrite { object, field, .. })
        if object.as_str() == "account" && field.as_str() == "audit"));
}

#[test]
#[trace("FR-024-AC-80", "FR-024-AC-81", "FR-024-AC-84", "TC-035")]
fn retained_reader_returns_complete_native_witness_and_input_results() {
    for input in [false, true] {
        let mut pair = pair(false);
        let payload = pair.packet.family_payload.as_ref().unwrap().clone();
        let operation = pair
            .wire
            .replay_target
            .members
            .frame_operation
            .clone()
            .unwrap();
        if input {
            pair.wire.source = ReplaySource::Input(Vec::new());
            pair.packet.source = Some(EnvelopeSource::Input(Vec::new()));
        }
        let result = read(pair, &CallerLimits::default()).expect("native replay completes");
        assert_violation(&result, input);
        assert_eq!(result.source().authority(), "agent-ix");
        assert_eq!(result.source().identity(), "test:state-frame-twin");
        assert_eq!(result.package_name().as_str(), "test:state-frame-twin");
        assert_eq!(result.operation(), &operation);
        assert_eq!(result.anchor(), &payload.anchor);
        assert_eq!(result.frame(), &payload.frame);
        assert_eq!(result.occurrence(), &payload.occurrence);
        assert_eq!(result.invocation(), &payload.invocation);
        assert_eq!(result.pre().authority, "test");
        assert_eq!(result.pre().identity, "twin-pre");
        assert_eq!(result.post().authority, "test");
        assert_eq!(result.post().identity, "twin-post");
        assert_eq!(result.claimed(), &payload.change);
    }
}

#[test]
#[trace("FR-024-AC-84", "TC-035")]
fn retained_reader_keeps_different_claim_found_and_native_inconclusive_causes() {
    let mut differing = pair(false);
    let ClaimedChange::FieldWrite { field, .. } =
        &mut differing.packet.family_payload.as_mut().unwrap().change
    else {
        panic!("native fixture claims a field write")
    };
    *field = "balance".to_owned();
    let result = read(differing, &CallerLimits::default()).unwrap();
    assert_violation(&result, false);
    assert!(
        matches!(result.claimed(), ClaimedChange::FieldWrite { field, .. } if field == "balance")
    );

    let respected = read(pair(true), &CallerLimits::default()).unwrap();
    let ReplayResult::Witness(arm) = respected.result() else {
        panic!("original Witness arm")
    };
    assert_eq!(arm.settlement(), WitnessSettlement::Inconclusive);
    assert_eq!(arm.category(), Category::Success);
    assert_eq!(arm.value(), Some(EvaluatedValue::Boolean(true)));
    assert!(matches!(
        arm.disagreement(),
        Some(DisagreementCause::Verdicts { proved, replayed })
            if *proved == fsl_replay::ReplayResultVerdict::from_category(Category::Violation)
                && *replayed == fsl_replay::ReplayResultVerdict::from_category(Category::Success)
    ));
    assert!(arm.record().is_none());
    assert!(respected.found().is_none());

    let twin = Twin::new();
    let harness = frame_harness(&twin);
    let invocation = twin
        // With no unauthorized audit write, native checking reaches the declared delta.
        .invocation("account", (5, 0), (6, 0))
        .edited(0, |document| {
            document["created"] =
                serde_json::json!([{"population":"ix://test/bank/accounts","key":"account"}]);
        });
    let run = run_of(&harness, [5, 0]);
    let inconsistent = twin
        .try_frame_replay("deposit", &invocation, "account", "audit", &run)
        .unwrap();
    let result = read(inconsistent, &CallerLimits::default())
        .expect("delta disagreement is a native result");
    let ReplayResult::Witness(arm) = result.result() else {
        panic!("original Witness arm")
    };
    assert_eq!(arm.settlement(), WitnessSettlement::Inconclusive);
    assert!(matches!(
        arm.disagreement(),
        Some(DisagreementCause::NoValue { .. })
    ));
    assert!(arm.value().is_none());
    assert!(result.found().is_none());
}

#[test]
#[trace("FR-024-AC-80", "TC-035")]
fn retained_reader_cannot_launder_equal_wrong_full_identities_or_request_sentinels() {
    for member in 0..3 {
        let mut pair = pair(false);
        let original = &pair.wire.obligation_identity;
        let changed = ObligationIdentity::new(
            if member == 0 {
                pair.packet.family_payload.as_ref().unwrap().anchor.clone()
            } else {
                original.node().clone()
            },
            if member == 1 {
                Some(ModelIdentity::new("different/model"))
            } else {
                original.model().cloned()
            },
            original.ordinal() + u32::from(member == 2),
        );
        pair.wire.obligation_identity = changed.clone();
        pair.packet.obligation_identity = Some(changed);
        let error = read(pair, &CallerLimits::default()).unwrap_err();
        assert!(
            matches!(
                error.preparation_refusal(),
                Some(FrameReplayPreparationRefusal::Association {
                    reason: FrameReplayAssociationReason::Obligation,
                    ..
                })
            ),
            "equal wrong R/E cannot supply native authority: {error:?}"
        );
    }
    for sentinel in 0..4 {
        let mut pair = pair(false);
        match sentinel {
            0 => pair.wire.replay_target.arguments = true,
            1 => pair.wire.replay_target.occurrence_key = pair.packet.occurrence_key.clone(),
            2 => {
                pair.wire.replay_target.over = Some(ReplayOverBinding {
                    population: fsl_semantics::model::key::PopulationKey::decode(
                        "ix://test/bank/accounts".to_owned(),
                    ),
                    key: "account".to_owned(),
                })
            }
            _ => {
                pair.wire.replay_target.members.function = Some(
                    pair.wire
                        .replay_target
                        .members
                        .frame_operation
                        .as_ref()
                        .unwrap()
                        .object
                        .clone(),
                );
                pair.wire.replay_target.members.frame_operation = None;
            }
        }
        let error = read(pair, &CallerLimits::default()).unwrap_err();
        assert!(
            matches!(error, Error::Preparation(_)),
            "R-only target validation must precede E: {error:?}"
        );
    }
}

fn changed_occurrence(
    original: &OccurrenceKey,
    member: usize,
    wrong_node: &filament_exact::NodeKey,
) -> OccurrenceKey {
    OccurrenceKey::new(
        if member == 0 {
            wrong_node.clone()
        } else {
            original.node().clone()
        },
        Origin::new(
            if member == 1 {
                Role::new("declaration")
            } else {
                original.origin().role().clone()
            },
            original.origin().ordinal() + u64::from(member == 2),
        ),
    )
}

#[test]
#[trace("FR-024-AC-81", "TC-035")]
fn retained_reader_checks_every_envelope_identity_and_both_complete_occurrences() {
    let changes: &[(Member, Mutation)] = &[
        (Member::EnvelopeObligation, |pair| {
            let identity = pair.packet.obligation_identity.as_ref().unwrap();
            pair.packet.obligation_identity = Some(ObligationIdentity::new(
                identity.node().clone(),
                identity.model().cloned(),
                identity.ordinal() + 1,
            ));
        }),
        (Member::EnvelopeTarget, |pair| {
            pair.packet
                .replay_target
                .frame_operation
                .as_mut()
                .unwrap()
                .operation = Identifier::new("withdraw").unwrap()
        }),
        (Member::Clause, |pair| {
            pair.packet.clause_node =
                Some(pair.packet.family_payload.as_ref().unwrap().anchor.clone())
        }),
        (Member::Anchor, |pair| {
            let payload = pair.packet.family_payload.as_mut().unwrap();
            payload.anchor = payload.frame.clone();
        }),
        (Member::Frame, |pair| {
            let payload = pair.packet.family_payload.as_mut().unwrap();
            payload.frame = payload.anchor.clone();
        }),
        (Member::TracePosition, |pair| {
            pair.packet.trace_position = Some(Some(TracePosition::new(
                "unexpected-frame-position".to_owned(),
            )))
        }),
        (Member::Source, |pair| {
            pair.packet.source = Some(EnvelopeSource::Input(Vec::new()))
        }),
    ];
    for (expected, change) in changes {
        let mut pair = pair(false);
        change(&mut pair);
        let result = read(pair, &CallerLimits::default());
        assert!(
            matches!(&result, Err(Error::Collision(found)) if found == expected),
            "{expected:?}: {result:?}"
        );
    }
    let mut invalid_source = pair(false);
    invalid_source.packet.source = Some(EnvelopeSource::ModelTrace);
    assert!(matches!(
        read(invalid_source, &CallerLimits::default()),
        Err(Error::Envelope(fsl_replay::WitnessRefusal::MissingMember(
            "model_subject_source"
        )))
    ));
    for payload in [false, true] {
        for member in 0..3 {
            let mut pair = pair(false);
            let wrong_node = pair.packet.family_payload.as_ref().unwrap().anchor.clone();
            let occurrence = if payload {
                &mut pair.packet.family_payload.as_mut().unwrap().occurrence
            } else {
                pair.packet.occurrence_key.as_mut().unwrap()
            };
            *occurrence = changed_occurrence(occurrence, member, &wrong_node);
            let expected = if payload {
                Member::PayloadOccurrence
            } else {
                Member::EnvelopeOccurrence
            };
            assert!(
                matches!(read(pair, &CallerLimits::default()), Err(Error::Collision(found)) if found == expected)
            );
        }
    }
}

fn metadata_pair() -> FrameReplay {
    let mut pair = pair(false);
    pair.wire.profile_selections = vec![
        ProfileSelection::new("filament.profile.v1".to_owned(), "second".to_owned()),
        ProfileSelection::new("filament.profile.v1".to_owned(), "first".to_owned()),
    ];
    pair.packet.profile_selections = Some(pair.wire.profile_selections.clone());
    let payload = pair.packet.family_payload.as_ref().unwrap();
    pair.wire.declared_domains = [&payload.anchor, &payload.frame]
        .into_iter()
        .enumerate()
        .map(|(index, node)| {
            DeclaredDomain::new(
                ProofBound::new(
                    DomainKey::Node {
                        node: node.clone(),
                        path: vec![1],
                    },
                    Some(DomainKind::Integer),
                    FiniteBound::integer_range(
                        Integer::from(0_i64),
                        Integer::from(7_i64 + index as i64),
                    )
                    .unwrap(),
                )
                .unwrap(),
            )
        })
        .collect();
    pair.packet.declared_domains = Some(pair.wire.declared_domains.clone());
    let assignments = vec![
        CanonicalAssignment {
            parameter: payload.anchor.clone(),
            value: WitnessValue::Integer(7),
        },
        CanonicalAssignment {
            parameter: payload.frame.clone(),
            value: WitnessValue::Boolean(false),
        },
    ];
    pair.wire.source = ReplaySource::Input(assignments.clone());
    pair.packet.source = Some(EnvelopeSource::Input(assignments));
    pair
}

#[test]
#[trace("FR-024-AC-81", "TC-035")]
fn retained_reader_preserves_ordered_metadata_and_complete_witness_input_sources() {
    assert_violation(
        &read(metadata_pair(), &CallerLimits::default()).unwrap(),
        true,
    );
    let changes: &[(Member, Mutation)] = &[
        (Member::Profiles, |pair| {
            pair.packet.profile_selections.as_mut().unwrap().reverse()
        }),
        (Member::Domains, |pair| {
            pair.packet.declared_domains.as_mut().unwrap().reverse()
        }),
        (Member::Backend, |pair| {
            pair.packet.backend = Some("different-backend".to_owned())
        }),
        (Member::Source, |pair| {
            let Some(EnvelopeSource::Input(rows)) = &mut pair.packet.source else {
                unreachable!()
            };
            rows.reverse();
        }),
        (Member::Source, |pair| {
            let Some(EnvelopeSource::Input(rows)) = &mut pair.packet.source else {
                unreachable!()
            };
            rows[0].value = WitnessValue::Integer(8);
        }),
    ];
    for (expected, change) in changes {
        let mut pair = metadata_pair();
        change(&mut pair);
        assert!(
            matches!(read(pair, &CallerLimits::default()), Err(Error::Collision(found)) if found == *expected)
        );
    }
    let mut pair = pair(false);
    pair.packet.source = Some(EnvelopeSource::Witness(
        Witness::parse("<<<assertion|different::harness|check|value=8>>>".to_owned()).unwrap(),
    ));
    assert!(matches!(
        read(pair, &CallerLimits::default()),
        Err(Error::Collision(Member::Source))
    ));
}

#[test]
#[trace("FR-024-AC-82", "TC-035")]
fn retained_reader_uses_original_native_document_identity_refusals_and_lazy_models() {
    let mut permuted = pair(false);
    let package = permuted.wire.package.bytes().to_vec();
    permuted.wire.documents.reverse();
    permuted.wire.byte_provision.reverse();
    assert_eq!(permuted.wire.package.bytes(), package);
    assert_violation(&read(permuted, &CallerLimits::default()).unwrap(), false);
    let mut lazy = pair(false);
    let model = lazy
        .wire
        .documents
        .iter()
        .find(|bytes| fsl_semantics::model::observation::document_format(bytes).is_none())
        .unwrap();
    let mut unselected: serde_json::Value = serde_json::from_slice(model).unwrap();
    unselected["package"]["identity"] = serde_json::json!("unselected/model");
    unselected["constructs"] = serde_json::json!("semantically malformed but unselected");
    lazy.wire
        .documents
        .push(serde_json::to_vec(&unselected).unwrap());
    assert_violation(&read(lazy, &CallerLimits::default()).unwrap(), false);
    for duplicate in 0..3 {
        let mut pair = pair(false);
        match duplicate {
            0 => pair
                .wire
                .byte_provision
                .push(pair.wire.byte_provision[0].clone()),
            1 => {
                let model = pair
                    .wire
                    .documents
                    .iter()
                    .find(|bytes| {
                        fsl_semantics::model::observation::document_format(bytes).is_none()
                    })
                    .unwrap()
                    .clone();
                pair.wire.documents.push(model);
            }
            _ => {
                let state = pair
                    .wire
                    .documents
                    .iter()
                    .find(|bytes| {
                        fsl_semantics::model::observation::document_reference(bytes).is_some()
                    })
                    .unwrap()
                    .clone();
                pair.wire.documents.push(state);
            }
        }
        let error = read(pair, &CallerLimits::default()).unwrap_err();
        assert!(error.preparation_refusal().is_some());
        match (duplicate, error.native_refusal()) {
            (1, Some(fsl_replay::ReplayRefusal::DomainPackages(refusal))) => {
                assert_eq!(refusal.code, fsl_foundation::Code::InvalidPackage)
            }
            (
                0 | 2,
                Some(fsl_replay::ReplayRefusal::Request(
                    ReplayRequestRefusal::IdentityContentConflict,
                )),
            ) => {}
            (_, original) => panic!("original identity refusal was lost: {original:?}"),
        }
    }
    let mut wrong_label = pair(false);
    let state = wrong_label
        .wire
        .documents
        .iter()
        .find(|bytes| fsl_semantics::model::observation::document_reference(bytes).is_some())
        .unwrap()
        .clone();
    let reference = fsl_semantics::model::observation::document_reference(&state).unwrap();
    wrong_label.wire.byte_provision.push((
        reference.authority,
        "different-outer-state-label".to_owned(),
        state,
    ));
    let error = read(wrong_label, &CallerLimits::default()).unwrap_err();
    assert!(matches!(
        error.native_refusal(),
        Some(fsl_replay::ReplayRefusal::Request(
            ReplayRequestRefusal::IdentityContentConflict
        ))
    ));
}

#[test]
#[trace("FR-024-AC-81", "FR-024-AC-83", "TC-035")]
fn retained_reader_checks_raw_budget_collision_before_replacement_and_denies_equal_overgrant() {
    let caller = CallerLimits::default();
    let granted = caller.accounting.0.work_units;
    let over = granted.checked_add(1).expect("finite caller work grant");
    let mut collision = pair(false);
    collision.wire.accounting_limits = caller.accounting.0;
    collision.packet.run_limits = Some(caller.accounting.0);
    collision.packet.run_limits.as_mut().unwrap().work_units -= 1;
    collision
        .wire
        .stage_limits
        .insert("accounting.work_units".to_owned(), over);
    assert!(matches!(
        read(collision, &caller),
        Err(Error::Collision(Member::Accounting))
    ));
    for replacement in [false, true] {
        let mut pair = pair(false);
        pair.wire.accounting_limits = caller.accounting.0;
        pair.packet.run_limits = Some(caller.accounting.0);
        if replacement {
            pair.wire
                .stage_limits
                .insert("accounting.work_units".to_owned(), over);
        } else {
            pair.wire.accounting_limits.work_units = over;
            pair.packet.run_limits.as_mut().unwrap().work_units = over;
        }
        assert!(
            matches!(read(pair, &caller), Err(Error::Budget { setting, requested, granted: actual })
            if setting == "accounting.work_units" && requested == over && actual == granted)
        );
    }
    let mut exact = pair(false);
    exact.wire.accounting_limits = caller.accounting.0;
    exact.packet.run_limits = Some(caller.accounting.0);
    exact
        .wire
        .stage_limits
        .insert("accounting.work_units".to_owned(), granted);
    assert_violation(&read(exact, &caller).unwrap(), false);
}

#[test]
#[trace("FR-024-AC-82", "TC-035")]
fn retained_reader_keeps_original_missing_state_and_malformed_model_failures() {
    let mut missing = pair(false);
    let invocation = missing
        .packet
        .family_payload
        .as_ref()
        .unwrap()
        .invocation
        .clone();
    missing
        .wire
        .byte_provision
        .retain(|(authority, identity, _)| {
            authority != &invocation.authority || identity != &invocation.identity
        });
    missing.wire.documents.retain(|bytes| {
        fsl_semantics::model::observation::document_reference(bytes).as_ref() != Some(&invocation)
    });
    let error = read(missing, &CallerLimits::default()).unwrap_err();
    assert!(
        matches!(&error, Error::Native(_)),
        "missing selected invocation retains native execution refusal: {error:?}"
    );
    assert!(error.native_refusal().is_some());

    let mut malformed = pair(false);
    let model = malformed
        .wire
        .documents
        .iter_mut()
        .find(|bytes| fsl_semantics::model::observation::document_format(bytes).is_none())
        .unwrap();
    *model = b"{}".to_vec();
    let error = read(malformed, &CallerLimits::default()).unwrap_err();
    assert!(
        matches!(error.native_refusal(), Some(fsl_replay::ReplayRefusal::DomainPackages(refusal))
        if refusal.code == fsl_foundation::Code::InvalidModelBinding)
    );
    assert!(error.preparation_refusal().is_some());
}

#[test]
#[trace("FR-024-AC-82", "FR-024-AC-83", "TC-035")]
fn retained_reader_forwards_exact_owner_byte_bound_and_original_cancel_causes() {
    let mut zero = CallerLimits::default();
    zero.replay.input_bytes = 0;
    let (original, measured) = original_reader_boundary_pair();
    let mut exact = CallerLimits::default();
    exact.replay.input_bytes = measured;
    assert_violation(&read(original, &exact).unwrap(), false);
    let (original, measured) = original_reader_boundary_pair();
    exact.replay.input_bytes = measured - 1;
    let error = read(original, &exact).unwrap_err();
    assert!(
        matches!(error.native_refusal(), Some(fsl_replay::ReplayRefusal::Request(ReplayRequestRefusal::BoundExceeded(found)))
        if found.bound == measured - 1 && found.actual == u128::from(measured))
    );
    let mut malformed = pair(false);
    malformed
        .wire
        .documents
        .push(b"{unread malformed document".to_vec());
    let error = read(malformed, &zero).unwrap_err();
    assert!(matches!(
        error.native_refusal(),
        Some(fsl_replay::ReplayRefusal::Request(
            ReplayRequestRefusal::BoundExceeded(_)
        ))
    ));
    for cause in [CancelCause::Requested, CancelCause::Deadline] {
        let pair = pair(false);
        let cancel = Cancel::new();
        cancel.cancel(cause);
        assert!(
            matches!(replay_retained_frame(pair.wire, pair.packet, &CallerLimits::default(), &cancel), Err(Error::Cancelled(found)) if found == cause)
        );
    }
}

#[test]
#[trace("FR-024-AC-83", "TC-035")]
fn retained_reader_checks_the_twin_pairs_omitted_observation_limit() {
    let pair = pair(false);
    let setting = fsl_foundation::Setting::ObservationInputBytes;
    assert!(!pair.wire.stage_limits.contains_key(setting.name()));
    let mut caller = CallerLimits::default();
    caller.observation.document_bytes = 0;
    assert!(
        matches!(read(pair, &caller), Err(Error::Budget { setting: name, requested, granted: 0 })
        if name == setting.name() && Some(requested) == setting.default_bound())
    );
}

fn original_reader_boundary_pair() -> (FrameReplay, u64) {
    let mut original = pair(false);
    let limit = original.wire.stage_limits["s1.input_bytes"];
    let measured = original_request_bytes(&original);
    let ReplaySource::Witness(witness) = &original.wire.source else {
        panic!("the original pair retains Witness source")
    };
    // The native Witness reader discards empty semicolon-delimited binding entries.
    // Grow only this raw lexical space; preserve every actual binding and original R grant.
    let mut transcript = witness.transcript().to_owned();
    transcript.insert_str(
        transcript.len() - 3,
        &";".repeat(usize::try_from(limit - measured).unwrap()),
    );
    let padded = Witness::parse(transcript).unwrap();
    assert_eq!(padded.harness_symbol(), witness.harness_symbol());
    assert_eq!(padded.check_text(), witness.check_text());
    assert_eq!(padded.concrete_values(), witness.concrete_values());
    original.wire.source = ReplaySource::Witness(padded.clone());
    original.packet.source = Some(EnvelopeSource::Witness(padded));
    assert_eq!(original_request_bytes(&original), limit);
    (original, limit)
}

fn original_request_bytes(pair: &FrameReplay) -> u64 {
    let mut zero = CallerLimits::default();
    zero.replay.input_bytes = 0;
    let error = prepare_frame_replay_selection(&pair.wire, &zero, &Cancel::new())
        .err()
        .expect("zero bytes refuses before source/document preparation");
    let FrameReplayPreparationRefusal::Native(refusal) = error else {
        panic!("the measurement refusal stays native")
    };
    let fsl_replay::ReplayRefusal::Request(ReplayRequestRefusal::BoundExceeded(bound)) = *refusal
    else {
        panic!("the original owner supplies the measured encoded size")
    };
    let measured = u64::try_from(bound.actual).unwrap();
    assert!(measured > 0);
    measured
}

#[test]
#[trace("FR-024-AC-80", "FR-024-AC-84", "TC-035")]
fn retained_reader_keeps_the_native_inherited_declaring_owner() {
    let twin = Twin::with_inherited_account();
    let harness = frame_harness(&twin);
    let run: Run = run_of(&harness, [5, 0]);
    let invocation = twin.invocation("account", (5, 0), (6, 1));
    let pair = twin
        .try_frame_replay_with_target_edit(
            ("ChildAccount", "deposit"),
            &invocation,
            "account",
            "audit",
            &run,
            (
                native_twin::frame_decode_limits(),
                native_twin::frame_decode_limits(),
            ),
            |_, _, _| {},
        )
        .unwrap();
    let declaring = pair
        .wire
        .replay_target
        .members
        .frame_operation
        .clone()
        .unwrap();
    assert_ne!(declaring.object.segments()[1].as_str(), "ChildAccount");
    let result = read(pair, &CallerLimits::default()).unwrap();
    assert_eq!(result.operation(), &declaring);
    assert_violation(&result, false);
}
