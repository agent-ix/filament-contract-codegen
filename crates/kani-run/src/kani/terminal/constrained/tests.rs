// SPDX-License-Identifier: AGPL-3.0-or-later
//! Typed report conversion; real backend qualification lives in the integration lane.
use super::*;
use crate::kani::{
    abi::KaniSolver,
    classify::KaniInconclusiveReason,
    output::report::{KaniCheckLocation, KaniCheckResult},
    run::{execute::KaniExecutionEvidence, memory::MemoryObservation},
};
use ix_trace_rs::trace;
// The shared support is only partly used by these lib tests.
#[allow(dead_code)]
#[path = "../../../../../../tests/it/constrained_method/support.rs"]
mod support;
fn evidence(method: &ConstrainedMethodIdentity) -> ConstrainedBackendEvidence {
    let check = |id, class, line, status| KaniCheckResult {
        id,
        class,
        location: KaniCheckLocation {
            file: "src/lib.rs".into(),
            line: Some(line),
        },
        status,
    };
    ConstrainedBackendEvidence {
        method: method.clone(),
        safety_assertion_line: method.safety_assertion_line,
        ordinary_cover_line: method.ordinary_cover_line,
        boundary_cover_line: method.boundary_cover_line,
        backend: KaniExecutionEvidence {
            ceilings: method.ceilings,
            memory: MemoryObservation::default(),
            symbolic_arguments: vec![],
            value_clause: None,
            kind: None,
            harness_path: "constrained::search".into(),
            launcher_path: "unit-conversion".into(),
            arguments: vec![],
            unwind: method.unwind,
            solver: KaniSolver::Cadical,
            tool_versions: crate::kani::run::versions::KaniToolVersions::Unreported {
                reason: crate::kani::run::versions::KaniToolVersionsAbsence::ProbeFailed,
            },
            exit_code: Some(0),
            outcome: KaniRunOutcome::Verified,
            undefined_evaluation: None,
            success_checks: 1,
            checks: vec![
                check(
                    1,
                    KaniCheckClass::from("assertion".to_owned()),
                    method.safety_assertion_line,
                    KaniCheckStatus::Success,
                ),
                check(
                    2,
                    KaniCheckClass::Cover,
                    method.ordinary_cover_line,
                    KaniCheckStatus::Satisfied,
                ),
                check(
                    3,
                    KaniCheckClass::Cover,
                    method.boundary_cover_line.unwrap(),
                    KaniCheckStatus::Unsatisfiable,
                ),
            ],
            batch: None,
            diagnostics: None,
            failure_cause: None,
            proof_phase: None,
            shadow_size: None,
        },
    }
}
#[trace(
    "TC-062",
    "FR-048-AC-6",
    "FR-048-AC-7",
    "FR-048-AC-8",
    "FR-048-AC-12",
    "FR-048-AC-13",
    "FR-048-AC-14",
    "FR-015-AC-174"
)]
#[test]
fn conversion_preserves_original_causes_and_rejects_malformed_or_cross_method_evidence() {
    let f = support::fixture(
        &support::document(),
        "constrained-conversion",
        "self.n <= 3",
        &["self.n < 2"],
    );
    let initial = support::initial(0);
    let bindings = support::bindings(&f);
    let request = support::request(&f, &initial, &bindings);
    let method = support::emit_method(&request).unwrap();
    let rust = &method.rust().contents;
    assert!(rust.contains("crate::subject::Node {"));
    assert!(rust.contains("as i16") && rust.contains("as i32"));
    assert!(rust.contains("crate::subject::Node::nudge(&mut subject,parameter_0 as i8)"));
    assert!(rust.contains("i128::from(subject.n)"));
    let healthy = filament_codegen_core::core::fsl_replay::ClauseEvaluation::Completed(true);
    let observation = ConstrainedOwnerObservation {
        method: method.identity(),
        safety: Ok(&healthy),
        constraint: Some(Ok(&healthy)),
        playback: None,
    };
    let mut backend = evidence(method.identity());
    assert_eq!(
        classify_constrained_method(&backend, &observation)
            .unwrap()
            .status(),
        ConstrainedMethodStatus::BoundedSuccess
    );
    backend.backend.checks.reverse();
    assert_eq!(
        classify_constrained_method(&backend, &observation)
            .unwrap()
            .status(),
        ConstrainedMethodStatus::BoundedSuccess
    );
    for missing in 0..3 {
        let mut malformed = evidence(method.identity());
        malformed.backend.checks.remove(missing);
        let result = classify_constrained_method(&malformed, &observation).unwrap();
        assert_eq!(result.status(), ConstrainedMethodStatus::Inconclusive);
        assert_eq!(result.boundary(), Some(ConstraintBoundary::Unknown));
    }
    for reason in [
        KaniInconclusiveReason::TimedOut,
        KaniInconclusiveReason::UnwindBoundExhausted,
        KaniInconclusiveReason::MissingCoverSummary,
    ] {
        backend.backend.outcome = KaniRunOutcome::Inconclusive {
            reason: reason.clone(),
        };
        let result = classify_constrained_method(&backend, &observation).unwrap();
        assert_eq!(result.status(), ConstrainedMethodStatus::Inconclusive);
        assert_eq!(result.evidence().nonproof_reason(), Some(reason));
        assert_eq!(result.boundary(), Some(ConstraintBoundary::Unknown));
    }

    for source in [
        filament_contract_ir::kani::KaniCancellationSource::Requested,
        filament_contract_ir::kani::KaniCancellationSource::Deadline,
    ] {
        backend.backend.outcome = KaniRunOutcome::Cancelled { source };
        let result = classify_constrained_method(&backend, &observation).unwrap();
        assert_eq!(result.status(), ConstrainedMethodStatus::Inconclusive);
        assert_eq!(result.evidence().cancellation_source(), Some(source));
        assert_eq!(result.boundary(), Some(ConstraintBoundary::Unknown));
    }
    use crate::kani::output::{
        diagnostics::{KaniFailurePhase, KaniNoVerdictDiagnostics, KaniStreamExcerpt},
        report::KaniFailureCause,
    };
    backend.backend.outcome = KaniRunOutcome::Inconclusive {
        reason: KaniInconclusiveReason::FailedWithoutCounterexample,
    };
    backend.backend.failure_cause = Some(KaniFailureCause::OutOfMemory);
    backend.backend.diagnostics = Some(KaniNoVerdictDiagnostics {
        phase: KaniFailurePhase::Solver,
        stdout: KaniStreamExcerpt {
            text: "original bounded diagnostic".into(),
            omitted_bytes: 17,
        },
        stderr: KaniStreamExcerpt {
            text: "original stderr".into(),
            omitted_bytes: 0,
        },
    });
    let result = classify_constrained_method(&backend, &observation).unwrap();
    assert_eq!(
        result.evidence().failure_cause(),
        Some(&KaniFailureCause::OutOfMemory)
    );
    assert!(std::ptr::eq(
        result.evidence().diagnostics().unwrap(),
        backend.backend.diagnostics.as_ref().unwrap()
    ));
    assert_eq!(
        result
            .evidence()
            .diagnostics()
            .unwrap()
            .stdout
            .omitted_bytes,
        17
    );
    let mut zero = request.evaluator_limits;
    zero.work_units = 0;
    let incomplete = support::owner_evaluation(&f, "Safe", 0, false, 0, zero);
    assert!(matches!(
        incomplete,
        filament_codegen_core::core::fsl_replay::ClauseEvaluation::Incomplete(_)
    ));
    // FSL refuses a divisor it cannot prove nonzero when it compiles the source, so a zero
    // divisor is the owner's typed compile refusal and never a runtime `Undefined` evaluation.
    let compile = support::compile_refusal(
        &support::document(),
        "constrained-zero-divisor",
        "self.n <= 3",
        &["self.n mod self.aux = 0"],
    );
    assert!(
        matches!(
            &*compile,
            fsl_replay_base::outcome::call_site_refusal::CallSiteRefusal::Compile {
                code, message, ..
            }
                if *code == fsl_foundation::Code::UndefinedExpression
                    && message.contains("unproved-nonzero")
        ),
        "{compile:?}"
    );
    // The conversion rule for an `Undefined` evaluation is checked on a directly constructed
    // value, since no FSL-compiled clause here can produce one.
    let undefined = filament_codegen_core::core::fsl_replay::ClauseEvaluation::Undefined {
        reason: "division-by-zero",
    };
    let refusal = support::owner_evaluation(&f, "Missing", 0, false, 0, request.evaluator_limits);
    assert!(matches!(
        refusal,
        filament_codegen_core::core::fsl_replay::ClauseEvaluation::Refused(
            filament_codegen_core::core::fsl_replay::ClauseRefusal::MissingClause { .. }
        )
    ));
    backend.backend.outcome = KaniRunOutcome::Falsified {
        counterexample: "unit conversion report".into(),
    };
    for (original, status) in [
        (&undefined, ConstrainedMethodStatus::EvaluationViolation),
        (&refusal, ConstrainedMethodStatus::Refused),
        (&incomplete, ConstrainedMethodStatus::Incomplete),
    ] {
        let stopped = ConstrainedOwnerObservation {
            safety: Ok(&healthy),
            constraint: Some(Ok(original)),
            playback: Some("unit conversion report"),
            ..observation
        };
        let result = classify_constrained_method(&backend, &stopped).unwrap();
        assert_eq!(result.status(), status);
        assert!(
            matches!(result.owner().constraint,Some(Ok(retained)) if std::ptr::eq(retained,original))
        );
    }
    let fault = filament_eval::CallFailure::Fault(
        filament_semantic_value::catalog::InternalFault::new("owner-stage", "owner-invariant"),
    );
    let failed = ConstrainedOwnerObservation {
        safety: Err(&fault),
        playback: backend.playback(),
        ..observation
    };
    let result = classify_constrained_method(&backend, &failed).unwrap();
    assert_eq!(result.status(), ConstrainedMethodStatus::RuntimeInvariant);
    assert!(matches!(result.owner().safety, Err(original) if std::ptr::eq(original, &fault)));
    let code = result.fault_catalog_code().unwrap();
    assert_eq!(code.code(), "runtime_invariant");
    assert_eq!(code.cause(), "established-invariant-broken");

    for boundary_status in [KaniCheckStatus::Satisfied, KaniCheckStatus::Unsatisfiable] {
        let mut complete = evidence(method.identity());
        complete.backend.checks[2].status = boundary_status;
        let owner_fault = filament_codegen_core::core::fsl_replay::ClauseEvaluation::Refused(
            filament_codegen_core::core::fsl_replay::ClauseRefusal::Fault {
                stage: "original-stage",
                invariant: "original-invariant",
            },
        );
        for owner in [
            ConstrainedOwnerObservation {
                safety: Err(&fault),
                ..observation
            },
            ConstrainedOwnerObservation {
                constraint: Some(Err(&fault)),
                ..observation
            },
            ConstrainedOwnerObservation {
                constraint: Some(Ok(&owner_fault)),
                ..observation
            },
        ] {
            let result = classify_constrained_method(&complete, &owner).unwrap();
            assert_eq!(result.status(), ConstrainedMethodStatus::RuntimeInvariant);
            assert_eq!(result.boundary(), Some(ConstraintBoundary::Unknown));
        }
    }
    let mut changed_body = method.identity().clone();
    changed_body.oracle_contents[0].1[0] ^= 1;
    let changed_owner = ConstrainedOwnerObservation {
        method: &changed_body,
        playback: backend.playback(),
        ..observation
    };
    assert!(matches!(
        classify_constrained_method(&backend, &changed_owner),
        Err(ConstrainedBindingRefusal::Method)
    ));
    let mut other = method.identity().clone();
    other.maximum_steps += 1;
    let changed = ConstrainedOwnerObservation {
        method: &other,
        ..observation
    };
    assert!(matches!(
        classify_constrained_method(&backend, &changed),
        Err(ConstrainedBindingRefusal::Method)
    ));
    let changed = ConstrainedOwnerObservation {
        playback: Some("substituted"),
        ..observation
    };
    assert!(matches!(
        classify_constrained_method(&backend, &changed),
        Err(ConstrainedBindingRefusal::Playback)
    ));
}
