// SPDX-License-Identifier: AGPL-3.0-or-later
//! FR-355 qualification accounting over executions of checked finite claims.
//!
//! With `FILAMENT_CVC5_BIN` set and the FR-314 checker for cvc5's wrapped
//! arithmetic clauses available, run `cargo test --locked --test it smt_runtime_corpus
//! -- --include-ignored --nocapture`. A qualification-only Cargo patch can
//! supply that checker before the dependency pin moves.

use std::{
    borrow::Borrow,
    collections::{BTreeMap, BTreeSet},
    num::{NonZeroU64, NonZeroUsize},
    path::{Path, PathBuf},
    time::Duration,
};

use filament_contract_codegen as cg;
use filament_exact::{Integer, Undefined, Value};
use filament_process_runner::process::{
    run_bounded_process, ProcessLimits, ProcessOutcome, ProcessRequest, ProcessRun,
};
use filament_semantic_value::{catalog::InternalFault, provenance::OccurrenceKey};
use fsl_analyze::analyze::{AnalysisSettlement, Engines};
use fsl_eval::context::EvalContext;
use fsl_foundation::budget::{OutputAdmission, OutputAdmissionLimits};
use fsl_replay::{
    value_check::{ReproducedViolation, UndefinedAt, ValueCheckVerdict, ValueTarget, Violation},
    Certification, InconclusiveCause, ProofBasis, TerminalRecord, TerminalValue,
};
use fsl_route::{BackendDescriptor, ObligationForm};
use fsl_semantics::model::observation::DocumentRef;
use ix_trace_rs::trace;

mod bounded_exact_model;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Member {
    DivisionHolds,
    DivisionRefutes,
    DivisionUnreached,
    UniversalHolds,
    UniversalRefutes,
    FrameInduction,
    GuardedPartialControl,
}

impl Member {
    pub(super) fn package_name(self) -> &'static str {
        match self {
            Self::DivisionHolds => "ir-33-full-domain-div-holds",
            Self::DivisionRefutes => "ir-33-bounded-div-violates",
            Self::DivisionUnreached => "ir-33-bounded-div-unreached",
            Self::UniversalHolds => "ir-33-finite-forall-holds",
            Self::UniversalRefutes => "ir-33-finite-forall-refutes",
            Self::FrameInduction => "qsl4148-temporal-proof",
            Self::GuardedPartialControl => "ir-33-bounded-div-holds",
        }
    }

    fn form(self) -> ObligationForm {
        match self {
            Self::DivisionHolds
            | Self::DivisionRefutes
            | Self::DivisionUnreached
            | Self::GuardedPartialControl => ObligationForm::MathematicalInteger,
            Self::UniversalHolds | Self::UniversalRefutes => ObligationForm::Quantification,
            Self::FrameInduction => ObligationForm::Induction,
        }
    }
}

const MEMBERS: &[Member] = &[
    Member::DivisionHolds,
    Member::DivisionRefutes,
    Member::DivisionUnreached,
    Member::UniversalHolds,
    Member::UniversalRefutes,
    Member::FrameInduction,
];

#[derive(Clone, Debug)]
pub(super) enum BoundedDomain {
    FlagAndInteger {
        lower: i128,
        upper: i128,
    },
    IntegerPowerSet {
        lower: i128,
        upper: i128,
    },
    FramedPopulation {
        initials: Vec<DocumentRef>,
        keys: Vec<String>,
    },
    TemporalUnrolling {
        initials: Vec<DocumentRef>,
        keys: Vec<String>,
        depth: u64,
    },
}

impl BoundedDomain {
    fn assignment_count(&self) -> Option<usize> {
        match self {
            Self::FlagAndInteger { lower, upper } => {
                usize::try_from(upper.checked_sub(*lower)?.checked_add(1)?)
                    .ok()?
                    .checked_mul(2)
            }
            Self::IntegerPowerSet { lower, upper } => {
                1_usize.checked_shl(u32::try_from(upper.checked_sub(*lower)?.checked_add(1)?).ok()?)
            }
            Self::FramedPopulation { .. } | Self::TemporalUnrolling { .. } => None,
        }
    }
}

#[derive(Debug)]
pub(super) enum NativeObservation {
    Assignments(Vec<Result<ValueCheckVerdict, InternalFault>>),
    Exhaustion {
        value: TerminalValue,
        exploration: Option<fsl_replay::RunStats>,
    },
    SemanticRefusal(Box<TerminalRecord>),
}

#[derive(Debug)]
pub(super) struct Observation<Smt = AnalysisSettlement, Case = Member, Form = ObligationForm> {
    pub(super) member: Case,
    pub(super) claim: OccurrenceKey,
    pub(super) form: Form,
    pub(super) domain: BoundedDomain,
    pub(super) smt: Smt,
    pub(super) native: NativeObservation,
    pub(super) authenticated: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Disposition {
    Proved,
    Refuted,
    Inconclusive,
    DecimalOutOfDomain,
    InexactDecimal,
}

fn semantic_refusal(record: &TerminalRecord) -> Option<Disposition> {
    use fsl_foundation::diagnostic::CatalogCode;

    if !matches!(record.value().native_value(), TerminalValue::Failed) {
        return None;
    }
    match record.diagnostic()? {
        code if code == CatalogCode::new("decimal_out_of_domain", "outside-domain") => {
            Some(Disposition::DecimalOutOfDomain)
        }
        code if code == CatalogCode::new("inexact_decimal", "nonzero-discarded-digit") => {
            Some(Disposition::InexactDecimal)
        }
        _ => None,
    }
}

fn smt_disposition(settlement: &AnalysisSettlement) -> Option<Disposition> {
    let AnalysisSettlement::Terminal(record) = settlement else {
        return None;
    };
    let value = record.value();
    match value.native_value() {
        TerminalValue::Refuted => Some(Disposition::Refuted),
        TerminalValue::Failed => semantic_refusal(record),
        TerminalValue::Inconclusive(
            InconclusiveCause::CertificateRejected { .. }
            | InconclusiveCause::ReplayParity(_)
            | InconclusiveCause::ReplayRefused(_)
            | InconclusiveCause::ReplayRefusedAtBound { .. }
            | InconclusiveCause::ReplayRefusedAtLimit { .. },
        ) => None,
        _ if value.inconclusive_cause().is_some() => Some(Disposition::Inconclusive),
        _ if value.proof_basis().is_some() => Some(Disposition::Proved),
        _ => None,
    }
}

fn native_disposition(native: &NativeObservation, domain: &BoundedDomain) -> Option<Disposition> {
    match native {
        NativeObservation::SemanticRefusal(record) => semantic_refusal(record),
        NativeObservation::Assignments(cases) => {
            if cases.is_empty() || domain.assignment_count() != Some(cases.len()) {
                return None;
            }
            let (mut holds, mut refuted, mut not_decisive) = (0, 0, 0);
            for case in cases {
                match case {
                    Ok(ValueCheckVerdict::Holds) => holds += 1,
                    Ok(ValueCheckVerdict::Violated(_)) => refuted += 1,
                    Ok(ValueCheckVerdict::NotDecisive) => not_decisive += 1,
                    _ => return None,
                }
            }
            if refuted > 0 {
                Some(Disposition::Refuted)
            } else if holds == cases.len() {
                Some(Disposition::Proved)
            } else if not_decisive == cases.len() {
                Some(Disposition::Inconclusive)
            } else {
                None
            }
        }
        NativeObservation::Exhaustion { value, .. } => {
            let (initials, keys, required_depth) = match domain {
                BoundedDomain::FramedPopulation { initials, keys } => (initials, keys, None),
                BoundedDomain::TemporalUnrolling {
                    initials,
                    keys,
                    depth,
                } => (initials, keys, Some(*depth)),
                _ => return None,
            };
            if initials.is_empty() || keys.is_empty() {
                return None;
            }
            match value.native_value() {
                TerminalValue::Refuted => Some(Disposition::Refuted),
                _ if value.inconclusive_cause().is_some() => Some(Disposition::Inconclusive),
                _ if value.proof_basis() == Some(&ProofBasis::Exhaustive) => {
                    Some(Disposition::Proved)
                }
                _ if matches!((required_depth, value.proof_basis()),
                    (Some(required), Some(ProofBasis::BoundedComplete { depth })) if *depth >= required
                ) =>
                {
                    Some(Disposition::Proved)
                }
                _ => None,
            }
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
enum Parity {
    Agreement(Disposition),
    Failure,
}

fn compare(smt: &AnalysisSettlement, native: &NativeObservation, domain: &BoundedDomain) -> Parity {
    match (smt_disposition(smt), native_disposition(native, domain)) {
        (Some(smt), Some(native)) if smt == native => Parity::Agreement(smt),
        _ => Parity::Failure,
    }
}

#[derive(Debug)]
struct Row<Smt, Case = Member, Form = ObligationForm> {
    observation: Observation<Smt, Case, Form>,
    parity: Parity,
}

impl<Smt: Borrow<AnalysisSettlement>, Case: std::fmt::Debug, Form: std::fmt::Debug>
    Row<Smt, Case, Form>
{
    fn report(&self) {
        let item = &self.observation;
        let smt = match item.smt.borrow() {
            AnalysisSettlement::Terminal(record) => {
                format!("{:?}, diagnostic={:?}", record.value(), record.diagnostic())
            }
            AnalysisSettlement::Disposed(value) => format!("{value:?}"),
        };
        let native = match &item.native {
            NativeObservation::SemanticRefusal(record) => {
                format!("{:?}, diagnostic={:?}", record.value(), record.diagnostic())
            }
            observation => format!("{observation:?}"),
        };
        eprintln!(
            "{:?} {:?} domain={:?} claim={:?}: {:?}; SMT={smt}; native={native}; authenticated={}",
            item.member, item.form, item.domain, item.claim, self.parity, item.authenticated
        );
    }
}

#[derive(Debug, Eq, PartialEq)]
enum CorpusRefusal<Case = Member> {
    Empty,
    Uncovered(ObligationForm),
    Duplicate(Case),
    Missing(Case),
    Unexpected(Case),
    WrongForm(Case),
}

fn check_manifest(
    advertised: &BTreeSet<ObligationForm>,
    members: &[Member],
) -> Result<(), CorpusRefusal> {
    if members.is_empty() {
        return Err(CorpusRefusal::Empty);
    }
    let mut unique = BTreeSet::new();
    for &member in members {
        if !unique.insert(member) {
            return Err(CorpusRefusal::Duplicate(member));
        }
    }
    let covered = members.iter().map(|member| member.form()).collect();
    if let Some(form) = advertised.difference(&covered).next() {
        return Err(CorpusRefusal::Uncovered(*form));
    }
    Ok(())
}

fn account<Smt: Borrow<AnalysisSettlement>>(
    members: &[Member],
    observations: Vec<Observation<Smt>>,
) -> Result<Vec<Row<Smt>>, CorpusRefusal> {
    account_cases(members, observations, Member::form)
}

fn account_cases<Smt: Borrow<AnalysisSettlement>, Case: Copy + Ord, Form: Eq>(
    members: &[Case],
    observations: Vec<Observation<Smt, Case, Form>>,
    expected_form: impl Fn(Case) -> Form,
) -> Result<Vec<Row<Smt, Case, Form>>, CorpusRefusal<Case>> {
    let mut by_member = BTreeMap::new();
    for observation in observations {
        let member = observation.member;
        if !members.contains(&member) {
            return Err(CorpusRefusal::Unexpected(member));
        }
        if observation.form != expected_form(member) {
            return Err(CorpusRefusal::WrongForm(member));
        }
        if by_member.insert(member, observation).is_some() {
            return Err(CorpusRefusal::Duplicate(member));
        }
    }
    members
        .iter()
        .map(|member| {
            let observation = by_member
                .remove(member)
                .ok_or(CorpusRefusal::Missing(*member))?;
            let parity = if observation.authenticated {
                compare(
                    observation.smt.borrow(),
                    &observation.native,
                    &observation.domain,
                )
            } else {
                Parity::Failure
            };
            Ok(Row {
                observation,
                parity,
            })
        })
        .collect()
}

#[test]
#[trace("FSpec-TC-270", "FSpec-FR-355-AC-4", "FSpec-FR-355-AC-6")]
fn smt_runtime_parity_refuses_empty_and_uncovered_corpus() {
    let (descriptor, _) = cg::smt::linked_smt_engine("unused-cvc5".into(), None).unwrap();
    let forms = descriptor.obligation_forms();
    assert_eq!(check_manifest(forms, &[]), Err(CorpusRefusal::Empty));
    assert_eq!(
        check_manifest(forms, &MEMBERS[..MEMBERS.len() - 1]),
        Err(CorpusRefusal::Uncovered(ObligationForm::Induction))
    );
    assert_eq!(
        check_manifest(forms, &[Member::UniversalHolds, Member::UniversalHolds]),
        Err(CorpusRefusal::Duplicate(Member::UniversalHolds))
    );
    assert!(matches!(
        account(MEMBERS, Vec::<Observation>::new()),
        Err(CorpusRefusal::Missing(Member::DivisionHolds))
    ));
    check_manifest(forms, MEMBERS).expect("every registered obligation form has a case");
}

fn run_member(
    member: Member,
    descriptor: &BackendDescriptor,
    engines: &Engines,
    inspect_positive_division: impl FnOnce(&ValueTarget<'_>, &mut EvalContext<'_>),
) -> Observation {
    use super::scalar_smt_provider::{observe_division, observe_division_with, observe_universal};

    match member {
        Member::DivisionHolds => observe_division_with(
            member,
            descriptor,
            engines,
            "b: Int[1,3]",
            "a div b",
            inspect_positive_division,
        ),
        Member::DivisionRefutes => observe_division(
            member,
            descriptor,
            engines,
            "b: Int[0,3]",
            "if enabled and (b <= 0) then a div b else 0",
        ),
        Member::DivisionUnreached => observe_division(
            member,
            descriptor,
            engines,
            "b: Int[0,3]",
            "if enabled and (b < 0) then a div b else 0",
        ),
        Member::GuardedPartialControl => observe_division(
            member,
            descriptor,
            engines,
            "b: Int[0,3]",
            "if enabled and (b > 0) then a div b else 0",
        ),
        Member::UniversalHolds => observe_universal(member, descriptor, engines, "x >= -1"),
        Member::UniversalRefutes => observe_universal(member, descriptor, engines, "x >= 0"),
        Member::FrameInduction => {
            super::qsl4148_analyze_integration::observe_framed_induction(descriptor, engines)
        }
    }
}

#[derive(Debug)]
struct MutantCandidate {
    enabled: bool,
    native: ValueCheckVerdict,
    reproduced: Option<ReproducedViolation>,
}

struct WrongEncodingControl {
    claim: OccurrenceKey,
    canonical: ProcessRun,
    mutant: ProcessRun,
    candidates: Vec<MutantCandidate>,
}

fn observe_wrong_divisor_encoding(
    executable: &Path,
    target: &ValueTarget<'_>,
    exec: &mut EvalContext<'_>,
) -> Result<WrongEncodingControl, String> {
    let encoding = fsl_replay::SmtEncodingLimits::default();
    let query = fsl_replay::encode_scalar_smt_query(
        target,
        &encoding,
        &mut OutputAdmission::new(OutputAdmissionLimits {
            projected_nodes: 1_000_000,
        }),
        exec,
    )
    .map_err(|error| format!("the checked division query did not encode: {error:?}"))?;
    let text = std::str::from_utf8(query.bytes()).map_err(|error| error.to_string())?;
    let zero_divisor = "(= p1 0)";
    if text.matches(zero_divisor).count() != 1 {
        return Err(format!("expected one zero-divisor assertion in {text:?}"));
    }
    let wrong = text.replacen(zero_divisor, "(= p1 1)", 1);
    let limits = ProcessLimits {
        input_bytes: NonZeroUsize::new(1 << 20).unwrap(),
        wall_clock: Duration::from_secs(30),
        output_bytes: NonZeroUsize::new(1 << 20).unwrap(),
        memory_bytes: NonZeroU64::new(1 << 30),
    };
    let run = |stdin| {
        run_bounded_process(ProcessRequest {
            executable: executable.to_owned(),
            arguments: vec!["--lang=smt2".into()],
            stdin,
            limits,
            cancel: exec.bounds().cancel().clone(),
        })
        .map_err(|error| error.to_string())
    };
    let canonical = run(query.bytes().to_vec())?;
    let mutant = run(wrong.into_bytes())?;

    let expected = Violation {
        undefined: Some(UndefinedAt {
            locus: target.claim().clone(),
            reason: fsl_replay_base::outcome::label::kernel_undefined_reason(
                Undefined::DivisionByZero,
            ),
        }),
    };
    let mut candidates = Vec::new();
    // The copied query forces b = 1 and leaves enabled free. Check the
    // original occurrence on every assignment that could satisfy the mutant.
    for enabled in [false, true] {
        let assignment = [Value::Boolean(enabled), Value::Integer(Integer::one())];
        if !target.admits(&assignment) {
            return Err("the mutation's candidate is outside the checked domain".to_owned());
        }
        let native = target
            .evaluate(&assignment, exec)
            .map_err(|error| format!("native evaluation failed: {error:?}"))?;
        let reproduced = target
            .replay(&assignment, &expected, exec)
            .map_err(|error| format!("native replay failed: {error:?}"))?
            .map_err(|stop| format!("native replay stopped: {stop:?}"))?;
        candidates.push(MutantCandidate {
            enabled,
            native,
            reproduced,
        });
    }
    Ok(WrongEncodingControl {
        claim: target.claim().clone(),
        canonical,
        mutant,
        candidates,
    })
}

fn check_wrong_encoding(control: &WrongEncodingControl, original: &Row<AnalysisSettlement>) {
    assert_eq!(control.claim, original.observation.claim);
    assert_eq!(original.parity, Parity::Agreement(Disposition::Proved));
    for (process, expected) in [
        (&control.canonical, b"unsat\n".as_slice()),
        (&control.mutant, b"sat\n".as_slice()),
    ] {
        assert!(process.started);
        assert!(
            matches!(
                process.outcome,
                ProcessOutcome::Completed { success: true, .. }
            ),
            "{process:?}"
        );
        assert_eq!(process.stdout.as_deref(), Some(expected), "{process:?}");
    }
    assert_eq!(control.candidates.len(), 2);
    for (candidate, enabled) in control.candidates.iter().zip([false, true]) {
        assert_eq!(candidate.enabled, enabled);
        assert!(matches!(candidate.native, ValueCheckVerdict::Holds));
        assert!(candidate.reproduced.is_none());
    }
    eprintln!(
        "{:?} {:?}: wrong-encoding parity failure; registered={:?}; canonical stdout={:?}; mutant stdout={:?}; native b=1={:?}",
        original.observation.member, control.claim, smt_disposition(&original.observation.smt),
        control.canonical.stdout.as_deref().map(String::from_utf8_lossy),
        control.mutant.stdout.as_deref().map(String::from_utf8_lossy),
        control.candidates
    );
}

#[test]
#[ignore = "requires qualified cvc5 and hard process-group memory enforcement"]
#[trace(
    "FSpec-TC-270",
    "FSpec-FR-355-AC-1",
    "FSpec-FR-355-AC-2",
    "FSpec-FR-355-AC-3",
    "FSpec-FR-355-AC-4",
    "FSpec-FR-355-AC-5",
    "FSpec-FR-355-AC-6"
)]
fn real_cvc5_smt_runtime_parity_corpus() {
    let cvc5 = PathBuf::from(std::env::var_os("FILAMENT_CVC5_BIN").expect("set FILAMENT_CVC5_BIN"));
    let (descriptor, smt) = cg::smt::linked_smt_engine(cvc5.clone(), None).unwrap();
    check_manifest(descriptor.obligation_forms(), MEMBERS).unwrap();
    let mut engines = Engines::fsl().unwrap();
    engines.with(smt).unwrap();
    let mut wrong_encoding = None;
    let observations = MEMBERS
        .iter()
        .map(|member| {
            run_member(*member, &descriptor, &engines, |target, exec| {
                wrong_encoding = Some(observe_wrong_divisor_encoding(&cvc5, target, exec));
            })
        })
        .collect();
    let report = account(MEMBERS, observations).expect("one row per declared member");
    for row in &report {
        row.report();
    }
    let wrong_encoding = wrong_encoding
        .expect("the positive division was observed")
        .expect("both executions and the native confirmation returned evidence");
    check_wrong_encoding(&wrong_encoding, &report[0]);
    let partial = run_member(
        Member::GuardedPartialControl,
        &descriptor,
        &engines,
        |_, _| {},
    );
    let partial = account(&[Member::GuardedPartialControl], vec![partial]).unwrap();
    let [partial] = partial.as_slice() else {
        panic!("one partial control")
    };
    partial.report();
    assert!(partial.observation.authenticated);
    assert_eq!(
        smt_disposition(&partial.observation.smt),
        Some(Disposition::Proved)
    );
    assert_eq!(partial.parity, Parity::Failure);

    let expected = [
        Disposition::Proved,
        Disposition::Refuted,
        Disposition::Inconclusive,
        Disposition::Proved,
        Disposition::Refuted,
        Disposition::Proved,
    ];
    assert_eq!(report.len(), expected.len());
    for ((row, member), disposition) in report.iter().zip(MEMBERS).zip(expected) {
        assert_eq!(row.observation.member, *member);
        assert_eq!(
            row.parity,
            Parity::Agreement(disposition),
            "{:?}: {:?}",
            member,
            row.observation.claim
        );
    }
    let induction = &report[5].observation;
    let AnalysisSettlement::Terminal(smt) = &induction.smt else {
        panic!("the nine-state induction did not settle");
    };
    assert_eq!(
        smt.value().proof_basis(),
        Some(&ProofBasis::Inductive { depth: 1 })
    );
    assert_eq!(smt.value().certification(), Some(Certification::Certified));
    let NativeObservation::Exhaustion {
        exploration: Some(exploration),
        ..
    } = &induction.native
    else {
        panic!("the native route reports its exhaustive exploration");
    };
    assert!(exploration.product_states >= 9);
    assert!(exploration.product_edges > 0);

    let Row {
        observation: unreached,
        ..
    } = &report[2];
    let decisive = NativeObservation::Assignments(
        (0..unreached.domain.assignment_count().unwrap())
            .map(|_| Ok(ValueCheckVerdict::Holds))
            .collect(),
    );
    // DP-02 accounts for the mutated native leg against the same solver
    // settlement borrowed from the original agreement.
    let mutated = account(
        &[unreached.member],
        vec![Observation {
            member: unreached.member,
            claim: unreached.claim.clone(),
            form: unreached.form,
            domain: unreached.domain.clone(),
            smt: &unreached.smt,
            native: decisive,
            authenticated: unreached.authenticated,
        }],
    )
    .expect("one DP-02 mutation row");
    let [mutated] = mutated.as_slice() else {
        panic!("one DP-02 mutation result");
    };
    eprintln!("DP-02 with a decisive native leg");
    mutated.report();
    assert_eq!(mutated.parity, Parity::Failure);
    assert_eq!(mutated.observation.claim, unreached.claim);
    assert!(std::ptr::eq(mutated.observation.smt, &unreached.smt));
    assert_eq!(
        smt_disposition(mutated.observation.smt),
        Some(Disposition::Inconclusive)
    );
    assert_eq!(
        native_disposition(&mutated.observation.native, &mutated.observation.domain),
        Some(Disposition::Proved)
    );
    assert_eq!(
        report[2].parity,
        Parity::Agreement(Disposition::Inconclusive)
    );
}
