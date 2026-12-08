
    use std::{
        collections::BTreeMap,
        ffi::OsString,
        num::{NonZeroU64, NonZeroUsize},
        path::PathBuf,
        time::Duration,
    };

    use filament_exact::ScalarLimits;
    use fsl_eval::simulation::model::ExpansionLimits;
    use fsl_foundation::budget::OutputAdmissionLimits;
    use fsl_model_intake::ModelPackageInput;
    use fsl_replay::spine::{self, DependencyInput, ParseRequest};
    use fsl_replay::{
        BackendId, CertificateCheckLimits, CertificateRequest, CheckItem, CheckedSubject,
        DomainKey, DomainKind, FiniteBound, ProofBound, ProofFormat, RefutedQuery, RequestIndex,
        SmtEncodingLimits, SmtProofOutcome, SpineLimits, SubjectBinding, SubjectPackage,
        SubjectRunLimits, TerminalRecord, TerminalValue,
    };
    use ix_trace_rs::trace;

    use super::{
        map_proof_outcome, project_fsl_settlement, run_and_settle_temporal_smt_proof,
        OutputAdmission, TemporalProofQuery, TemporalSmtProofResult,
    };
    use crate::kani::run::process::{ProcessLimits, ProcessOutcome, ProcessRequest, ProcessRun};
    use crate::routed::smt::SolverStatus;

    fn output_owner() -> OutputAdmission {
        OutputAdmission::new(OutputAdmissionLimits {
            work_units: 1_000_000,
            output_bytes: 1_000_000,
        })
    }

    fn assert_uncertified_proof(actual: &TerminalValue, expected_basis: fsl_replay::ProofBasis) {
        assert_eq!(
            actual.category(),
            filament_semantic_value::catalog::Category::Success
        );
        assert_eq!(actual.proof_basis(), Some(&expected_basis));
        assert_eq!(
            actual.certification(),
            Some(fsl_replay::Certification::Uncertified)
        );
    }

    fn assert_same_proof(actual: &TerminalValue, expected: &TerminalValue) {
        assert_eq!(actual.category(), expected.category());
        assert_eq!(actual.proof_basis(), expected.proof_basis());
        assert_eq!(actual.certification(), expected.certification());
    }

    fn query(kind: fsl_replay::SmtQueryKind, response: &[u8]) -> TemporalProofQuery {
        TemporalProofQuery::new(
            kind,
            NonZeroU64::MIN,
            format!("(query {})", kind.name()).into_bytes(),
            ProcessRun {
                executable: PathBuf::from("/usr/bin/cvc5"),
                arguments: vec![
                    OsString::from("--dump-proofs"),
                    OsString::from("--proof-format-mode=alethe"),
                ],
                limits: ProcessLimits {
                    input_bytes: NonZeroUsize::new(4096).expect("positive input limit"),
                    wall_clock: Duration::from_secs(1),
                    output_bytes: NonZeroUsize::new(4096).expect("positive output limit"),
                    memory_bytes: None,
                },
                started: true,
                stdout: Some(response.to_vec()),
                stderr: Some(Vec::new()),
                outcome: ProcessOutcome::Completed {
                    success: true,
                    exit_code: Some(0),
                    signal: None,
                },
            },
        )
    }

    #[trace("TC-041", "FR-030-AC-19", "FR-045-AC-3", "FR-290-AC-21")]
    #[test]
    fn fsl_expansion_stop_is_preserved_in_the_temporal_result() {
        let kind = fsl_replay::SmtQueryKind::Unrolling { depth: 3 };
        let query = query(kind, b"unsat\n");
        let query_bytes = query.query_bytes().to_vec();
        let outcome = SmtProofOutcome {
            basis: fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 },
            certificate: None,
        };
        let stop = fsl_eval::simulation::ExpansionStop::allocation(113);
        let cross_check = super::super::z3::Z3CrossCheckResult {
            run: fsl_replay::CrossCheckRun::Absent {
                tool: "z3".to_owned(),
            },
            queries: Vec::new(),
        };

        let result = project_fsl_settlement(
            outcome.clone(),
            vec![query],
            cross_check,
            Err(fsl_replay::ModelCheckSettlementError::NativeConstruction(
                stop,
            )),
        )
        .expect("a native construction stop remains a typed result");
        let TemporalSmtProofResult::Stopped {
            outcome: retained_outcome,
            stop: retained_stop,
            queries,
            cross_check,
        } = result
        else {
            panic!("an FSL expansion stop remains a typed stopped result");
        };
        assert_eq!(retained_outcome, outcome);
        assert_eq!(retained_stop, stop);
        assert_eq!(retained_stop.allocation_requested, Some(113));
        assert_eq!(queries.len(), 1);
        assert_eq!(queries[0].query_bytes(), query_bytes);
        assert_eq!(
            cross_check.run,
            fsl_replay::CrossCheckRun::Absent {
                tool: "z3".to_owned()
            }
        );
    }

    #[trace("TC-041", "FR-030-AC-19", "FSpec-FR-127-AC-14")]
    #[test]
    fn bounded_complete_outcome_keeps_fsl_query_and_captured_proof() {
        let kind = fsl_replay::SmtQueryKind::Unrolling { depth: 3 };
        let query_bytes = b"(query unrolling)";
        let proof_bytes = b"(step t0 (cl) :rule hole)";
        let run = query(kind, b"unsat\n((step t0 (cl) :rule hole))\n");
        let outcome = map_proof_outcome(
            fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 },
            &[run],
        )
        .expect("a completed Unsat proof maps to an FSL proof outcome");
        assert_eq!(
            outcome,
            fsl_replay::SmtProofOutcome {
                basis: fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 },
                certificate: Some(fsl_replay::SmtProofCertificate::BoundedComplete {
                    format: ProofFormat::Alethe,
                    unrolling: RefutedQuery {
                        query: query_bytes.to_vec(),
                        proof: proof_bytes.to_vec(),
                    },
                }),
            }
        );
    }

    #[trace("TC-041", "FR-030-AC-19", "FSpec-FR-127-AC-14")]
    #[test]
    fn induction_requires_both_unsat_query_roles_and_preserves_order() {
        let basis = fsl_replay::SmtProofBasis::Inductive { depth: 1 };
        let base = query(
            fsl_replay::SmtQueryKind::InductionBase { depth: 1 },
            b"unsat\n((step base-proof (cl) :rule hole))\n",
        );
        let step = query(
            fsl_replay::SmtQueryKind::InductionStep { depth: 1 },
            b"unsat\n((step step-proof (cl) :rule hole))\n",
        );
        let outcome =
            map_proof_outcome(basis, &[base, step]).expect("the base and step proofs map together");
        let Some(fsl_replay::SmtProofCertificate::Inductive { base, step, .. }) =
            outcome.certificate
        else {
            panic!("induction must retain both proof parts");
        };
        assert!(base.query.ends_with(b"induction-base)"));
        assert!(base.proof.starts_with(b"(step base-proof"));
        assert!(step.query.ends_with(b"induction-step)"));
        assert!(step.proof.starts_with(b"(step step-proof"));

        let base = query(
            fsl_replay::SmtQueryKind::InductionBase { depth: 1 },
            b"unsat\n((step base-proof (cl) :rule hole))\n",
        );
        let step_sat = query(
            fsl_replay::SmtQueryKind::InductionStep { depth: 1 },
            b"sat\n",
        );
        assert!(map_proof_outcome(basis, &[base, step_sat]).is_none());
    }

    #[trace("TC-041", "FR-030-AC-19", "FSpec-FR-127-AC-14")]
    #[test]
    fn proof_mode_without_certificate_maps_to_uncertified_outcome() {
        let kind = fsl_replay::SmtQueryKind::Unrolling { depth: 3 };
        let run = query(kind, b"unsat\n");
        let outcome = map_proof_outcome(
            fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 },
            &[run],
        )
        .expect("a completed Unsat response remains an FSL outcome");
        assert!(outcome.certificate.is_none());

        let malformed = query(kind, b"unsat\n((step t0 (cl) :rule hole))\n(extra)\n");
        assert_eq!(malformed.status(), SolverStatus::MalformedResponse);
        assert!(map_proof_outcome(
            fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 },
            &[malformed]
        )
        .is_none());
    }

    struct TemporalRequestFixture {
        checked: spine::CheckedUnit,
        packages: ModelPackageInput,
        snapshots: BTreeMap<fsl_replay::DocumentRef, Vec<u8>>,
        initial: Vec<fsl_replay::DocumentRef>,
        claim: filament_semantic_value::provenance::OccurrenceKey,
    }

    impl TemporalRequestFixture {
        fn new() -> Self {
            let package_name = "test/temporal-smt";
            let spec_identity = format!("ix://{package_name}/spec");
            let gadget_identity = format!("ix://{package_name}/Gadget");
            let population_identity = format!("ix://{package_name}/gadgets");
            let model = serde_json::json!({
                "contractVersion": "2.0.0",
                "canonicalization": {"algorithm": "rfc8785-v1"},
                "source": {
                    "identity": spec_identity,
                    "version": "1.0.0",
                    "dialect": "spec-bundle"
                },
                "package": {
                    "identity": package_name,
                    "version": "1.0.0",
                    "mappingVersions": [],
                    "profileVersions": []
                },
                "occurrences": [],
                "extensions": [],
                "constructs": [
                    {
                        "kind": {"module": package_name, "name": "entity"},
                        "moduleVersion": "1.0.0",
                        "construct": {
                            "identity": "none",
                            "shape": "record",
                            "members": {},
                            "meaning": "filament.meaning.model.object-type/v1"
                        }
                    },
                    {
                        "kind": {"module": package_name, "name": "population"},
                        "moduleVersion": "1.0.0",
                        "construct": {
                            "identity": "none",
                            "shape": "record",
                            "members": {},
                            "meaning": "filament.meaning.model.population/v1"
                        }
                    }
                ],
                "types": [{
                    "identity": gadget_identity,
                    "displayName": "Gadget",
                    "kind": {"module": package_name, "name": "entity"},
                    "roles": [],
                    "origin": {"generated": {
                        "generatorIdentity": spec_identity,
                        "generatorVersion": "1.0.0",
                        "inputIdentities": [gadget_identity]
                    }},
                    "constraints": [],
                    "extensions": [],
                    "unknownPolicy": "reject",
                    "supertypes": [],
                    "fields": [],
                    "operations": [],
                    "relationships": []
                }],
                "populations": [{
                    "identity": population_identity,
                    "displayName": "gadgets",
                    "kind": {"module": package_name, "name": "population"},
                    "members": [gadget_identity],
                    "extent": "closed",
                    "origin": {"generated": {
                        "generatorIdentity": spec_identity,
                        "generatorVersion": "1.0.0",
                        "inputIdentities": [population_identity]
                    }}
                }]
            })
            .to_string()
            .into_bytes();
            let source = format!(
                "language \"ix:native\" edition \"1-draft\";\n\
                 profile v = \"filament.value.complete/v1\";\n\
                 profile ep = \"filament.temporal.event-position.false-extension/v1\";\n\
                 model M = \"{package_name}\";\n\
                 temporal Bounded using ep over (g: M::Gadget) clock \"model-steps\" on origin {{\n\
                   always[0,3] holds(true)\n\
                 }}\n"
            );
            let source_identity = fsl_replay::SourceIdentity::new("test", "temporal-smt");
            let cancel = fsl_replay::Cancel::new();
            let limits = SpineLimits::default();
            let parsed = spine::parse(
                &ParseRequest {
                    source: &source_identity,
                    path: "temporal-smt.native",
                    bytes: source.as_bytes(),
                },
                limits.source,
                &cancel,
            )
            .expect("the FSL fixture source parses")
            .into_value();
            let packages = fsl_model_intake::package_input([model.as_slice()])
                .expect("the temporal model package admits");
            let admitted = spine::select(&parsed, &packages, limits.model, &cancel)
                .expect("the FSL model package admits")
                .into_value();
            let checked = spine::check(
                &parsed,
                "temporal-smt-fixture".to_owned(),
                &admitted,
                &DependencyInput::default(),
                limits,
                &cancel,
            )
            .expect("the FSL temporal item checks")
            .into_value();
            let initial_ref = fsl_replay::DocumentRef {
                authority: "test".to_owned(),
                identity: "s0".to_owned(),
            };
            let snapshot = serde_json::json!({
                "format": "filament.state.snapshot/v1",
                "identity": {"authority": "test", "identity": "s0"},
                "observation": "current",
                "model": {"identity": package_name},
                "anchor": {"kind": "initialization", "name": "start"},
                "populations": [{
                    "population": population_identity,
                    "complete": true,
                    "objects": [{
                        "key": "g",
                        "type": gadget_identity,
                        "fields": {}
                    }]
                }]
            })
            .to_string()
            .into_bytes();
            let [clause] = checked.package().graph().temporal_clauses() else {
                panic!("the fixture contains one temporal clause")
            };
            let claim = fsl_replay::node_occurrence(clause);
            Self {
                checked,
                packages,
                snapshots: BTreeMap::from([(initial_ref.clone(), snapshot)]),
                initial: vec![initial_ref],
                claim,
            }
        }

        fn subject(&self) -> CheckedSubject<'_> {
            CheckedSubject {
                package: SubjectPackage::Source {
                    package: self.checked.package(),
                    read: None,
                },
                binding: SubjectBinding {
                    packages: &self.packages,
                    snapshots: &self.snapshots,
                    initial: self.initial.clone(),
                    universes: vec![fsl_eval::simulation::model::PopulationUniverse {
                        population: fsl_replay::DeclarationKey {
                            package: "test/temporal-smt".to_owned(),
                            node: "ix://test/temporal-smt/gadgets".to_owned(),
                        },
                        keys: vec!["g".to_owned()],
                    }],
                },
                limits: SubjectRunLimits {
                    normalization: Default::default(),
                    observation: Default::default(),
                    expansion: ExpansionLimits {
                        max_candidates: 1_000,
                    },
                    meter: ScalarLimits {
                        integer_bits: 1 << 20,
                        decimal_digits: 1 << 20,
                        scale_expansion: 1 << 20,
                        text_input_bytes: 1 << 20,
                        text_scalars: 1 << 20,
                        normalized_scalars: 1 << 20,
                        unit_edges: 1 << 20,
                        value_occurrences: 1 << 20,
                        work_units: 1 << 20,
                        result_units: 1 << 20,
                        projection_bytes: u64::MAX,
                    },
                    emit: fsl_package::EmitLimits::new(1 << 20),
                },
                proof_bounds: vec![ProofBound::new(
                    DomainKey::Node {
                        node: fsl_replay::NodeKey::new(
                            "test/temporal-smt",
                            vec![
                                fsl_replay::PathSegment::Text("relation".to_owned()),
                                fsl_replay::PathSegment::Text("population".to_owned()),
                                fsl_replay::PathSegment::Text(
                                    "ix://test/temporal-smt/gadgets".to_owned(),
                                ),
                            ],
                            0,
                        )
                        .expect("the population identity is a valid node key"),
                        path: Vec::new(),
                    },
                    Some(DomainKind::Population),
                    FiniteBound::Cardinality { maximum: 1 },
                )
                .expect("the proof subject has a finite population bound")],
                reference_budget: None,
            }
        }

        fn request_with_item<'a>(
            &'a self,
            subject: CheckedSubject<'a>,
            item: CheckItem<'a>,
        ) -> CertificateRequest<'a> {
            CertificateRequest {
                subject,
                temporal_clock_selections: &[],
                item,
                smt_encoding: SmtEncodingLimits::default(),
            }
        }

        fn request(&self) -> CertificateRequest<'_> {
            self.request_with_item(self.subject(), CheckItem::Clause { claim: &self.claim })
        }
    }

    fn fake_solver_script(stdout: &'static str) -> Vec<OsString> {
        vec![
            OsString::from("-c"),
            OsString::from(format!("cat >/dev/null; printf '%b' '{stdout}'")),
            OsString::from("fake-cvc5"),
            OsString::from("--dump-proofs"),
            OsString::from("--proof-format-mode=alethe"),
        ]
    }

    fn process_limits() -> ProcessLimits {
        ProcessLimits {
            input_bytes: NonZeroUsize::new(1 << 20).expect("positive input limit"),
            wall_clock: Duration::from_secs(2),
            output_bytes: NonZeroUsize::new(1 << 20).expect("positive output limit"),
            memory_bytes: None,
        }
    }

    fn completed_process(request: ProcessRequest, stdout: &[u8]) -> ProcessRun {
        ProcessRun {
            executable: request.executable,
            arguments: request.arguments,
            limits: request.limits,
            started: true,
            stdout: Some(stdout.to_vec()),
            stderr: Some(Vec::new()),
            outcome: ProcessOutcome::Completed {
                success: true,
                exit_code: Some(0),
                signal: None,
            },
        }
    }

    #[trace("TC-041", "FR-030-AC-19", "FSpec-FR-127-AC-14")]
    #[test]
    fn public_temporal_route_encodes_the_checked_clause_and_settles_uncertified_proof() {
        let fixture = TemporalRequestFixture::new();
        let request = fixture.request();
        let expected_query = fsl_replay::encode_smt_query(
            &request.subject,
            request.item,
            fsl_replay::SmtQueryKind::Unrolling { depth: 3 },
            &request.smt_encoding,
        )
        .expect("the FSL clause has a canonical temporal query");
        let result = run_and_settle_temporal_smt_proof(
            &request,
            fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 },
            PathBuf::from("/bin/sh").as_path(),
            &fake_solver_script("unsat\\n"),
            None,
            process_limits(),
            &CertificateCheckLimits::default(),
            &mut output_owner(),
            &fsl_replay::Cancel::new(),
        )
        .expect("the bounded solver invocation returns typed evidence");
        let TemporalSmtProofResult::Settled(settlement) = result else {
            panic!("an Unsat bounded run settles: {result:?}");
        };
        assert_eq!(settlement.queries.len(), 1);
        assert_eq!(
            settlement.queries[0].kind(),
            fsl_replay::SmtQueryKind::Unrolling { depth: 3 }
        );
        assert!(settlement
            .queries
            .iter()
            .all(|query| { query.status() == SolverStatus::Unsat && query.process().started }));
        assert_eq!(settlement.queries[0].query_bytes(), expected_query);
        assert!(settlement.outcome.certificate.is_none());
        assert_eq!(
            settlement.fsl_settlement.cross_check(),
            Some(&settlement.cross_check.run)
        );
        assert!(matches!(
            settlement.fsl_settlement.cross_check(),
            Some(fsl_replay::CrossCheckRun::Absent { tool }) if tool == "z3"
        ));
        assert_uncertified_proof(
            settlement.terminal(),
            fsl_replay::ProofBasis::BoundedComplete { depth: 3 },
        );
    }

    #[trace("FR-045-AC-2", "FR-045-AC-3", "FR-290-AC-16", "TC-059")]
    #[test]
    fn temporal_memory_stop_is_retained_as_fsl_nonproof_status() {
        let fixture = TemporalRequestFixture::new();
        let request = fixture.request();
        let expected_query = fsl_replay::encode_smt_query(
            &request.subject,
            request.item,
            fsl_replay::SmtQueryKind::Unrolling { depth: 3 },
            &request.smt_encoding,
        )
        .expect("the FSL clause has a canonical temporal query");
        let mut limits = process_limits();
        limits.memory_bytes = Some(NonZeroU64::new(1024).expect("positive memory cap"));
        let result = super::run_and_settle_temporal_smt_proof_with(
            &request,
            fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 },
            PathBuf::from("/test/cvc5").as_path(),
            &[],
            None,
            limits,
            &CertificateCheckLimits::default(),
            &mut output_owner(),
            &fsl_replay::Cancel::new(),
            |process_request| {
                Ok(ProcessRun {
                    executable: process_request.executable,
                    arguments: process_request.arguments,
                    limits: process_request.limits,
                    started: true,
                    stdout: Some(b"partial output".to_vec()),
                    stderr: Some(Vec::new()),
                    outcome: ProcessOutcome::MemoryLimitExceeded,
                })
            },
        )
        .expect("memory stops remain typed process evidence");
        let TemporalSmtProofResult::NonProof {
            queries,
            status,
            cross_check,
        } = result
        else {
            panic!("a memory stop cannot produce proof settlement: {result:?}");
        };

        assert_eq!(status, SolverStatus::StoppedAtMemoryLimit);
        assert_eq!(queries.len(), 1);
        assert_eq!(queries[0].query_bytes(), expected_query);
        assert_eq!(queries[0].status(), SolverStatus::StoppedAtMemoryLimit);
        assert!(queries[0].proof_bytes().is_none());
        assert_eq!(
            cross_check.run,
            fsl_replay::CrossCheckRun::Absent {
                tool: "z3".to_owned()
            }
        );
    }

    #[trace("FR-290-AC-16", "FR-290-AC-21", "TC-1642")]
    #[test]
    fn temporal_route_sends_the_same_fsl_query_bytes_to_cvc5_and_z3() {
        let fixture = TemporalRequestFixture::new();
        let request = fixture.request_with_item(fixture.subject(), CheckItem::DeadlockFreedom);
        let z3_selection = super::super::z3::Z3SolverSelection {
            executable: PathBuf::from("/test/z3"),
            arguments: Vec::new(),
        };
        let mut limits = process_limits();
        limits.memory_bytes = Some(NonZeroU64::new(64 << 20).expect("positive memory cap"));
        let mut invocations = Vec::new();
        let result = super::run_and_settle_temporal_smt_proof_with(
            &request,
            fsl_replay::SmtProofBasis::Inductive { depth: 1 },
            PathBuf::from("/test/cvc5").as_path(),
            &[],
            Some(&z3_selection),
            limits,
            &CertificateCheckLimits::default(),
            &mut output_owner(),
            &fsl_replay::Cancel::new(),
            |process_request| {
                invocations.push((
                    process_request.executable.clone(),
                    process_request.stdin.clone(),
                    process_request.limits,
                ));
                Ok(ProcessRun {
                    executable: process_request.executable,
                    arguments: process_request.arguments,
                    limits: process_request.limits,
                    started: true,
                    stdout: Some(b"unsat\n".to_vec()),
                    stderr: Some(Vec::new()),
                    outcome: ProcessOutcome::Completed {
                        success: true,
                        exit_code: Some(0),
                        signal: None,
                    },
                })
            },
        )
        .expect("the test double records both solver routes");
        let TemporalSmtProofResult::Settled(settlement) = result else {
            panic!("unsat from both solvers yields a settlement: {result:?}");
        };
        assert_eq!(settlement.queries.len(), 2);
        assert_eq!(settlement.cross_check.queries.len(), 2);
        assert!(settlement.cross_check.queries.iter().all(|query| {
            query
                .process
                .as_ref()
                .is_some_and(|process| process.started)
        }));
        assert!(matches!(
            settlement.cross_check.run,
            fsl_replay::CrossCheckRun::Ran(fsl_replay::CrossCheck {
                verdict: fsl_replay::CrossCheckVerdict::Proved,
                ..
            })
        ));
        assert_eq!(
            settlement.fsl_settlement.cross_check(),
            Some(&settlement.cross_check.run)
        );
        assert_uncertified_proof(
            settlement.terminal(),
            fsl_replay::ProofBasis::Inductive { depth: 1 },
        );
        assert_eq!(invocations.len(), 4);
        for (index, (cvc5, z3)) in settlement
            .queries
            .iter()
            .zip(&settlement.cross_check.queries)
            .enumerate()
        {
            assert!(cvc5.process().started);
            assert_eq!(cvc5.kind(), z3.kind);
            assert_eq!(cvc5.query_bytes(), z3.query_bytes);
            assert_eq!(invocations[index].0, PathBuf::from("/test/cvc5"));
            assert_eq!(invocations[index].1, cvc5.query_bytes());
            assert_eq!(invocations[index].2, limits);
            assert_eq!(invocations[index + 2].0, PathBuf::from("/test/z3"));
            assert_eq!(invocations[index + 2].1, z3.query_bytes);
            assert_eq!(invocations[index + 2].2, limits);
        }
    }

    #[trace("TC-041", "FR-030-AC-21", "FR-030-AC-22", "FR-290-AC-16")]
    #[test]
    fn temporal_route_settles_z3_agreement_disagreement_and_absence() {
        let fixture = TemporalRequestFixture::new();
        let request = fixture.request();
        let z3_selection = super::super::z3::Z3SolverSelection {
            executable: PathBuf::from("/test/z3"),
            arguments: Vec::new(),
        };

        for (z3_output, expected_verdict) in [
            (b"unsat\n".as_slice(), fsl_replay::CrossCheckVerdict::Proved),
            (b"sat\n".as_slice(), fsl_replay::CrossCheckVerdict::Refuted),
        ] {
            let result = super::run_and_settle_temporal_smt_proof_with(
                &request,
                fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 },
                PathBuf::from("/test/cvc5").as_path(),
                &[],
                Some(&z3_selection),
                process_limits(),
                &CertificateCheckLimits::default(),
                &mut output_owner(),
                &fsl_replay::Cancel::new(),
                |request| {
                    let stdout =
                        if request.executable.as_os_str() == std::ffi::OsStr::new("/test/z3") {
                            z3_output
                        } else {
                            b"unsat\n"
                        };
                    Ok(completed_process(request, stdout))
                },
            )
            .expect("both completed solvers produce typed route evidence");
            let TemporalSmtProofResult::Settled(settlement) = result else {
                panic!("a cvc5 Unsat result settles: {result:?}");
            };
            assert!(matches!(
                &settlement.cross_check.run,
                fsl_replay::CrossCheckRun::Ran(check)
                    if check.tool == "z3" && check.verdict == expected_verdict
            ));
            assert_eq!(
                settlement.fsl_settlement.cross_check(),
                Some(&settlement.cross_check.run)
            );
            assert_same_proof(settlement.terminal(), settlement.fsl_settlement.value());
            let record = TerminalRecord::from_smt_settlement(
                RequestIndex::new(0),
                BackendId::new("cvc5"),
                settlement.fsl_settlement,
            )
            .expect("FSL's FR-290 table settles the cross-check beside its proof");
            match expected_verdict {
                fsl_replay::CrossCheckVerdict::Proved => assert_uncertified_proof(
                    record.value(),
                    fsl_replay::ProofBasis::BoundedComplete { depth: 3 },
                ),
                fsl_replay::CrossCheckVerdict::Refuted => assert!(matches!(
                    record.value(),
                    TerminalValue::Inconclusive(
                        fsl_replay::InconclusiveCause::CrossCheckDisagreement {
                            tool,
                            primary: fsl_replay::CrossCheckVerdict::Proved,
                            cross_check: fsl_replay::CrossCheckVerdict::Refuted,
                        }
                    ) if tool == "z3"
                )),
                fsl_replay::CrossCheckVerdict::Inconclusive => {
                    panic!("the table has no inconclusive Z3 response")
                }
            }
        }

        let result = super::run_and_settle_temporal_smt_proof_with(
            &request,
            fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 },
            PathBuf::from("/test/cvc5").as_path(),
            &[],
            None,
            process_limits(),
            &CertificateCheckLimits::default(),
            &mut output_owner(),
            &fsl_replay::Cancel::new(),
            |request| Ok(completed_process(request, b"unsat\n")),
        )
        .expect("the missing optional Z3 input remains a settled proof");
        let TemporalSmtProofResult::Settled(settlement) = result else {
            panic!("cvc5 Unsat settles without Z3: {result:?}");
        };
        assert_eq!(
            settlement.cross_check.run,
            fsl_replay::CrossCheckRun::Absent {
                tool: "z3".to_owned()
            }
        );
        assert_eq!(
            settlement.fsl_settlement.cross_check(),
            Some(&settlement.cross_check.run)
        );
        let record = TerminalRecord::from_smt_settlement(
            RequestIndex::new(0),
            BackendId::new("cvc5"),
            settlement.fsl_settlement,
        )
        .expect("FSL preserves the proof when its optional cross-check is absent");
        assert!(matches!(
            record.cross_check_warning(),
            Some(fsl_replay::RecordedWarningView::CrossCheckAbsent { tool }) if tool == "z3"
        ));
        assert_uncertified_proof(
            record.value(),
            fsl_replay::ProofBasis::BoundedComplete { depth: 3 },
        );
    }

    #[trace(
        "TC-041",
        "FR-030-AC-20",
        "FR-030-AC-21",
        "FR-030-AC-22",
        "FR-058-AC-7"
    )]
    #[test]
    fn temporal_route_certificate_rejection_survives_z3_agreement_and_disagreement() {
        let fixture = TemporalRequestFixture::new();
        let request = fixture.request();
        let z3_selection = super::super::z3::Z3SolverSelection {
            executable: PathBuf::from("/test/z3"),
            arguments: Vec::new(),
        };
        let z3_cases = [
            (
                b"sat\n".as_slice(),
                SolverStatus::Sat,
                fsl_replay::CrossCheckVerdict::Refuted,
            ),
            (
                b"unsat\n".as_slice(),
                SolverStatus::Unsat,
                fsl_replay::CrossCheckVerdict::Proved,
            ),
        ];
        for (z3_stdout, expected_status, expected_verdict) in z3_cases {
            let result = super::run_and_settle_temporal_smt_proof_with(
                &request,
                fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 },
                PathBuf::from("/test/cvc5").as_path(),
                &[
                    OsString::from("--dump-proofs"),
                    OsString::from("--proof-format-mode=alethe"),
                ],
                Some(&z3_selection),
                process_limits(),
                &CertificateCheckLimits::default(),
                &mut output_owner(),
                &fsl_replay::Cancel::new(),
                |request| {
                    let stdout =
                        if request.executable.as_os_str() == std::ffi::OsStr::new("/test/z3") {
                            z3_stdout
                        } else {
                            b"unsat\n((step t0 (cl (= x x)) :rule poly_simp))\n"
                        };
                    Ok(completed_process(request, stdout))
                },
            )
            .expect("both solvers complete with a rejected certificate");
            let TemporalSmtProofResult::Settled(settlement) = result else {
                panic!("the cvc5 proof reaches certificate checking: {result:?}");
            };

            assert_eq!(settlement.queries.len(), 1);
            assert_eq!(settlement.queries[0].status(), SolverStatus::Unsat);
            assert!(matches!(
                settlement.terminal(),
                &TerminalValue::Inconclusive(fsl_replay::InconclusiveCause::CertificateRejected {
                    rule: fsl_replay::CertificateRule::NotRefutation,
                    ..
                })
            ));
            assert!(matches!(
                &settlement.cross_check.run,
                fsl_replay::CrossCheckRun::Ran(check)
                    if check.verdict == expected_verdict
            ));
            assert_eq!(settlement.cross_check.queries.len(), 1);
            assert_eq!(settlement.cross_check.queries[0].status, expected_status);
            assert_eq!(
                settlement.fsl_settlement.cross_check(),
                Some(&settlement.cross_check.run)
            );
        }
    }

    #[trace("TC-041", "FR-030-AC-21", "FR-030-AC-22")]
    #[test]
    fn temporal_sat_without_model_replay_remains_nonproof_evidence() {
        let fixture = TemporalRequestFixture::new();
        let request = fixture.request();
        let z3_selection = super::super::z3::Z3SolverSelection {
            executable: PathBuf::from("/test/z3"),
            arguments: Vec::new(),
        };
        let result = super::run_and_settle_temporal_smt_proof_with(
            &request,
            fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 },
            PathBuf::from("/test/cvc5").as_path(),
            &[],
            Some(&z3_selection),
            process_limits(),
            &CertificateCheckLimits::default(),
            &mut output_owner(),
            &fsl_replay::Cancel::new(),
            |request| {
                let stdout = if request.executable.as_os_str() == std::ffi::OsStr::new("/test/z3") {
                    b"sat\n".as_slice()
                } else {
                    b"sat\n"
                };
                Ok(completed_process(request, stdout))
            },
        )
        .expect("solver counterexample status remains typed process evidence");
        let TemporalSmtProofResult::NonProof {
            queries,
            status,
            cross_check,
        } = result
        else {
            panic!("a SAT result without a replay is never terminal Refuted: {result:?}");
        };
        assert_eq!(status, SolverStatus::Sat);
        assert_eq!(queries.len(), 1);
        assert_eq!(queries[0].status(), SolverStatus::Sat);
        assert!(matches!(
            cross_check.run,
            fsl_replay::CrossCheckRun::Ran(check)
                if check.verdict == fsl_replay::CrossCheckVerdict::Refuted
        ));
    }

    #[trace("TC-041", "FR-030-AC-19", "FSpec-FR-127-AC-14")]
    #[test]
    fn public_deadlock_induction_route_settles_without_a_certificate_as_uncertified() {
        let fixture = TemporalRequestFixture::new();
        let request = fixture.request_with_item(fixture.subject(), CheckItem::DeadlockFreedom);
        let expected_query = fsl_replay::encode_smt_query(
            &request.subject,
            request.item,
            fsl_replay::SmtQueryKind::InductionBase { depth: 1 },
            &request.smt_encoding,
        )
        .expect("the bounded FSL clause has a canonical query");
        let result = run_and_settle_temporal_smt_proof(
            &request,
            fsl_replay::SmtProofBasis::Inductive { depth: 1 },
            PathBuf::from("/bin/sh").as_path(),
            &fake_solver_script("unsat\\n"),
            None,
            process_limits(),
            &CertificateCheckLimits::default(),
            &mut output_owner(),
            &fsl_replay::Cancel::new(),
        )
        .expect("the bounded solver invocation returns typed evidence");
        let TemporalSmtProofResult::Settled(settlement) = result else {
            panic!("an Unsat bounded run settles: {result:?}");
        };
        assert_eq!(settlement.queries.len(), 2);
        assert_eq!(settlement.queries[0].query_bytes(), expected_query);
        assert!(settlement.queries[0].process().started);
        assert!(settlement.outcome.certificate.is_none());
        assert_uncertified_proof(
            settlement.terminal(),
            fsl_replay::ProofBasis::Inductive { depth: 1 },
        );
    }

    #[trace("TC-041", "FR-030-AC-20", "FSpec-FR-127-AC-14")]
    #[test]
    fn public_temporal_route_preserves_fsl_certificate_rejection() {
        let fixture = TemporalRequestFixture::new();
        let request = fixture.request();
        let result = run_and_settle_temporal_smt_proof(
            &request,
            fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 },
            PathBuf::from("/bin/sh").as_path(),
            &fake_solver_script("unsat\\n((step t0 (cl (= x x)) :rule poly_simp))\\n"),
            None,
            process_limits(),
            &CertificateCheckLimits::default(),
            &mut output_owner(),
            &fsl_replay::Cancel::new(),
        )
        .expect("the bounded solver invocation returns typed evidence");
        let TemporalSmtProofResult::Settled(settlement) = result else {
            panic!("an Unsat run with a captured proof reaches FSL: {result:?}");
        };
        assert_eq!(settlement.queries.len(), 1);
        assert!(settlement
            .queries
            .iter()
            .all(|query| query.proof_bytes().is_some()));
        assert!(matches!(
            settlement.terminal(),
            &TerminalValue::Inconclusive(fsl_replay::InconclusiveCause::CertificateRejected {
                rule: fsl_replay::CertificateRule::NotRefutation,
                ..
            })
        ));
        assert_eq!(
            settlement.outcome.basis,
            fsl_replay::SmtProofBasis::BoundedComplete { depth: 3 }
        );
    }
