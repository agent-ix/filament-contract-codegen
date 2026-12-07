//! Source-backed scalar SMT provider integration fixtures for FR-058.

use filament_contract_codegen as cg;
use filament_exact::Cancel;
use filament_semantic_value::checking::{CheckMode, CheckingLimits};
use fsl_analyze::analyze::{
    AnalyzeLimits, BackendTool, DeadlineSupply, DispositionKind, Engine, Engines, Settlement,
    analyze_items,
};
use fsl_analyze::value_check::ValueRequest;
use fsl_foundation::budget::{OutputAdmission, OutputAdmissionLimits};
use fsl_foundation::{BackendId, RequestIndex, SourceIdentity};
use fsl_package::CheckedPackage;
use fsl_replay::value_check::ValueTarget;
use fsl_route::{
    BackendDescriptor, Candidate, ManifestMembers, ProviderOrigin, descriptor_from_manifest,
    routing::Disposition,
};
use ix_trace_rs::trace;
use std::{
    ffi::OsString,
    num::NonZeroU64,
    num::NonZeroUsize,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

fn checked_division_source(
    package: &str,
    body: &str,
) -> (
    CheckedPackage,
    filament_semantic_value::provenance::OccurrenceKey,
) {
    let package = checked_source(
        package,
        &format!("function quotient using v(a: Integer, b: Integer): Integer pure {{ {body} }}\n"),
    );
    let occurrence = division_claim(&package, "quotient");
    (package, occurrence)
}

fn checked_source(package: &str, declarations_source: &str) -> CheckedPackage {
    let text = format!(
        "language \"ix:native\" edition \"1-draft\";\n\
         profile v = \"filament.value.complete/v1\";\n\
         {declarations_source}"
    );
    let parsed = fsl_cst::parse(
        &fsl_cst::ParserContext::new(),
        SourceIdentity::new("qsl-3125", package),
        "division.native",
        text.as_bytes(),
        fsl_cst::Limits::default(),
    )
    .expect("the source checked division package parses");
    let unit = fsl_forms::build_unit(&parsed).expect("the division unit builds");
    let mut declarations = fsl_semantics::check::PackageDeclarations::assemble(
        parsed.source().reference().clone(),
        package.to_owned(),
        unit,
        fsl_semantics::model::intake::SelectedModels::default(),
        Vec::new(),
    )
    .expect("the division package declarations assemble");
    declarations.integer_division = Some(
        fsl_semantics::value::admit_integer_division(
            &[fsl_semantics::value::DefinitionRole::IntegerDivisionEuclidean.reference()],
            None,
        )
        .expect("the Euclidean integer division law is admitted"),
    );
    let graph = declarations
        .check(
            CheckMode::Kernel,
            CheckingLimits::default(),
            &fsl_eval::value::S6aRewardEvaluator,
        )
        .expect("the FSL source is checked into a package");
    CheckedPackage::link(graph)
}

fn division_claim(
    package: &CheckedPackage,
    owner: &str,
) -> filament_semantic_value::provenance::OccurrenceKey {
    let (occurrence, _) = package
        .graph()
        .requirements()
        .iter()
        .find(|(_, record)| {
            record.requirements().kind() == fsl_semantics::check::Capability::ValueValidity
                && record.owner() == Some(owner)
                && matches!(
                    record.requirements().extent(),
                    fsl_semantics::family::requirements::ClaimExtent::Unbounded(domains)
                        if domains.iter().count() == 2
                            && domains.iter().all(|(_, kind)| {
                                kind == fsl_replay::DomainKind::Integer
                            })
                )
        })
        .expect("the named DIV-14 value requirement has two unbounded Integer parameters");
    occurrence.clone()
}

fn selected_target<'a>(
    package: &'a CheckedPackage,
    owner: &str,
    occurrence: &filament_semantic_value::provenance::OccurrenceKey,
) -> ValueTarget<'a> {
    ValueTarget::select(package, owner, occurrence)
        .expect("the exact source occurrence selects its value target")
}

fn analyze_output_admission() -> OutputAdmission {
    let limits = AnalyzeLimits::published(DeadlineSupply::Unbounded);
    OutputAdmission::new(OutputAdmissionLimits {
        work_units: limits.accounting.work_units,
        output_bytes: limits.emit.output_bytes,
    })
}

const SCALAR_BACKEND: &str = "qsl3125-scalar-smt";

fn scalar_provider_descriptor() -> BackendDescriptor {
    descriptor_from_manifest(
        Candidate::new(BackendId::new(SCALAR_BACKEND)),
        ProviderOrigin::Linked,
        [(Some("value-validity"), Some("unbounded"))],
        ManifestMembers {
            domains: Some(&["integer"]),
            fairness_kinds: None,
            evidence_kinds: None,
            memory_models: None,
            reductions: None,
        },
    )
    .expect("the scalar SMT descriptor is valid")
}

fn negotiate_scalar_disposition(
    package: &CheckedPackage,
    occurrence: &filament_semantic_value::provenance::OccurrenceKey,
) -> Disposition {
    let request = scalar_request(package, occurrence);
    match cg::negotiate_item(&[scalar_codegen_descriptor(cg::Mode::Unbounded)], &request)
        .expect("the exact source-backed request is negotiated")
    {
        cg::Disposition::Supported { backend } => {
            Disposition::Supported(Candidate::new(BackendId::new(backend)))
        }
        other => panic!("the registered scalar provider must negotiate the DIV-14 item: {other:?}"),
    }
}

fn scalar_request(
    package: &CheckedPackage,
    occurrence: &filament_semantic_value::provenance::OccurrenceKey,
) -> cg::RequestItem {
    let requirement = package
        .graph()
        .requirements()
        .get(occurrence)
        .expect("the checked package retains the selected division requirement");
    let fsl_semantics::family::requirements::ClaimExtent::Unbounded(unbounded) =
        requirement.requirements().extent()
    else {
        panic!("the selected division requirement has unbounded parameters");
    };
    cg::RequestItem {
        kind: cg::RequestedKind::Known(cg::CapabilityKind::ValueValidity),
        extent: Some(cg::ExtentClassification {
            extent: cg::Mode::Unbounded,
            finite_bound_available: false,
            domains: unbounded
                .iter()
                .map(|(domain, kind)| cg::ExtentDomain {
                    domain: domain.clone(),
                    kind,
                })
                .collect(),
            bounds: Vec::new(),
        }),
        named_backend: None,
        candidates: cg::Candidates::Set(vec![cg::Candidate {
            identity: SCALAR_BACKEND.to_owned(),
        }]),
        kani_form: None,
        requirements: cg::ItemRequirements::default(),
    }
}

fn scalar_codegen_descriptor(mode: cg::Mode) -> cg::BackendDescriptor {
    cg::BackendDescriptor {
        identity: SCALAR_BACKEND.to_owned(),
        advertised: vec![(cg::CapabilityKind::ValueValidity, mode)],
        origin: cg::ProviderOrigin::Linked,
        domains: Some(std::collections::BTreeSet::from([
            fsl_replay::DomainKind::Integer,
        ])),
        bounds: None,
        profile: Default::default(),
    }
}

#[trace("FR-058-AC-5")]
#[test]
fn one_below_sat_model_funding_preserves_failure_after_solver_launch() {
    let mut lower = 0_u64;
    let mut upper = 1_u64 << 20;
    const PACKAGE: &str = "qsl-3125-model-budget";
    let (upper_result, upper_capture) = run_single_item_with_output_limit(PACKAGE, upper);
    assert!(
        upper_capture.iter().any(|bytes| !bytes.is_empty()),
        "the high bound reaches the configured SAT runner"
    );
    assert!(
        upper_result.is_ok(),
        "the high bound admits model settlement"
    );

    while upper - lower > 1 {
        let middle = lower + (upper - lower) / 2;
        let (_, captured) = run_single_item_with_output_limit(PACKAGE, middle);
        if captured.iter().any(|bytes| !bytes.is_empty()) {
            upper = middle;
        } else {
            lower = middle;
        }
    }

    let (first_result, first_capture) = run_single_item_with_output_limit(PACKAGE, upper);
    assert!(first_capture.iter().any(|bytes| !bytes.is_empty()));
    let first_refusal =
        first_result.expect_err("the model allocation exceeds the first launch budget");
    let (first_limit, consumed, requested) = match first_refusal {
        fsl_analyze::analyze::AnalyzeRefusal::ProviderOutputAdmission(
            fsl_foundation::budget::OutputAdmissionFailure::OutputBytes {
                limit,
                consumed,
                requested,
            },
        ) => (limit, consumed, requested),
        refusal => panic!("SAT model preparation preserves its typed funding failure: {refusal:?}"),
    };
    assert_eq!(first_limit, upper);
    assert_eq!(consumed, first_limit);
    assert!(requested > 0);

    let one_below = consumed + requested - 1;
    let (second_result, second_capture) = run_single_item_with_output_limit(PACKAGE, one_below);
    assert!(second_capture.iter().any(|bytes| !bytes.is_empty()));
    let second_refusal = second_result.expect_err("one byte below model funding must refuse");
    assert!(matches!(
        second_refusal,
        fsl_analyze::analyze::AnalyzeRefusal::ProviderOutputAdmission(
            fsl_foundation::budget::OutputAdmissionFailure::OutputBytes {
                limit,
                consumed: actual_consumed,
                requested: actual_requested,
            }
        ) if limit == one_below
            && actual_consumed == consumed
            && actual_requested == requested
    ));
}

#[trace("FR-058-AC-1")]
#[test]
fn div14_holding_and_mutated_divisor_are_source_checked_targets() {
    let (holding_package, holding_claim) =
        checked_division_source("qsl-3125-div14-holds", "if b != 0 then a div b else 0");
    let holding = selected_target(&holding_package, "quotient", &holding_claim);
    assert_eq!(holding.claim(), &holding_claim);
    assert!(matches!(
        negotiate_scalar_disposition(&holding_package, &holding_claim),
        Disposition::Supported(_)
    ));

    let (mutated_package, mutated_claim) =
        checked_division_source("qsl-3125-div14-mutated", "if b == 0 then a div b else 0");
    let mutated = selected_target(&mutated_package, "quotient", &mutated_claim);
    assert_eq!(mutated.claim(), &mutated_claim);
    assert!(matches!(
        negotiate_scalar_disposition(&mutated_package, &mutated_claim),
        Disposition::Supported(_)
    ));
    assert_ne!(holding.claim(), mutated.claim());
}

#[trace("FR-058-AC-2")]
#[test]
fn div14_without_a_registered_scalar_provider_stays_unsupported() {
    let (package, occurrence) = checked_division_source(
        "qsl-3125-div14-no-provider",
        "if b != 0 then a div b else 0",
    );
    let target = selected_target(&package, "quotient", &occurrence);
    let disposition = cg::negotiate_item(
        &[],
        &cg::RequestItem {
            kind: cg::RequestedKind::Known(cg::CapabilityKind::ValueValidity),
            extent: Some(cg::ExtentClassification {
                extent: cg::Mode::Unbounded,
                finite_bound_available: false,
                domains: Vec::new(),
                bounds: Vec::new(),
            }),
            named_backend: None,
            candidates: cg::Candidates::Set(Vec::new()),
            kani_form: None,
            requirements: cg::ItemRequirements::default(),
        },
    )
    .expect("Codegen negotiates the request with no registered SMT provider");
    let fsl_disposition = match disposition {
        cg::Disposition::Unsupported { .. } => Disposition::Unsupported,
        other => panic!("no scalar provider must remain unsupported: {other:?}"),
    };
    let item = fsl_analyze::analyze::value_item(
        RequestIndex::new(0),
        &package,
        &occurrence,
        Ok(ValueRequest {
            target,
            max_cases: None,
            reported: None,
        }),
    )
    .disposed(fsl_disposition, None);
    let mut output_admission = analyze_output_admission();
    let records = analyze_items(
        &Engines::default(),
        vec![item],
        &Cancel::new(),
        fsl_replay::CertificationPolicy::AdmitAny,
        &mut output_admission,
    )
    .expect("unsupported provider accounting is admitted");
    let Settlement::Disposed(disposed) = &records[0].settlement else {
        panic!("missing scalar provider must not invent a solver result");
    };
    assert_eq!(disposed.kind, DispositionKind::Unsupported);
    assert!(records[0].terminal().is_none());
}

#[trace("FR-058-AC-2")]
#[test]
fn bounded_only_candidate_keeps_requires_bound_for_unbounded_integer() {
    let (package, occurrence) =
        checked_division_source("qsl-3125-bounded-only", "if b != 0 then a div b else 0");
    assert!(matches!(
        cg::negotiate_item(
            &[scalar_codegen_descriptor(cg::Mode::Bounded)],
            &scalar_request(&package, &occurrence)
        )
        .expect("the bounded-only negotiation is valid"),
        cg::Disposition::RequiresBound { .. }
    ));
}

fn run_with_real_cvc5(body: &str, package_name: &str) -> fsl_analyze::analyze::AnalyzeRecord {
    let executable = std::env::var_os("CVC5_BIN")
        .map(PathBuf::from)
        .expect("real scalar SMT qualification requires CVC5_BIN");
    assert!(
        executable.is_absolute(),
        "CVC5_BIN must be an absolute path"
    );
    let (package, occurrence) = checked_division_source(package_name, body);
    let target = selected_target(&package, "quotient", &occurrence);
    let disposition = negotiate_scalar_disposition(&package, &occurrence);
    let item = fsl_analyze::analyze::value_item(
        RequestIndex::new(0),
        &package,
        &occurrence,
        Ok(ValueRequest {
            target,
            max_cases: None,
            reported: None,
        }),
    )
    .disposed(disposition, None);
    let provider = cg::smt::scalar::ScalarSmtProvider::new(
        cg::smt::scalar::ScalarSmtSolverSelection {
            executable,
            arguments: ["--lang=smt2", "--produce-models", "--dump-models"]
                .into_iter()
                .map(OsString::from)
                .collect(),
        },
        None,
        cg::smt::ProcessLimits {
            input_bytes: NonZeroUsize::new(1 << 20).expect("input bound is positive"),
            wall_clock: Duration::from_secs(30),
            output_bytes: NonZeroUsize::new(1 << 20).expect("output bound is positive"),
            memory_bytes: None,
        },
        fsl_replay::SmtEncodingLimits::default(),
    );
    let engine = Engine::external(
        scalar_provider_descriptor(),
        BackendTool::new("qsl3125", "real-cvc5-scalar")
            .expect("the linked provider tool identity is valid"),
        Box::new(provider),
    )
    .expect("the FSL engine registers the linked scalar provider");
    let mut engines = Engines::default();
    engines
        .with(engine)
        .expect("the scalar provider backend identity is unique");
    let mut output_admission = analyze_output_admission();
    analyze_items(
        &engines,
        vec![item],
        &Cancel::new(),
        fsl_replay::CertificationPolicy::AdmitAny,
        &mut output_admission,
    )
    .expect("the provider result settles through FSL")
    .remove(0)
}

#[derive(Clone, Debug)]
struct CapturedQuery {
    path: PathBuf,
}

fn capture_path(role: &str) -> PathBuf {
    static NEXT_CAPTURE: AtomicU64 = AtomicU64::new(0);
    let serial = NEXT_CAPTURE.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "qsl3125-scalar-{}-{role}-{serial}.smt2",
        std::process::id()
    ))
}

fn shell_solver(
    role: &str,
    output: &[u8],
    captured: &Arc<Mutex<Vec<CapturedQuery>>>,
) -> cg::smt::scalar::ScalarSmtSolverSelection {
    let path = capture_path(role);
    captured
        .lock()
        .expect("capture log lock is not poisoned")
        .push(CapturedQuery { path: path.clone() });
    cg::smt::scalar::ScalarSmtSolverSelection {
        executable: PathBuf::from("/bin/sh"),
        arguments: [
            "-c",
            "cat >> \"$1\"; printf '\\n--qsl3125-run--\\n' >> \"$1\"; printf '%s' \"$2\"",
            "fake-scalar-solver",
        ]
        .into_iter()
        .map(OsString::from)
        .chain([
            path.into_os_string(),
            OsString::from(String::from_utf8_lossy(output).into_owned()),
        ])
        .collect(),
    }
}

fn run_with_fake_solver(
    body: &str,
    package_name: &str,
    primary_stdout: &[u8],
    z3_stdout: Option<&[u8]>,
) -> (
    Vec<fsl_analyze::analyze::AnalyzeRecord>,
    Arc<Mutex<Vec<CapturedQuery>>>,
) {
    run_fake_source(
        &format!("function quotient using v(a: Integer, b: Integer): Integer pure {{ {body} }}\n"),
        package_name,
        &["quotient"],
        primary_stdout,
        z3_stdout,
        fsl_replay::CertificationPolicy::AdmitAny,
    )
}

fn run_fake_source(
    declarations: &str,
    package_name: &str,
    owners: &[&str],
    primary_stdout: &[u8],
    z3_stdout: Option<&[u8]>,
    certification: fsl_replay::CertificationPolicy,
) -> (
    Vec<fsl_analyze::analyze::AnalyzeRecord>,
    Arc<Mutex<Vec<CapturedQuery>>>,
) {
    let package = checked_source(package_name, declarations);
    let items = owners
        .iter()
        .enumerate()
        .map(|(index, owner)| {
            let occurrence = division_claim(&package, owner);
            let target = selected_target(&package, owner, &occurrence);
            let disposition = negotiate_scalar_disposition(&package, &occurrence);
            fsl_analyze::analyze::value_item(
                RequestIndex::new(index),
                &package,
                &occurrence,
                Ok(ValueRequest {
                    target,
                    max_cases: None,
                    reported: None,
                }),
            )
            .disposed(disposition, None)
        })
        .collect::<Vec<_>>();
    let captured = Arc::new(Mutex::new(Vec::new()));
    let primary = shell_solver(
        &format!("{package_name}-primary"),
        primary_stdout,
        &captured,
    );
    let z3 = z3_stdout.map(|stdout| shell_solver(&format!("{package_name}-z3"), stdout, &captured));
    let records = run_provider_for_items(items, primary, z3, certification);
    (records, captured)
}

fn run_provider_for_items<'a>(
    items: Vec<fsl_analyze::analyze::AnalyzeItem<'a>>,
    primary: cg::smt::scalar::ScalarSmtSolverSelection,
    z3: Option<cg::smt::scalar::ScalarSmtSolverSelection>,
    certification: fsl_replay::CertificationPolicy,
) -> Vec<fsl_analyze::analyze::AnalyzeRecord> {
    let provider = cg::smt::scalar::ScalarSmtProvider::new(
        primary,
        z3,
        cg::smt::ProcessLimits {
            input_bytes: NonZeroUsize::new(1 << 20).expect("input bound is positive"),
            wall_clock: Duration::from_secs(2),
            output_bytes: NonZeroUsize::new(1 << 20).expect("output bound is positive"),
            memory_bytes: None,
        },
        fsl_replay::SmtEncodingLimits::default(),
    );
    let engine = Engine::external(
        scalar_provider_descriptor(),
        BackendTool::new("qsl3125", "fake-scalar-solver")
            .expect("the linked provider tool identity is valid"),
        Box::new(provider),
    )
    .expect("the FSL engine registers the linked scalar provider");
    let mut engines = Engines::default();
    engines
        .with(engine)
        .expect("the scalar provider backend identity is unique");
    let mut output_admission = analyze_output_admission();
    let records = analyze_items(
        &engines,
        items,
        &Cancel::new(),
        certification,
        &mut output_admission,
    )
    .expect("the fake solver result settles through the production scalar provider");
    records
}

fn run_single_item_with_output_limit(
    package_name: &str,
    output_limit: u64,
) -> (
    Result<Vec<fsl_analyze::analyze::AnalyzeRecord>, fsl_analyze::analyze::AnalyzeRefusal>,
    Vec<Vec<u8>>,
) {
    let (package, occurrence) =
        checked_division_source(package_name, "if b == 0 then a div b else 0");
    let target = selected_target(&package, "quotient", &occurrence);
    let item = fsl_analyze::analyze::value_item(
        RequestIndex::new(0),
        &package,
        &occurrence,
        Ok(ValueRequest {
            target,
            max_cases: None,
            reported: None,
        }),
    )
    .disposed(negotiate_scalar_disposition(&package, &occurrence), None);
    let captured = Arc::new(Mutex::new(Vec::new()));
    let provider = cg::smt::scalar::ScalarSmtProvider::new(
        shell_solver(
            "model-budget-primary",
            b"sat\n((p1 0) (p0 1267650600228229401496703205377))\n",
            &captured,
        ),
        None,
        cg::smt::ProcessLimits {
            input_bytes: NonZeroUsize::new(1 << 20).expect("input bound is positive"),
            wall_clock: Duration::from_secs(2),
            output_bytes: NonZeroUsize::new(1 << 20).expect("output bound is positive"),
            memory_bytes: None,
        },
        fsl_replay::SmtEncodingLimits::default(),
    );
    let engine = Engine::external(
        scalar_provider_descriptor(),
        BackendTool::new("qsl3125", "model-budget-solver")
            .expect("the linked provider tool identity is valid"),
        Box::new(PrechargedScalarProvider { inner: provider }),
    )
    .expect("the FSL engine registers the linked scalar provider");
    let mut engines = Engines::default();
    engines
        .with(engine)
        .expect("the scalar provider backend identity is unique");
    let mut output_admission = OutputAdmission::new(OutputAdmissionLimits {
        work_units: 1_000_000,
        output_bytes: output_limit,
    });
    let result = analyze_items(
        &engines,
        vec![item],
        &Cancel::new(),
        fsl_replay::CertificationPolicy::AdmitAny,
        &mut output_admission,
    );
    (result, captured_bytes(&captured_paths(&captured)))
}

fn captured_paths(captured: &Arc<Mutex<Vec<CapturedQuery>>>) -> Vec<PathBuf> {
    captured
        .lock()
        .expect("capture log lock is not poisoned")
        .iter()
        .map(|query| query.path.clone())
        .collect()
}

fn captured_bytes(paths: &[PathBuf]) -> Vec<Vec<u8>> {
    paths
        .iter()
        .map(|path| {
            let bytes = if path.exists() {
                let bytes = std::fs::read(path).expect("fake runner captured its stdin");
                std::fs::remove_file(path).expect("captured query file is removed");
                bytes
            } else {
                Vec::new()
            };
            bytes
        })
        .collect()
}

fn first_captured_query(bytes: &[u8]) -> &[u8] {
    const MARKER: &[u8] = b"\n--qsl3125-run--\n";
    let end = bytes
        .windows(MARKER.len())
        .position(|window| window == MARKER)
        .expect("the fake solver appended its invocation marker");
    &bytes[..end]
}

struct ScalarAssociationProbe {
    observed: Arc<Mutex<Option<(Vec<u8>, bool, bool)>>>,
}

struct ScalarSettlementProbe {
    stdout: Vec<u8>,
    settlement: Arc<Mutex<Option<fsl_analyze::provider::ScalarQuerySettlement>>>,
    captured: Arc<Mutex<Vec<CapturedQuery>>>,
}

struct PrechargedScalarProvider {
    inner: cg::smt::scalar::ScalarSmtProvider,
}

impl fsl_analyze::provider::ExternalProvider for PrechargedScalarProvider {
    fn settle(
        &self,
        request: &fsl_analyze::provider::ProviderRequest<'_>,
        cancel: &Cancel,
        output_admission: &mut OutputAdmission,
    ) -> Result<
        Vec<fsl_analyze::provider::ProviderAnswer>,
        fsl_foundation::budget::OutputAdmissionFailure,
    > {
        output_admission.admit_output_materialization(1)?;
        fsl_analyze::provider::ExternalProvider::settle(
            &self.inner,
            request,
            cancel,
            output_admission,
        )
    }
}

struct ScalarSettlementEvidence<'selection, 'request> {
    primary: cg::smt::scalar::ScalarSmtExecution<'selection, 'request>,
}

impl fsl_analyze::provider::ScalarSmtExecutionEvidence for ScalarSettlementEvidence<'_, '_> {
    fn primary(&self) -> &dyn fsl_analyze::provider::ScalarSmtInvocationEvidence {
        &self.primary
    }

    fn z3(&self) -> Option<&dyn fsl_analyze::provider::ScalarSmtInvocationEvidence> {
        None
    }
}

impl fsl_analyze::provider::ExternalProvider for ScalarSettlementProbe {
    fn settle(
        &self,
        request: &fsl_analyze::provider::ProviderRequest<'_>,
        cancel: &Cancel,
        output_admission: &mut OutputAdmission,
    ) -> Result<
        Vec<fsl_analyze::provider::ProviderAnswer>,
        fsl_foundation::budget::OutputAdmissionFailure,
    > {
        let Some(item) = request.items().first() else {
            return Ok(Vec::new());
        };
        let selection = match cg::smt::scalar::prepare_scalar_query(
            request,
            item.index(),
            &fsl_replay::SmtEncodingLimits::default(),
            output_admission,
            cancel,
        ) {
            Ok(selection) => selection,
            Err(_) => return Ok(Vec::new()),
        };
        let provider_selection = *selection.provider_selection();
        let query = selection.fsl_query().clone();
        let executable = shell_solver("settlement-probe", &self.stdout, &self.captured);
        let execution = cg::smt::scalar::run_scalar_query(
            selection,
            fsl_analyze::provider::ScalarSmtInvocationRole::Primary,
            executable.executable,
            executable.arguments,
            cg::smt::ProcessLimits {
                input_bytes: NonZeroUsize::new(1 << 20).expect("input bound is positive"),
                wall_clock: Duration::from_secs(2),
                output_bytes: NonZeroUsize::new(1 << 20).expect("output bound is positive"),
                memory_bytes: None,
            },
            cancel.clone(),
        )
        .expect("the bounded settlement probe solver completes");
        let evidence = ScalarSettlementEvidence { primary: execution };
        let settlement = fsl_analyze::provider::settle_scalar_smt_query(
            &provider_selection,
            &query,
            &evidence,
            output_admission,
            cancel,
        )?;
        *self
            .settlement
            .lock()
            .expect("settlement log lock is not poisoned") = Some(settlement);
        Ok(Vec::new())
    }
}

impl fsl_analyze::provider::ExternalProvider for ScalarAssociationProbe {
    fn settle(
        &self,
        request: &fsl_analyze::provider::ProviderRequest<'_>,
        cancel: &Cancel,
        output_admission: &mut OutputAdmission,
    ) -> Result<
        Vec<fsl_analyze::provider::ProviderAnswer>,
        fsl_foundation::budget::OutputAdmissionFailure,
    > {
        let first = cg::smt::scalar::prepare_scalar_query(
            request,
            request.items()[0].index(),
            &fsl_replay::SmtEncodingLimits::default(),
            output_admission,
            cancel,
        );
        let second = cg::smt::scalar::prepare_scalar_query(
            request,
            request.items()[1].index(),
            &fsl_replay::SmtEncodingLimits::default(),
            output_admission,
            cancel,
        );
        let (Ok(first), Ok(second)) = (first, second) else {
            return Ok(Vec::new());
        };
        let same_bytes = first.fsl_query().bytes() == second.fsl_query().bytes();
        let substitution_refused = fsl_analyze::provider::scalar_smt_invocation(
            first.provider_selection(),
            second.fsl_query(),
            NonZeroU64::new(1).expect("attempt is nonzero"),
            fsl_analyze::provider::ScalarSmtInvocationRole::Primary,
        )
        .is_err();
        *self.observed.lock().expect("probe lock is not poisoned") = Some((
            first.fsl_query().bytes().to_vec(),
            same_bytes,
            substitution_refused,
        ));
        Ok(request
            .items()
            .iter()
            .map(|item| {
                fsl_analyze::provider::ProviderAnswer::new(
                    item.index(),
                    fsl_analyze::provider::ProviderVerdict::Unknown,
                )
                .expect("the authenticated request index creates an answer")
            })
            .collect::<Vec<_>>())
    }
}

fn probe_same_byte_association(package_name: &str, declarations: &str) -> (Vec<u8>, bool, bool) {
    let package = checked_source(package_name, declarations);
    let items = ["quotient", "quotient_copy"]
        .into_iter()
        .enumerate()
        .map(|(index, owner)| {
            let occurrence = division_claim(&package, owner);
            let target = selected_target(&package, owner, &occurrence);
            fsl_analyze::analyze::value_item(
                RequestIndex::new(index),
                &package,
                &occurrence,
                Ok(ValueRequest {
                    target,
                    max_cases: None,
                    reported: None,
                }),
            )
            .disposed(negotiate_scalar_disposition(&package, &occurrence), None)
        })
        .collect::<Vec<_>>();
    let observed = Arc::new(Mutex::new(None));
    let engine = Engine::external(
        scalar_provider_descriptor(),
        BackendTool::new("qsl3125", "scalar-association-probe")
            .expect("the linked provider tool identity is valid"),
        Box::new(ScalarAssociationProbe {
            observed: Arc::clone(&observed),
        }),
    )
    .expect("the FSL engine registers the association probe");
    let mut engines = Engines::default();
    engines
        .with(engine)
        .expect("the probe backend identity is unique");
    let mut output_admission = analyze_output_admission();
    let _records = analyze_items(
        &engines,
        items,
        &Cancel::new(),
        fsl_replay::CertificationPolicy::AdmitAny,
        &mut output_admission,
    )
    .expect("the bounded selection probe settles");
    let result = observed
        .lock()
        .expect("probe lock is not poisoned")
        .take()
        .expect("the two exact provider items were selected");
    result
}

fn probe_scalar_model_settlement(
    package_name: &str,
    stdout: &[u8],
) -> (
    fsl_analyze::provider::ScalarQuerySettlement,
    Arc<Mutex<Vec<CapturedQuery>>>,
) {
    let (package, occurrence) =
        checked_division_source(package_name, "if b == 0 then a div b else 0");
    let target = selected_target(&package, "quotient", &occurrence);
    let item = fsl_analyze::analyze::value_item(
        RequestIndex::new(0),
        &package,
        &occurrence,
        Ok(ValueRequest {
            target,
            max_cases: None,
            reported: None,
        }),
    )
    .disposed(negotiate_scalar_disposition(&package, &occurrence), None);
    let settlement = Arc::new(Mutex::new(None));
    let captured = Arc::new(Mutex::new(Vec::new()));
    let engine = Engine::external(
        scalar_provider_descriptor(),
        BackendTool::new("qsl3125", "scalar-settlement-probe")
            .expect("the linked provider tool identity is valid"),
        Box::new(ScalarSettlementProbe {
            stdout: stdout.to_vec(),
            settlement: Arc::clone(&settlement),
            captured: Arc::clone(&captured),
        }),
    )
    .expect("the FSL engine registers the scalar settlement probe");
    let mut engines = Engines::default();
    engines
        .with(engine)
        .expect("the settlement probe backend identity is unique");
    let mut output_admission = analyze_output_admission();
    let _records = analyze_items(
        &engines,
        vec![item],
        &Cancel::new(),
        fsl_replay::CertificationPolicy::AdmitAny,
        &mut output_admission,
    )
    .expect("the provider captures typed FSL settlement evidence");
    let result = settlement
        .lock()
        .expect("settlement log lock is not poisoned")
        .take()
        .expect("the SAT solver reached scalar FSL settlement");
    (result, captured)
}

#[trace("FR-058-AC-1")]
#[ignore = "requires the real cvc5 binary through CVC5_BIN on Titan"]
#[test]
fn real_cvc5_div14_holding_and_mutated_divisor_settle_through_fsl_replay() {
    let holding = run_with_real_cvc5(
        "if b != 0 then a div b else 0",
        "qsl-3125-div14-real-holding",
    );
    assert!(matches!(
        holding.terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Proved { .. })
    ));

    let mutated = run_with_real_cvc5(
        "if b == 0 then a div b else 0",
        "qsl-3125-div14-real-mutated",
    );
    assert!(matches!(
        mutated.terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Refuted)
    ));
}

#[trace("FR-058-AC-3")]
#[test]
fn same_byte_claims_keep_their_fsl_selection_and_exact_runner_stdin() {
    let declarations = "\
        function quotient using v(a: Integer, b: Integer): Integer pure { if b != 0 then a div b else 0 }\n\
        function quotient_copy using v(a: Integer, b: Integer): Integer pure { if b != 0 then a div b else 0 }\n";
    let (expected_query, same_bytes, substitution_refused) =
        probe_same_byte_association("qsl-3125-same-byte-bindings", declarations);
    assert!(same_bytes);
    assert!(substitution_refused);
    let (records, captured) = run_fake_source(
        declarations,
        "qsl-3125-same-byte-bindings",
        &["quotient", "quotient_copy"],
        b"unsat\n",
        None,
        fsl_replay::CertificationPolicy::AdmitAny,
    );
    assert_eq!(records.len(), 2);
    assert!(records.iter().all(|record| matches!(
        record.terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Proved { .. })
    )));
    let paths = captured_paths(&captured);
    assert_eq!(paths.len(), 1);
    let bytes = captured_bytes(&paths).remove(0);
    let marker = b"\n--qsl3125-run--\n";
    let mut expected_twice = expected_query.clone();
    expected_twice.extend_from_slice(marker);
    expected_twice.extend_from_slice(&expected_query);
    expected_twice.extend_from_slice(marker);
    assert_eq!(
        bytes, expected_twice,
        "both invocations receive FSL's exact bytes"
    );
}

#[trace("FR-058-AC-2")]
#[test]
fn nonlinear_item_is_unsupported_without_shifting_the_supported_target() {
    let declarations = "\
        function nonlinear using v(a: Integer, b: Integer): Integer pure { a * b }\n\
        function divided_guard using v(a: Integer, b: Integer): Integer pure { if a div b > 0 then a div b else 0 }\n\
        function bounded_result using v(a: Integer, b: Integer): Int[0, 10] pure { if b != 0 then a div b else 0 }\n\
        function quotient using v(a: Integer, b: Integer): Integer pure { if b != 0 then a div b else 0 }\n";
    let (records, captured) = run_fake_source(
        declarations,
        "qsl-3125-fragment-accounting",
        &["nonlinear", "divided_guard", "bounded_result", "quotient"],
        b"unsat\n",
        None,
        fsl_replay::CertificationPolicy::AdmitAny,
    );
    assert_eq!(records.len(), 4);
    assert!(records[..3].iter().all(|record| matches!(
        record.terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Unsupported(_))
    )));
    assert!(matches!(
        records[3].terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Proved { .. })
    ));
    let paths = captured_paths(&captured);
    assert_eq!(paths.len(), 1);
    let bytes = captured_bytes(&paths).remove(0);
    assert_eq!(
        String::from_utf8_lossy(&bytes)
            .matches("--qsl3125-run--")
            .count(),
        1
    );
}

#[trace("FR-058-AC-2")]
#[test]
fn source_guard_above_two_to_the_hundred_remains_in_the_query() {
    const LARGE_GUARD: &str = "1267650600228229401496703205377";
    let body = format!("if b > {LARGE_GUARD} then a div b else 0");
    let (records, captured) = run_with_fake_solver(&body, "qsl-3125-large-guard", b"unsat\n", None);
    assert!(matches!(
        records[0].terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Proved { .. })
    ));
    let bytes = captured_bytes(&captured_paths(&captured)).remove(0);
    assert!(String::from_utf8_lossy(&bytes).contains(LARGE_GUARD));
}

#[trace("FR-058-AC-4")]
#[test]
fn large_reordered_model_replays_and_nonreproducing_model_stays_inconclusive() {
    let (package, occurrence) = checked_division_source(
        "qsl-3125-reordered-large-model",
        "if b == 0 then a div b else 0",
    );
    let target = selected_target(&package, "quotient", &occurrence);
    let item = fsl_analyze::analyze::value_item(
        RequestIndex::new(0),
        &package,
        &occurrence,
        Ok(ValueRequest {
            target,
            max_cases: None,
            reported: None,
        }),
    )
    .disposed(negotiate_scalar_disposition(&package, &occurrence), None);
    let refuted_capture = Arc::new(Mutex::new(Vec::new()));
    let refuted = run_provider_for_items(
        vec![item],
        shell_solver(
            "reordered-large-model",
            b"sat\n((p1 0) (p0 1267650600228229401496703205377))\n",
            &refuted_capture,
        ),
        None,
        fsl_replay::CertificationPolicy::AdmitAny,
    );
    assert!(matches!(
        refuted[0].terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Refuted)
    ));
    let counterexample = refuted[0]
        .value_check
        .as_deref()
        .expect("the genuine provider result retains its reproduced assignment");
    assert_eq!(refuted[0].claim.as_ref(), Some(&counterexample.claim));
    let [
        fsl_replay::Value::Integer(numerator),
        fsl_replay::Value::Integer(divisor),
    ] = counterexample.reproduced.assignment()
    else {
        panic!("the scalar model retains two exact integer assignments");
    };
    assert_eq!(numerator.to_string(), "1267650600228229401496703205377");
    assert_eq!(divisor.to_string(), "0");
    let replay_target = ValueTarget::select(
        &package,
        "quotient",
        refuted[0]
            .claim
            .as_ref()
            .expect("the original selected claim is retained"),
    )
    .expect("the retained claim selects without a solver provider");
    let replayed = replay_target
        .replay(
            counterexample.reproduced.assignment(),
            counterexample.reproduced.violation(),
            &Cancel::new(),
        )
        .expect("saved FSL assignment and violation replay offline");
    assert!(replayed.is_some_and(|found| {
        let same_assignment = match (found.assignment(), counterexample.reproduced.assignment()) {
            (
                [
                    fsl_replay::Value::Integer(found_numerator),
                    fsl_replay::Value::Integer(found_divisor),
                ],
                [
                    fsl_replay::Value::Integer(expected_numerator),
                    fsl_replay::Value::Integer(expected_divisor),
                ],
            ) => found_numerator == expected_numerator && found_divisor == expected_divisor,
            _ => false,
        };
        same_assignment && found.violation() == counterexample.reproduced.violation()
    }));
    let _ = captured_bytes(&captured_paths(&refuted_capture));

    let (holding, holding_capture) = run_with_fake_solver(
        "if b == 0 then a div b else 0",
        "qsl-3125-replay-holds",
        b"sat\n((p0 7) (p1 2))\n",
        None,
    );
    assert!(matches!(
        holding[0].terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Inconclusive(_))
    ));
    let _ = captured_bytes(&captured_paths(&holding_capture));
}

#[trace("FR-058-AC-4")]
#[test]
fn missing_nonintegral_and_duplicate_models_remain_inconclusive_through_provider() {
    let cases = [
        (
            "sat\n",
            fsl_analyze::provider::ScalarSmtModelFailure::MissingModel,
        ),
        (
            "sat\n((p0 7/2) (p1 0))\n",
            fsl_analyze::provider::ScalarSmtModelFailure::NonIntegralValue,
        ),
        (
            "sat\n((p0 7) (p0 8) (p1 0))\n",
            fsl_analyze::provider::ScalarSmtModelFailure::DuplicateParameter,
        ),
    ];
    for (case, (stdout, expected)) in cases.into_iter().enumerate() {
        let package_name = format!("qsl-3125-model-control-{case}");
        let (settlement, captured) =
            probe_scalar_model_settlement(&package_name, stdout.as_bytes());
        assert!(matches!(
            settlement,
            fsl_analyze::provider::ScalarQuerySettlement::Inconclusive {
                cause: fsl_analyze::provider::ScalarQueryInconclusiveCause::Model(found),
                ..
            } if found == expected
        ));
        let _ = captured_bytes(&captured_paths(&captured));
    }
}

#[trace("FR-058-AC-5")]
#[test]
fn unknown_solver_status_stays_inconclusive() {
    let (record, captured) = run_with_fake_solver(
        "if b != 0 then a div b else 0",
        "qsl-3125-unknown-status",
        b"unknown\n",
        None,
    );
    assert!(matches!(
        record[0].terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Inconclusive(_))
    ));
    let _ = captured_bytes(&captured_paths(&captured));
}

#[trace("FR-058-AC-5")]
#[test]
fn missing_cvc5_is_unavailable_and_does_not_prove_or_refute() {
    let (package, occurrence) =
        checked_division_source("qsl-3125-missing-cvc5", "if b != 0 then a div b else 0");
    let target = selected_target(&package, "quotient", &occurrence);
    let item = fsl_analyze::analyze::value_item(
        RequestIndex::new(0),
        &package,
        &occurrence,
        Ok(ValueRequest {
            target,
            max_cases: None,
            reported: None,
        }),
    )
    .disposed(negotiate_scalar_disposition(&package, &occurrence), None);
    let captured = Arc::new(Mutex::new(Vec::new()));
    let mut primary = shell_solver("missing-primary", b"unsat\n", &captured);
    primary.executable = PathBuf::from("/qsl3125-no-such-solver");
    let records = run_provider_for_items(
        vec![item],
        primary,
        None,
        fsl_replay::CertificationPolicy::AdmitAny,
    );
    assert!(matches!(
        records[0].terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Unsupported(
            fsl_replay::UnavailabilityCause::SolverAbsent
        ))
    ));
    assert!(
        captured_bytes(&captured_paths(&captured))
            .iter()
            .all(Vec::is_empty)
    );
}

#[trace("FR-058-AC-6")]
#[test]
fn z3_disagreement_is_inconclusive_and_agreement_retains_the_primary_result() {
    let (disagreement, disagreement_capture) = run_with_fake_solver(
        "if b != 0 then a div b else 0",
        "qsl-3125-z3-disagreement",
        b"unsat\n",
        Some(b"sat\n"),
    );
    assert!(matches!(
        disagreement[0].terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Inconclusive(_))
    ));
    let paths = captured_paths(&disagreement_capture);
    assert_eq!(paths.len(), 2);
    let query_bytes = captured_bytes(&paths);
    assert_eq!(
        first_captured_query(&query_bytes[0]),
        first_captured_query(&query_bytes[1])
    );

    let (agreement, agreement_capture) = run_with_fake_solver(
        "if b != 0 then a div b else 0",
        "qsl-3125-z3-agreement",
        b"unsat\n",
        Some(b"unsat\n"),
    );
    assert!(matches!(
        agreement[0].terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Proved { .. })
    ));
    let _ = captured_bytes(&captured_paths(&agreement_capture));
}

#[trace("FR-058-AC-7")]
#[test]
fn uncertified_unsat_is_not_accepted_by_require_certified() {
    let (records, captured) = run_fake_source(
        "function quotient using v(a: Integer, b: Integer): Integer pure { if b != 0 then a div b else 0 }\n",
        "qsl-3125-require-certified",
        &["quotient"],
        b"unsat\n",
        Some(b"unsat\n"),
        fsl_replay::CertificationPolicy::RequireCertified,
    );
    assert!(matches!(
        records[0].terminal().map(|terminal| terminal.value()),
        Some(fsl_replay::TerminalValue::Inconclusive(_))
    ));
    let _ = captured_bytes(&captured_paths(&captured));
}
