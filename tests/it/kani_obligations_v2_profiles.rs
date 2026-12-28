//! FR-015-AC-126 and FR-015-AC-129 (IR-948): the V2 pre/post/invariant profiles over the FSL-source
//! `test/bank` package, `Account.balance: Int[0, 100]` and `withdraw(amount: Int[0, 100])`.
//!
//! The default lane checks what generation yields for the profile package: a harness for the
//! precondition and the invariant, and the two refusals that keep the postcondition member
//! planned. The `kani` lane
//! (`#[ignore]`, run one at a time by `make kani`) runs the installed Kani through CG's runner at
//! unwind 8, the two-phase run of FR-017-AC-63, and replays each invariant counterexample through
//! FSL. The declared memory ceiling matches the enclosing ix-build process-tree cap.

use std::{fs, path::PathBuf, time::Instant};

use super::decode_v2_clause_falsification_with_test_owners as decode_v2_clause_falsification;
use filament_contract_codegen::{
    execute_kani_obligation, negotiate_kani_native_obligations, parse_assertion_playback,
    KaniCheckClass, KaniCheckStatus, KaniExecutionEvidence, KaniExecutionRequest, KaniInstallation,
    KaniObligationOutcome, KaniObligationRequest, KaniRunOutcome, KaniV2ClauseObligationHarness,
    ObligationDisposition, ObligationItem, ObligationKind, ProofCeilings, StateClauseHarness,
    StateClauseReplay, StateClauseReplayError, UnsupportedObligation, WitnessDecodeLimits,
};
use filament_contract_model::CheckedNodeId;
use filament_semantic_value::catalog::Category;
use fsl_replay::{ReplayResult, WitnessSettlement, WitnessValue};
use ix_trace_rs::trace;
use sha2::{Digest, Sha256};

use super::kani_obligations_state_frame::native_twin::Twin;
use super::kani_obligations_v2_clause_controls::{subject_module, ScratchCrate};

const UNWIND: u32 = 8;
const CAP_BYTES: u64 = 16_000_000_000;
const INVARIANT_COVER: &str = "the V2 invariant's admitted state domain is reachable";
const POSTCONDITION_COVER: &str =
    "the V2 postcondition is evaluated on an admitted state and parameters";
const PRECONDITION_COVER: &str = "the V2 precondition is satisfiable within admitted input bounds";

/// The ceilings of the installed runs: the 16 GB process-tree cap and 30 minutes.
const CEILINGS: ProofCeilings = ProofCeilings {
    memory_bytes: std::num::NonZeroU64::new(CAP_BYTES).unwrap(),
    wall_clock: std::time::Duration::from_secs(30 * 60),
};
const QUALIFICATION_CEILINGS: ProofCeilings = ProofCeilings {
    memory_bytes: CEILINGS.memory_bytes,
    wall_clock: std::time::Duration::from_secs(300),
};
const QUALIFICATION_WITNESS_LIMITS: WitnessDecodeLimits = WitnessDecodeLimits {
    bytes: 1 << 20,
    values: 64,
};
const PRECONDITION: &str = "amount <= self.balance";
const POSTCONDITION: &str =
    "self.balance <= pre(self.balance) - amount and self.balance >= pre(self.balance) - amount";
const EXACT_POSTCONDITION: &str = "self.balance = pre(self.balance) - amount";
const INVARIANT: &str = "self.balance >= 0";
const RELATIONAL_MUTANT: &str = "self.balance >= 1";
const BOOLEAN_MUTANT: &str = "(self.audit implies self.audit) and (self.audit and not self.audit)";

fn profile(balance: (i64, i64), precondition: &str, invariant: &str) -> Twin {
    Twin::with_withdraw_profile(balance, precondition, POSTCONDITION, invariant)
}

fn healthy() -> Twin {
    profile((0, 100), PRECONDITION, INVARIANT)
}

fn exact_debit_profile() -> Twin {
    Twin::with_withdraw_profile((0, 100), PRECONDITION, EXACT_POSTCONDITION, INVARIANT)
}

fn harness_of(twin: &Twin, clause: &str) -> KaniV2ClauseObligationHarness {
    harness_with_ceilings(twin, clause, CEILINGS)
}

fn harness_with_ceilings(
    twin: &Twin,
    clause: &str,
    ceilings: ProofCeilings,
) -> KaniV2ClauseObligationHarness {
    let (package, node) = twin.emitted_package(clause);
    let claims = crate::common::v2_claim::claims_for(&package, std::slice::from_ref(&node));
    let outcome = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings,
            items: &[ObligationItem::V2Clause {
                package: &package,
                clause: &node,
                claim: &claims[0],
                link: None,
                dependencies: None,
            }],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(UNWIND),
        },
    )
    .expect("the clause negotiates");
    let KaniObligationOutcome::Emitted {
        mut v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("{clause} emits a harness");
    };
    assert_eq!(v2_clause_harnesses.len(), 1);
    v2_clause_harnesses.remove(0)
}

fn withdraw_link(twin: &Twin) -> filament_contract_codegen::OwnedRuleFunctionLink {
    super::kani_obligations_state_frame::capture_recipe::bound_link::link_for(
        twin,
        "Debited",
        r#"
profile links = "filament.model.complete/v1";
abstraction Bindings using links {
    type Bank::Account to "subject::Account" { balance to "balance"BALANCE_VIEW; };
    population Bank::accounts to "accounts";
    operation Bank::Account::withdraw to "subject::Account::check" receiver "self" (amount to "amount"WITHDRAW_VIEW);
}
"#,
        std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/it/kani_profile_user_crate"
        )),
    )
}

/// A customer subject of `withdraw` that is both compiled into the test (`$name`) and handed to
/// Kani as source (`$text`): it receives the state field by `&mut` and then the operation
/// parameter. The native evaluation of a witness runs the very subject Kani falsified.
macro_rules! bank_subject {
    ($name:ident, $text:ident, |$balance:ident, $amount:ident| $($body:tt)*) => {
        fn $name($balance: &mut i64, $amount: i64) {
            $($body)*
        }
        const $text: &str = concat!(
            "\npub mod subject {\n    pub struct Account { pub balance: i64 }\n    impl Account { pub fn check(&mut self, ",
            stringify!($amount),
            ": i64) { let ",
            stringify!($balance),
            " = &mut self.balance; ",
            stringify!($($body)*),
            " } }\n}\n"
        );
    };
}

bank_subject!(healthy_withdraw, HEALTHY_WITHDRAW, |balance, amount| *balance -= amount;);
// Debits one less than asked once anything is asked: the produced balance stays in `[0, 100]`
// and the postcondition fails whenever `amount >= 1`.
bank_subject!(
    under_debiting_withdraw,
    UNDER_DEBITING_WITHDRAW,
    |balance, amount| *balance -= if amount > 0 { amount - 1 } else { 0 };
);
bank_subject!(unchanged_withdraw, UNCHANGED_WITHDRAW, |balance, amount| {
    let _ = (balance, amount);
});

/// The profile postcondition `Debited` read natively over the pre-state, the produced state and
/// the parameter: the conjunction `post <= pre - amount and post >= pre - amount`, which holds
/// exactly when the two sides are equal.
fn debited(pre: i64, post: i64, amount: i64) -> bool {
    post == pre - amount
}

/// The profile negotiated with `CanAfford` and `Debited` requested together; the postcondition
/// is the second item.
fn negotiate_postcondition(twin: &Twin) -> (KaniObligationOutcome, CheckedNodeId) {
    let (package, post) = twin.emitted_package("Debited");
    let (_, pre) = twin.emitted_package("CanAfford");
    let nodes = [pre, post.clone()];
    let claims = crate::common::v2_claim::claims_for(&package, &nodes);
    let link = withdraw_link(twin);
    let items = nodes
        .iter()
        .zip(&claims)
        .map(|(clause, claim)| ObligationItem::V2Clause {
            package: &package,
            clause,
            claim,
            link: (clause == &post).then(|| link.as_link()),
            dependencies: None,
        })
        .collect::<Vec<_>>();
    let outcome = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: CEILINGS,
            items: &items,
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(UNWIND),
        },
    )
    .expect("the clauses negotiate");
    (outcome, post)
}

/// The postcondition `Debited` requested with its same-anchor precondition `CanAfford`.
fn postcondition_harness(twin: &Twin) -> KaniV2ClauseObligationHarness {
    let (outcome, post) = negotiate_postcondition(twin);
    let KaniObligationOutcome::Emitted {
        mut v2_clause_harnesses,
        records,
        ..
    } = outcome
    else {
        panic!("the postcondition emits a harness");
    };
    let index = v2_clause_harnesses
        .iter()
        .position(|harness| harness.identity.clause == post)
        .unwrap_or_else(|| {
            panic!("the postcondition {post:?} has a harness; got {v2_clause_harnesses:#?}; records {records:#?}")
        });
    v2_clause_harnesses.remove(index)
}

/// FR-015-AC-43, FR-015-AC-39 and FR-038-AC-4: the harness uses generated machine expressions.
#[trace("FR-015-AC-43", "FR-015-AC-39", "FR-038-AC-4", "TC-025")]
#[test]
fn the_state_reading_postcondition_yields_a_harness_with_requires_and_a_mut_subject() {
    let twin = healthy();
    let harness = postcondition_harness(&twin);
    let identity = &harness.identity;
    assert_eq!(identity.kind, ObligationKind::Postcondition);
    assert_eq!(identity.requires.len(), 1);
    assert_eq!(
        identity.state_fields.len(),
        1,
        "one drawn pre-state for the field read bare and under pre()"
    );
    assert_eq!(identity.state_fields[0].field_name, "balance");
    assert_eq!(identity.arguments.len(), 1);
    let source = harness.rust.contents.as_str();
    assert!(
        !source.contains("filament_exact")
            && !source.contains("nx::")
            && !source.contains("oracle_clause"),
        "the machine-integer harness has no Exact call or embedded Exact oracle"
    );
    let position = |needle: &str| {
        source
            .find(needle)
            .unwrap_or_else(|| panic!("the harness holds `{needle}`:\n{source}"))
    };
    let draw = position("let pre_balance_current: i64 = kani::any();");
    let parameter = position("let parameter_amount_current: i64 = kani::any();");
    let requires = position(
        "kani::assume((i128::from(parameter_amount_current) <= i128::from(pre_balance_current)));",
    );
    let copy = position(
        "let mut linked_state = ::filament_user_crate::subject::Account { balance: pre_balance_current };",
    );
    let call = position(
        "::filament_user_crate::subject::Account::check(&mut linked_state, parameter_amount_current);",
    );
    let domain = position("the produced V2 state field lies in its admitted domain");
    let expected = position("let expected = ");
    let holds = position("the V2 postcondition holds for the produced state");
    assert!(draw < parameter && parameter < requires && requires < copy);
    assert!(copy < call && call < domain && domain < expected && expected < holds);
    // The independent expectation reads the produced value for bare reads and the copy for pre().
    let expectation = &source[expected
        ..source[expected..]
            .find(';')
            .map(|end| expected + end)
            .unwrap()];
    assert!(
        expectation.contains("post_balance_current") && expectation.contains("pre_balance_current"),
        "{expectation}"
    );
    assert!(
        source.contains("i128::from(parameter_amount_current) <= i128::from(pre_balance_current)")
    );
    assert!(!source.contains("mod requires_0 {"));
}

#[test]
fn a_state_postcondition_keeps_helpers_for_a_same_package_predicate_call() {
    const UNDER_ONE_PREDICATE: &str =
        "predicate UnderOne using v (x: Int[0, 100]): Boolean { x < 1 }\n";
    let twin = Twin::with_withdraw_profile(
        (0, 1000),
        "amount >= 0",
        "self.balance >= pre(self.balance) and UnderOne(amount)",
        INVARIANT,
    )
    .with_model_profile_declaration(UNDER_ONE_PREDICATE);
    let harness = postcondition_harness(&twin);
    let source = &harness.rust.contents;

    assert_eq!(harness.identity.requires.len(), 1);
    assert_eq!(
        source.matches("fn __fsl_function_UnderOne_").count(),
        1,
        "{source}"
    );
    assert!(
        source.contains("__fsl_function_UnderOne_0"),
        "the postcondition invokes its checked helper: {source}"
    );
}

#[test]
fn an_unadmitted_modulo_sibling_refuses_before_oracle_rendering() {
    const UNDER_ONE_PREDICATE: &str =
        "predicate UnderOne using v (x: Int[0, 100]): Boolean { x < 1 }\n";
    let twin = Twin::with_withdraw_profile(
        (0, 1000),
        "amount mod 2 = 0",
        "self.balance >= pre(self.balance) and UnderOne(amount)",
        INVARIANT,
    )
    .with_model_profile_declaration(UNDER_ONE_PREDICATE);
    let (outcome, post) = negotiate_postcondition(&twin);
    let records = outcome.records();
    assert!(
        matches!(
            &records[0].disposition,
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::V2ClauseOperatorNotSupported {
                    operation_identity,
                    ..
                }
            } if operation_identity == "filament.op.integer.mod"
        ),
        "{:?}",
        records[0].disposition
    );
    assert_eq!(records[1].kind, Some(ObligationKind::Postcondition));
    assert!(
        matches!(
            &records[1].disposition,
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::V2ClauseSiblingRequiresNotRendered { .. }
            }
        ),
        "{:?}",
        records[1].disposition
    );
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("the request is emitted");
    };
    assert!(v2_clause_harnesses
        .iter()
        .all(|harness| harness.identity.clause != post));
}

#[trace("FR-038-AC-4", "TC-025")]
#[test]
fn an_intermediate_that_may_overflow_i128_is_typed_before_harness_emission() {
    let twin = Twin::with_withdraw_profile(
        (i64::MIN, i64::MAX),
        PRECONDITION,
        "self.balance <= pre(self.balance) * pre(self.balance) * pre(self.balance)",
        INVARIANT,
    );
    let (package, clause) = twin.emitted_package("Debited");
    let claims = crate::common::v2_claim::claims_for(&package, std::slice::from_ref(&clause));
    let outcome = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: CEILINGS,
            items: &[ObligationItem::V2Clause {
                package: &package,
                clause: &clause,
                claim: &claims[0],
                link: None,
                dependencies: None,
            }],
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(UNWIND),
        },
    )
    .expect("the request is structurally valid");
    let KaniObligationOutcome::Emitted {
        records,
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("the structurally valid request keeps its row-level refusal: {outcome:#?}");
    };
    assert!(v2_clause_harnesses.is_empty(), "no harness is emitted");
    assert!(matches!(
        records.as_slice(),
        [record]
            if matches!(
                &record.disposition,
                ObligationDisposition::Unsupported {
                    reason: UnsupportedObligation::NativeIntegerIntermediateOverflow {
                        node_id,
                        operation_identity,
                    }
                }
                if node_id == &clause && operation_identity == "filament.op.integer.mul"
            )
    ));
}

/// FR-025-AC-8: the subject receives each state value by `&mut` to a harness-owned value and the
/// harness copies the pre-state before the call.
#[trace("FR-025-AC-8", "TC-036")]
#[test]
fn the_postcondition_subject_receives_a_mut_copy_and_the_pre_state_survives() {
    let harness = postcondition_harness(&healthy());
    let source = harness.rust.contents.as_str();
    let copy = source
        .find("let mut linked_state = ::filament_user_crate::subject::Account { balance: pre_balance_current };")
        .expect("the copy");
    let call = source
        .find("::filament_user_crate::subject::Account::check(&mut linked_state, parameter_amount_current);")
        .expect("the call");
    assert!(copy < call);
    assert!(
        !source.contains("check(&mut pre_balance_current"),
        "the pre-state is never handed to the subject"
    );
}

/// FR-015-AC-43: a sibling precondition the state-reading postcondition cannot assume refuses the
/// postcondition naming that precondition, with no harness for it.
fn assert_sibling_refused(twin: &Twin) {
    let (outcome, post) = negotiate_postcondition(twin);
    let record = &outcome.records()[1];
    assert_eq!(record.kind, Some(ObligationKind::Postcondition));
    assert!(
        matches!(
            &record.disposition,
            ObligationDisposition::Unsupported {
                reason: UnsupportedObligation::V2ClauseSiblingRequiresNotRendered { .. }
            }
        ),
        "{:?}",
        record.disposition
    );
    let KaniObligationOutcome::Emitted {
        v2_clause_harnesses,
        ..
    } = outcome
    else {
        panic!("the request is emitted");
    };
    assert!(v2_clause_harnesses
        .iter()
        .all(|harness| harness.identity.clause != post));
}

#[trace("FR-015-AC-43", "TC-025")]
#[test]
fn an_arithmetic_sibling_precondition_refuses_the_state_postcondition() {
    assert_sibling_refused(&profile((0, 100), "amount + 1 <= self.balance", INVARIANT));
}

/// FSL refuses a `pre(...)` read in a precondition, so no sibling reaches the renderer's
/// `pre(...)` sibling arm; this pins that refusal and fails if FSL starts to admit one.
#[trace("FR-015-AC-43", "TC-025")]
#[test]
fn fsl_refuses_a_pre_read_in_a_sibling_precondition() {
    let twin = profile((0, 100), "amount <= pre(self.balance)", INVARIANT);
    let Err(refusal) = twin.clause_site("CanAfford") else {
        panic!("FSL refuses a pre read in a precondition");
    };
    assert!(format!("{refusal:?}").contains("forbidden-pre-read"));
}

/// FR-015-AC-39, FR-016 decode: the native machine harness draws its state fields before its
/// parameters and compares the bounded integers directly. Playback still decodes onto the
/// matching named identities.
#[trace("FR-015-AC-39", "TC-025")]
#[test]
fn a_mixed_precondition_draws_its_state_field_first_and_decodes_by_name() {
    let harness = harness_of(&healthy(), "CanAfford");
    let source = harness.rust.contents.as_str();
    assert!(
        !source.contains("pub fn oracle_clause(")
            && !source.contains("filament_exact")
            && !source.contains("nx::NativeInteger"),
        "bounded integer comparisons use the exact-free native harness: {source}"
    );
    let state = source.find("let current_balance: i64 = kani::any();");
    let amount = source.find("let parameter_amount: i64 = kani::any();");
    assert!(
        state.is_some() && amount.is_some() && state < amount,
        "the state field is drawn first:\n{source}"
    );
    assert!(
        source.contains("i128 :: from (amount) <= i128 :: from (balance)"),
        "the generated machine expression compares the named draws: {source}"
    );
    let state_identifier = harness.identity.state_fields[0].identifier.clone();
    let argument_identifier = harness.identity.arguments[0].identifier.clone();
    // Kani's concrete playback lists the draws in source order: the balance 90, then the amount 7.
    let entry =
        |value: u8| format!("        // {value}\n        vec![{value}, 0, 0, 0, 0, 0, 0, 0],\n");
    let counterexample = format!(
        "/// Test generated for harness `{}::{}` \n///\n/// Check for `assertion`: \"\"x\"\"\n\n#[test]\nfn kani_concrete_playback_x_1() {{\n    let concrete_vals: Vec<Vec<u8>> = vec![\n{}{}    ];\n    kani::concrete_playback_run(concrete_vals, x);\n}}",
        harness.identity.module_symbol.as_str(),
        harness.identity.harness_symbol.as_str(),
        entry(90),
        entry(7),
    );
    let parsed = parse_assertion_playback(
        &counterexample,
        harness.identity.harness_symbol.as_str(),
        harness.identity.module_symbol.as_str(),
        usize::MAX,
        usize::MAX,
    )
    .expect("the playback parses");
    let values =
        decode_v2_clause_falsification(&harness, &parsed, crate::unbounded_decode_limits())
            .expect("the playback decodes");
    assert_eq!(
        values,
        [
            (state_identifier, WitnessValue::Integer(90)),
            (argument_identifier, WitnessValue::Integer(7)),
        ]
    );
}

/// FR-015-AC-129: the precondition and the invariant of the profile package each yield one
/// harness of their own kind, with distinct harness identities.
#[trace("FR-015-AC-129", "FR-015-AC-38", "TC-025")]
#[test]
fn the_profile_package_yields_a_harness_per_kind_with_distinct_identities() {
    let twin = healthy();
    let precondition = harness_of(&twin, "CanAfford");
    let invariant = harness_of(&twin, "NonNegative");
    assert_eq!(precondition.identity.kind, ObligationKind::Precondition);
    assert_eq!(invariant.identity.kind, ObligationKind::Invariant);
    assert_ne!(precondition.identity, invariant.identity);
    assert_ne!(
        precondition.identity.harness_symbol,
        invariant.identity.harness_symbol
    );
    assert_eq!(precondition.identity.ceilings, invariant.identity.ceilings);
}

/// The postcondition member of FR-015-AC-129: the CG generator renders the state-reading
/// postcondition (IR-948 slice 2b), and FSL now admits the specified equality text that
/// `unproved-range` (QSL-1901) once refused. This canary fails if FSL refuses it again; the
/// PARTIAL status of the criterion is the IR-948 owner's to revisit.
#[trace("FR-015-AC-129", "FR-015-AC-43", "TC-025")]
#[test]
fn the_postcondition_renders_and_fsl_admits_the_specified_equality_text() {
    let twin = healthy();
    let located = ["CanAfford", "Debited", "NonNegative"].map(|name| twin.emitted_package(name));
    let package = &located[0].0;
    let nodes = located.iter().map(|l| l.1.clone()).collect::<Vec<_>>();
    let claims = crate::common::v2_claim::claims_for(package, &nodes);
    let link = withdraw_link(&twin);
    let items = nodes
        .iter()
        .zip(&claims)
        .map(|(clause, claim)| ObligationItem::V2Clause {
            package,
            clause,
            claim,
            link: (clause == &nodes[1]).then(|| link.as_link()),
            dependencies: None,
        })
        .collect::<Vec<_>>();
    let outcome = negotiate_kani_native_obligations(
        crate::generation_context::generation_context!(),
        &KaniObligationRequest {
            ceilings: CEILINGS,
            items: &items,
            unwind: filament_contract_codegen::kani::abi::KaniUnwind::Explicit(UNWIND),
        },
    )
    .expect("the request negotiates");
    let dispositions = outcome
        .records()
        .iter()
        .map(|record| (record.kind, &record.disposition))
        .collect::<Vec<_>>();
    assert!(
        matches!(
            dispositions[..],
            [
                (
                    Some(ObligationKind::Precondition),
                    ObligationDisposition::Supported { .. }
                ),
                (
                    Some(ObligationKind::Postcondition),
                    ObligationDisposition::Supported { .. }
                ),
                (
                    Some(ObligationKind::Invariant),
                    ObligationDisposition::Supported { .. }
                ),
            ]
        ),
        "{dispositions:?}"
    );

    let equality = exact_debit_profile();
    if let Err(refusal) = equality.clause_site("Debited") {
        panic!("FSL admits the specified equality text: {refusal:?}");
    }
}

fn run(label: &str, harness: &KaniV2ClauseObligationHarness) -> KaniExecutionEvidence {
    run_with_subject(label, harness, &subject_module("true"))
}

fn run_with_subject(
    label: &str,
    harness: &KaniV2ClauseObligationHarness,
    subject: &str,
) -> KaniExecutionEvidence {
    run_linked_subject(label, harness, subject, None)
}

fn run_linked_subject(
    label: &str,
    harness: &KaniV2ClauseObligationHarness,
    subject: &str,
    measurement: Option<(&std::path::Path, Instant)>,
) -> KaniExecutionEvidence {
    let lib = format!(
        "extern crate self as filament_user_crate;\n{}{subject}",
        harness.rust.contents
    );
    let scratch = ScratchCrate::new_native(label, &lib);
    let cancel = filament_exact::Cancel::new();
    let mut installation = KaniInstallation::discover().expect("cargo-kani is installed");
    let evidence_directory = measurement.map(|(root, deadline)| {
        installation = installation.clone().with_deadline(deadline);
        let directory = root.join(label);
        fs::create_dir(&directory).expect("create a fresh measurement directory");
        fs::write(directory.join("lib.rs"), &lib).expect("retain the compiled source");
        fs::write(directory.join("harness.rs"), &harness.rust.contents)
            .expect("retain the emitted harness");
        fs::write(directory.join("harness.record"), &harness.record.contents)
            .expect("retain the sealed harness record");
        for name in ["Cargo.toml", "Cargo.lock", "build.rs"] {
            let source = scratch.directory.path.join(name);
            if source.is_file() {
                fs::copy(source, directory.join(name)).expect("retain the staged build input");
            }
        }
        directory
    });
    let target = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ir948-profile-kani-target");
    let started = Instant::now();
    let result = execute_kani_obligation(&KaniExecutionRequest {
        cancel: &cancel,
        installation: &installation,
        harness: harness.into(),
        crate_directory: &scratch.directory.path,
        target_directory: &target,
        home_directory: None,
    });
    if let Some(directory) = evidence_directory {
        let post_launch_lock = scratch.directory.path.join("Cargo.lock");
        if post_launch_lock.is_file() {
            fs::copy(&post_launch_lock, directory.join("Cargo.final.lock"))
                .expect("retain the final dependency resolution");
        }
        let record = match &result {
            Ok(evidence) => serde_json::to_value(evidence).expect("serialize execution evidence"),
            Err(refusal) => serde_json::json!({ "refusal": format!("{refusal:?}") }),
        };
        let record = serde_json::json!({
            "description": label,
            "elapsed_seconds": started.elapsed().as_secs_f64(),
            "compiled_source_sha256": format!("{:x}", Sha256::digest(lib.as_bytes())),
            "emitted_source_sha256": format!("{:x}", Sha256::digest(harness.rust.contents.as_bytes())),
            "cargo_lock_sha256": post_launch_lock.is_file().then(|| {
                let lock = fs::read(&post_launch_lock).expect("read the final Cargo.lock");
                format!("{:x}", Sha256::digest(lock))
            }),
            "evidence": record,
        });
        fs::write(
            directory.join("evidence.json"),
            serde_json::to_vec_pretty(&record).expect("encode the measurement record"),
        )
        .expect("retain measurement evidence");
    }
    let evidence = result.unwrap_or_else(|refusal| panic!("the run must start: {refusal}"));
    println!(
        "IR948 {label}: outcome={} wall={:.1}s memory={:?} diagnostics={:?} success_checks={} checks={} two_phase={}",
        match &evidence.outcome {
            KaniRunOutcome::Falsified { .. } => "Falsified".to_owned(),
            other => format!("{other:?}"),
        },
        started.elapsed().as_secs_f64(),
        evidence.memory,
        evidence.diagnostics,
        evidence.success_checks,
        evidence.checks.len(),
        evidence.proof_phase.is_some(),
    );
    evidence
}

#[test]
#[ignore = "current installed K0 paired measurement; set IR1766_EVIDENCE_DIR to a fresh directory"]
#[trace("FR-028-AC-21", "FR-017-AC-63")]
fn ir1766_measures_the_linked_machine_withdrawal_pair() {
    let root = PathBuf::from(std::env::var_os("IR1766_EVIDENCE_DIR").expect("evidence directory"));
    fs::create_dir(&root).expect("start a fresh evidence directory");
    let deadline = Instant::now() + CEILINGS.wall_clock;
    let harness = postcondition_harness(&healthy());
    let healthy = run_linked_subject(
        "healthy",
        &harness,
        HEALTHY_WITHDRAW,
        Some((&root, deadline)),
    );
    let mutant = run_linked_subject(
        "under-debit",
        &harness,
        UNDER_DEBITING_WITHDRAW,
        Some((&root, deadline)),
    );
    assert_ceiling(&healthy);
    assert_ceiling(&mutant);
}

#[test]
#[ignore = "installed tractability measurement; set IR1773_EVIDENCE_DIR to a fresh directory"]
#[trace("FR-056-AC-10", "TC-070")]
fn ir1773_measures_relational_and_compound_boolean_clauses() {
    let Some(root) = std::env::var_os("IR1773_EVIDENCE_DIR").map(PathBuf::from) else {
        eprintln!("Set IR1773_EVIDENCE_DIR to record the qualification measurements.");
        return;
    };
    fs::create_dir(&root).expect("start a fresh evidence directory");
    let subject = subject_module("true");
    let cases = [
        ("relational-healthy", healthy(), "NonNegative", true),
        (
            "relational-mutant",
            profile((0, 100), PRECONDITION, RELATIONAL_MUTANT),
            "NonNegative",
            false,
        ),
        (
            "boolean-healthy",
            Twin::with_boolean_audit_invariant(
                "(self.audit implies self.audit) and (self.audit or not self.audit)",
            ),
            "AuditCondition",
            true,
        ),
        (
            "boolean-mutant",
            Twin::with_boolean_audit_invariant(BOOLEAN_MUTANT),
            "AuditCondition",
            false,
        ),
    ];
    for (label, twin, clause, valid) in cases {
        let deadline = Instant::now() + QUALIFICATION_CEILINGS.wall_clock;
        let harness = harness_with_ceilings(&twin, clause, QUALIFICATION_CEILINGS);
        let evidence = run_linked_subject(label, &harness, &subject, Some((&root, deadline)));
        assert_ceiling(&evidence);
        if valid {
            assert_eq!(evidence.outcome, KaniRunOutcome::Verified, "{label}");
            assert!(named_cover_satisfied(&evidence, &harness, INVARIANT_COVER));
        } else {
            let KaniRunOutcome::Falsified { counterexample } = &evidence.outcome else {
                panic!(
                    "{label}: expected a falsified clause, got {:?}",
                    evidence.outcome
                );
            };
            assert!(counterexample.contains(harness.identity.harness_symbol.as_str()));
            assert!(
                evidence.proof_phase.is_some(),
                "{label}: missing witness phase"
            );
        }
    }
}

#[test]
#[ignore = "set IR1773_EVIDENCE_DIR to the retained installed proof receipts"]
#[trace("FR-024-AC-63", "FR-024-AC-64", "TC-035")]
fn ir1773_replays_retained_clause_witnesses() {
    let Some(root) = std::env::var_os("IR1773_EVIDENCE_DIR").map(PathBuf::from) else {
        eprintln!("Set IR1773_EVIDENCE_DIR to replay the retained qualification witnesses.");
        return;
    };
    for (label, twin, clause, field) in [
        (
            "relational-mutant",
            profile((0, 100), PRECONDITION, RELATIONAL_MUTANT),
            "NonNegative",
            "balance",
        ),
        (
            "boolean-mutant",
            Twin::with_boolean_audit_invariant(BOOLEAN_MUTANT),
            "AuditCondition",
            "audit",
        ),
    ] {
        let directory = root.join(label);
        let harness = harness_with_ceilings(&twin, clause, QUALIFICATION_CEILINGS);
        assert_eq!(
            fs::read(directory.join("harness.rs")).expect("retained harness"),
            harness.rust.contents.as_bytes(),
            "{label}: captured source"
        );
        assert_eq!(
            fs::read(directory.join("harness.record")).expect("retained record"),
            harness.record.contents.as_bytes(),
            "{label}: captured record"
        );
        let receipt: serde_json::Value =
            serde_json::from_slice(&fs::read(directory.join("evidence.json")).expect("receipt"))
                .expect("captured execution record");
        assert_eq!(
            receipt["emitted_source_sha256"],
            format!("{:x}", Sha256::digest(harness.rust.contents.as_bytes()))
        );
        assert_eq!(receipt["evidence"]["outcome"]["outcome"], "falsified");
        let counterexample = receipt["evidence"]["outcome"]["counterexample"]
            .as_str()
            .expect("the retained counterexample");
        let replay = invariant_replay(&twin, clause, field, &harness, counterexample)
            .unwrap_or_else(|error| panic!("{label}: {error:?}"));
        let result = replay
            .replay()
            .expect("the retained counterexample replays");
        let ReplayResult::Witness(arm) = result.result() else {
            panic!("{label}: expected a witness settlement");
        };
        assert_eq!(
            arm.settlement(),
            WitnessSettlement::ReproducedWithEvaluatedWitness
        );
        assert_eq!(arm.category(), Category::Violation);
        eprintln!("{label}: reproduced as an evaluated witness");
    }
}

/// The one `kani::cover!` of the harness, which Kani attributes to the line of `message` in the
/// compiled source, is `Satisfied`. `run_with_subject` prepends one crate-alias line before the
/// harness source, so account for that line when checking Kani's location.
fn named_cover_satisfied(
    evidence: &KaniExecutionEvidence,
    harness: &KaniV2ClauseObligationHarness,
    message: &str,
) -> bool {
    let line = harness
        .rust
        .contents
        .lines()
        .position(|line| line.contains("kani::cover!") && line.contains(message))
        .map(|index| u32::try_from(index + 2).expect("compiled source line number"));
    assert!(line.is_some(), "the harness covers `{message}`");
    let covers = evidence
        .checks
        .iter()
        .filter(|check| check.class == KaniCheckClass::Cover)
        .collect::<Vec<_>>();
    assert_eq!(covers.len(), 1, "exactly one cover: {covers:?}");
    assert_eq!(covers[0].location.line, line, "the cover is the named one");
    covers[0].status == KaniCheckStatus::Satisfied
}

/// The proof runner records its own enforced process-tree ceiling.
fn assert_ceiling(evidence: &KaniExecutionEvidence) {
    assert_eq!(evidence.ceilings.memory_bytes.get(), CAP_BYTES);
}

#[trace("FR-015-AC-126", "FR-015-AC-129", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_real_kani_verifies_the_profile_precondition_with_its_cover_satisfied() {
    let harness = harness_of(&healthy(), "CanAfford");
    let evidence = run("ir948-pre-healthy", &harness);
    assert_eq!(evidence.outcome, KaniRunOutcome::Verified);
    assert!(evidence.proof_phase.is_none());
    assert!(named_cover_satisfied(
        &evidence,
        &harness,
        PRECONDITION_COVER
    ));
    assert_ceiling(&evidence);
}

#[trace("FR-015-AC-126", "FR-015-AC-129", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_real_kani_reports_the_impossible_profile_precondition_as_cover_unsatisfied() {
    let twin = profile((0, 100), "amount > 100", INVARIANT);
    let harness = harness_of(&twin, "CanAfford");
    let evidence = run("ir948-pre-impossible", &harness);
    assert_eq!(
        evidence.outcome,
        KaniRunOutcome::CoverUnsatisfied {
            satisfied: 0,
            total: 1
        }
    );
    assert!(
        evidence.proof_phase.is_none(),
        "the verdict is the proof phase's"
    );
    assert!(!named_cover_satisfied(
        &evidence,
        &harness,
        PRECONDITION_COVER
    ));
    assert_ceiling(&evidence);
}

#[trace("FR-015-AC-126", "FR-015-AC-129", "TC-025")]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_real_kani_verifies_the_profile_invariant_with_its_cover_satisfied() {
    let harness = harness_of(&healthy(), "NonNegative");
    let evidence = run("ir948-inv-healthy", &harness);
    assert_eq!(evidence.outcome, KaniRunOutcome::Verified);
    assert!(evidence.proof_phase.is_none());
    assert!(named_cover_satisfied(&evidence, &harness, INVARIANT_COVER));
    assert_ceiling(&evidence);
}

/// Runs the mutant's invariant harness, requires a two-phase `Falsified` verdict whose in-domain
/// counterexample is `expected`, and replays it through FSL as a reproduced violation.
fn falsified_and_replayed(label: &str, twin: &Twin, expected: i64) {
    let harness = harness_of(twin, "NonNegative");
    let evidence = run(label, &harness);
    assert_ceiling(&evidence);
    let KaniRunOutcome::Falsified { counterexample } = &evidence.outcome else {
        panic!("expected Falsified, got {:?}", evidence.outcome);
    };
    assert!(
        evidence.proof_phase.is_some(),
        "the verdict comes from the witness phase"
    );
    let replay = invariant_replay(twin, "NonNegative", "balance", &harness, counterexample)
        .expect("the replay is built");
    let snapshot = replay
        .wire()
        .documents
        .iter()
        .filter_map(|bytes| serde_json::from_slice::<serde_json::Value>(bytes).ok())
        .find(|document| document["format"] == "filament.state.snapshot/v1")
        .expect("a state snapshot");
    assert_eq!(
        snapshot["populations"][0]["objects"][0]["fields"]["balance"]["integer"],
        expected.to_string(),
        "the replayed state is the counterexample"
    );
    let fsl_replay::ReplaySource::Witness(witness) = replay.wire().source.as_ref() else {
        panic!("the invariant envelope rides the witness arm");
    };
    assert_eq!(
        witness.transcript(),
        format!("<<<assertion|withdraw|NonNegative|balance={expected}>>>"),
        "the transcript's operation is the selected anchor's"
    );
    let result = replay.replay().expect("the counterexample replays");
    let ReplayResult::Witness(arm) = result.result() else {
        panic!("the invariant envelope is on the witness arm");
    };
    assert_eq!(
        arm.settlement(),
        WitnessSettlement::ReproducedWithEvaluatedWitness
    );
    assert_eq!(arm.category(), Category::Violation);
}

fn invariant_replay(
    twin: &Twin,
    clause: &str,
    field: &str,
    harness: &KaniV2ClauseObligationHarness,
    counterexample: &str,
) -> Result<StateClauseReplay, StateClauseReplayError> {
    let parsed = parse_assertion_playback(
        counterexample,
        harness.identity.harness_symbol.as_str(),
        harness.identity.module_symbol.as_str(),
        QUALIFICATION_WITNESS_LIMITS.bytes,
        QUALIFICATION_WITNESS_LIMITS.values,
    )
    .expect("the real playback parses");
    let (package, node) = twin.emitted_package(clause);
    let object = harness.identity.state_fields[0].declaring_node_id.clone();
    let bounds = std::sync::Arc::new(filament_exact::Bounds::new(
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
        filament_exact::Cancel::new(),
    ));
    let storage = std::sync::Arc::new(filament_exact::StorageBudget::new(
        filament_exact::StorageClass::Workspace,
        1_000_000,
    ));
    let mut inputs = twin.invariant_inputs(
        &bounds,
        &storage,
        &package,
        &node,
        &object,
        clause,
        &[field],
    );
    inputs.decode_falsification(
        StateClauseHarness::V2Clause(harness),
        &parsed,
        QUALIFICATION_WITNESS_LIMITS,
    )?;
    StateClauseReplay::new_invariant(inputs)
}

#[trace(
    "FR-015-AC-126",
    "FR-015-AC-129",
    "FR-017-AC-63",
    "FR-024-AC-63",
    "FR-024-AC-64",
    "TC-025",
    "TC-035"
)]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_real_kani_falsifies_the_strengthened_invariant_mutant_at_balance_0() {
    falsified_and_replayed(
        "ir948-inv-strengthened",
        &profile((0, 100), PRECONDITION, "self.balance >= 1"),
        0,
    );
}

#[trace(
    "FR-015-AC-126",
    "FR-015-AC-129",
    "FR-017-AC-63",
    "FR-024-AC-63",
    "FR-024-AC-64",
    "TC-025",
    "TC-035"
)]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_real_kani_falsifies_the_widened_invariant_mutant_at_balance_minus_1() {
    falsified_and_replayed(
        "ir948-inv-widened",
        &profile((-1, 100), PRECONDITION, INVARIANT),
        -1,
    );
}

#[trace(
    "FR-015-AC-126",
    "FR-015-AC-129",
    "FR-015-AC-43",
    "FR-038-AC-4",
    "FR-015-AC-39",
    "TC-025"
)]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_real_kani_verifies_the_profile_postcondition_with_its_cover_satisfied() {
    assert_postcondition_verified("ir948-post-healthy", &healthy());
}

fn assert_postcondition_verified(label: &str, profile: &Twin) {
    let harness = postcondition_harness(profile);
    let evidence = run_with_subject(label, &harness, HEALTHY_WITHDRAW);
    assert_eq!(evidence.outcome, KaniRunOutcome::Verified);
    assert!(evidence.proof_phase.is_none());
    assert!(named_cover_satisfied(
        &evidence,
        &harness,
        POSTCONDITION_COVER
    ));
    assert_ceiling(&evidence);
}

/// The under-debiting subject keeps the balance in its domain and breaks the postcondition for
/// every `amount >= 1`. The witness phase's playback is decoded by name inside the drawn domains,
/// and the same compiled subject then runs natively over the decoded pre-state and amount; the
/// postcondition, read natively over the pre-state, the produced state and the amount, is false.
#[trace(
    "FR-015-AC-126",
    "FR-015-AC-129",
    "FR-017-AC-63",
    "FR-015-AC-43",
    "FR-038-AC-4",
    "TC-025",
    "TC-035"
)]
#[test]
#[ignore = "kani lane: run serially through `make kani`"]
fn tc_025_real_kani_falsifies_the_under_debiting_subject_with_in_domain_native_playback() {
    assert_postcondition_falsified("ir948-post-mutant", &healthy());
}

#[test]
#[ignore = "installed Kani control"]
#[trace("FR-015-AC-174", "FR-017-AC-4")]
fn an_unchanged_linked_subject_cannot_prove_the_withdrawal_postcondition() {
    assert_linked_mutant_falsifies(
        "ir1766-unchanged",
        &healthy(),
        UNCHANGED_WITHDRAW,
        unchanged_withdraw,
    );
}

fn assert_postcondition_falsified(label: &str, profile: &Twin) {
    assert_linked_mutant_falsifies(
        label,
        profile,
        UNDER_DEBITING_WITHDRAW,
        under_debiting_withdraw,
    );
}

fn assert_linked_mutant_falsifies(
    label: &str,
    profile: &Twin,
    subject: &str,
    observe: impl FnOnce(&mut i64, i64),
) {
    let harness = postcondition_harness(profile);
    let evidence = run_with_subject(label, &harness, subject);
    assert_ceiling(&evidence);
    let KaniRunOutcome::Falsified { counterexample } = &evidence.outcome else {
        panic!("expected Falsified, got {:?}", evidence.outcome);
    };
    assert!(
        evidence.proof_phase.is_some(),
        "the verdict comes from the witness phase"
    );
    let parsed = parse_assertion_playback(
        counterexample,
        harness.identity.harness_symbol.as_str(),
        harness.identity.module_symbol.as_str(),
        usize::MAX,
        usize::MAX,
    )
    .expect("the real playback parses");
    assert!(
        format!("{parsed:?}").contains("the V2 postcondition holds for the produced state"),
        "the failed check is the postcondition"
    );
    let values =
        decode_v2_clause_falsification(&harness, &parsed, crate::unbounded_decode_limits())
            .expect("the playback decodes inside the drawn domains");
    let [(balance_name, WitnessValue::Integer(balance)), (amount_name, WitnessValue::Integer(amount))] =
        values.as_slice()
    else {
        panic!("one pre-state balance then one amount: {values:?}");
    };
    assert_eq!(balance_name, "pre_balance_current");
    assert_eq!(amount_name, "parameter_amount_current");
    let (pre, amount) = (
        i64::try_from(*balance).expect("in i64"),
        i64::try_from(*amount).expect("in i64"),
    );
    assert!((0..=100).contains(&pre) && (0..=100).contains(&amount));
    assert!(amount <= pre, "the precondition holds on the witness");
    let mut produced = pre;
    observe(&mut produced, amount);
    assert!(
        (0..=100).contains(&produced),
        "the produced state is in its domain"
    );
    assert!(
        !debited(pre, produced, amount),
        "the postcondition is false on the witness: balance {pre}, amount {amount}, produced {produced}"
    );
    assert!(
        debited(
            pre,
            {
                let mut healthy = pre;
                healthy_withdraw(&mut healthy, amount);
                healthy
            },
            amount
        ),
        "the healthy subject satisfies it on the same witness"
    );
}

#[trace("FR-015-AC-182", "TC-025")]
#[test]
fn tc_025_exact_debit_postcondition_emits_a_linked_harness() {
    use filament_contract_model::CheckedTerm;

    let twin = exact_debit_profile();
    let (package, post) = twin.emitted_package("Debited");
    assert!(package.resolved_graph().nodes.iter().any(|node| matches!(
        package.term(&node.node_id),
        Some(CheckedTerm::Application { operation, .. })
            if operation.identity() == Some("filament.op.numeric.narrow")
    )));
    let harness = postcondition_harness(&twin);
    assert_eq!(harness.identity.clause, post);
    assert_eq!(harness.identity.requires.len(), 1);
    assert!(harness.rust.contents.contains("subject::Account::check"));
}

#[trace("FR-015-AC-182", "FR-015-AC-126", "TC-025")]
#[test]
#[ignore = "kani lane: one installed proof job at a time"]
fn tc_025_real_kani_verifies_the_exact_debit_postcondition() {
    assert_postcondition_verified("ir948-exact-debit-healthy", &exact_debit_profile());
}

#[trace("FR-015-AC-182", "FR-015-AC-126", "FR-017-AC-63", "TC-025")]
#[test]
#[ignore = "kani lane: one installed proof job at a time"]
fn tc_025_real_kani_falsifies_the_exact_debit_mutant() {
    assert_postcondition_falsified("ir948-exact-debit-mutant", &exact_debit_profile());
}
