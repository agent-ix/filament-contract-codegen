// SPDX-License-Identifier: AGPL-3.0-or-later
//! Real division proof capture at the existing bounded solver adapter.

use super::*;
use fsl_analyze::provider::ScalarSmtInvocationEvidence;

pub(super) fn capture_division_proof(execution: &cg::smt::scalar::ScalarSmtExecution<'_, '_>) {
    let version = &execution
        .checked_version()
        .expect("checked cvc5 version")
        .versions()[0];
    assert_eq!((version.component(), version.release()), ("cvc5", "1.4.2"));
    assert_eq!(execution.status(), fsl_replay::SolverStatus::Unsat);
    let run = execution.process().expect("the original scalar query ran");
    assert!(run.limits.memory_bytes.is_some());
    assert!(run.memory_enforcement_error.is_none());
    let proof = execution
        .proof()
        .expect("the actual UNSAT response contains an Alethe proof");
    assert!(!proof.is_empty());
    if let Some(directory) = std::env::var_os("FILAMENT_SMT_EVIDENCE_DIR") {
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).expect("external evidence directory");
        let query = execution.association().selection().fsl_query().bytes();
        for (suffix, bytes) in [
            ("query.smt2", query),
            ("stdout", execution.response_stdout().unwrap()),
            ("alethe", proof),
        ] {
            std::fs::write(directory.join(format!("division.{suffix}")), bytes)
                .expect("retain the existing solver's exact query and proof bytes");
        }
    }
}

#[trace("FR-058-AC-1", "FR-058-AC-7")]
#[test]
#[ignore = "requires FILAMENT_CVC5_BIN pointing to cvc5 1.4.2"]
fn real_cvc5_div14_captures_the_guarded_division_proof() {
    let (package, occurrence) =
        checked_division_source("ir-1707-division", "if b != 0 then a div b else 0");
    let target = selected_target(&package, "quotient", &occurrence);
    let item = scalar_provider_item(RequestIndex::new(0), &package, &occurrence, target);
    let primary = cg::smt::scalar::ScalarSmtSolverSelection {
        executable: real_cvc5_selection().executable,
        arguments: ["--lang=smt2", "--dump-proofs", "--proof-format-mode=alethe"]
            .into_iter()
            .map(OsString::from)
            .collect(),
    };
    let (_, _, _, record) = probe_scalar_settlement_with_solver(
        item,
        primary,
        None,
        cg::smt::ProcessLimits {
            input_bytes: NonZeroUsize::new(1 << 20).unwrap(),
            wall_clock: Duration::from_secs(30),
            output_bytes: NonZeroUsize::new(1 << 20).unwrap(),
            memory_bytes: None,
        },
        Cancel::new(),
        Arc::new(Mutex::new(Vec::new())),
    );
    assert!(matches!(
        record.terminal().map(|record| record.value()),
        Some(fsl_replay::TerminalValue::Proved {
            certification: fsl_replay::Certification::Uncertified,
            ..
        })
    ));
}
