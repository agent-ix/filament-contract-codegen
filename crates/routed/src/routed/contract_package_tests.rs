// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! FR-039 admitted-package routing controls.

#[cfg(test)]
#[allow(clippy::duplicate_mod)] // Reuse the integration fixture in this crate's unit test binary.
#[path = "../../../../tests/exact_function_support/package.rs"]
mod exact_function_fixture;

#[cfg(test)]
#[macro_use]
#[path = "../../../../tests/common/negotiation_descriptor.rs"]
mod negotiation_descriptor_support;

#[cfg(test)]
mod tests {
    use crate::core::contract_package::{
        ContractDriverResultSelection, ContractRequestPosition, PackageItem, PackageItems,
        PackageRequestError, routed_contract_lowering_profile,
    };
    use crate::core::requirement::{
        RequirementOccurrence, RequirementRecordInput, RequirementRecords, RoutedRequirement,
    };
    use crate::replay::{
        CompileRequest, DependencyInput, ReplayLimits, StageLimits, SuppliedLibrary,
        compile_package,
    };
    use crate::routed::capability::{
        BACKEND_PROVIDER_CONTRACT, BackendProviderEnvelope, CAPABILITY_VOCABULARY, Candidates,
        ContractItemSettlement, EnvelopeRefusal, KaniForm, KaniRequestInput, RequestItem,
        RequestedKind, negotiate_backend_provider as negotiate_backend_provider_bounded,
        negotiate_contract_package as negotiate_contract_package_bounded,
    };
    use crate::routed::generate::{
        GenerationContexts, KaniGenerationContext, KindOutput, RoutedGeneration,
        RoutedGenerationError, RoutedGenerationItem, generate_routed as generate_routed_impl,
    };
    use crate::routed::vocabulary::{
        Candidate, CapabilityKind, Cause, ExtentClassification, Mode, ProviderOrigin,
        SettlementDisposition,
    };
    use filament_contract_model::{
        CheckedNodeId, CheckedNodeTag, CheckedOccurrence, CheckedOccurrenceRole,
        CheckedPackageEvidence, CheckedPackageReadLimits, CheckedPackageRefusalCode,
        CheckedPackageV2, CheckedPackageV2ReadResult, CheckedSemanticNodeV2, CheckedTerm,
        CompleteLoweringProfileV2, ContractDependencies, ContractDependencyInput,
        ContractFeatureRecordV1, ContractOccurrenceKeyV1, ContractPackageReadResult,
        ContractPackageWireV1, ContractRootViewV1, LoweringProfileRef,
    };
    use fsl_foundation::SourceIdentity;
    use ix_trace_rs::trace;

    use super::exact_function_fixture;

    /// The explicit statement that a package has no requirement record.
    static NO_RECORDS: RequirementRecords =
        RequirementRecords::new(std::collections::BTreeMap::new());

    fn test_owner_pair() -> (filament_exact::Bounds, filament_exact::StorageBudget) {
        (
            filament_exact::Bounds::new(
                crate::kani::abi::SCALAR_HARNESS_LIMITS,
                filament_exact::Cancel::new(),
            ),
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20),
        )
    }

    fn generate_contract_scalar_oracles(
        source: &CheckedPackageV2,
        package: &filament_contract_model::ContractPackageV1,
        positions: &[ContractRequestPosition],
        selected: &[usize],
    ) -> Result<
        (crate::oracle::scalar::ExactScalarOracles, Vec<usize>),
        crate::oracle::scalar::ContractScalarError,
    > {
        let (bounds, storage) = test_owner_pair();
        crate::oracle::scalar::generate_contract_scalar_oracles(
            source, package, positions, selected, &bounds, &storage,
        )
    }

    fn generate_exact_function_oracles(
        source: &CheckedPackageV2,
        package: &filament_contract_model::ContractPackageV1,
        requested: &[ContractRequestPosition],
        function_positions: &[usize],
        functions: &[crate::oracle::function::ExactFunctionDeclaration],
        item_positions: &[usize],
        items: &[crate::oracle::function::ExactFunctionItem],
    ) -> Result<
        crate::oracle::function::ExactFunctionOracles,
        crate::oracle::claim::OracleGenerationError,
    > {
        let (bounds, storage) = test_owner_pair();
        crate::oracle::function::generate_exact_function_oracles(
            source,
            package,
            requested,
            function_positions,
            functions,
            item_positions,
            items,
            &bounds,
            &storage,
        )
    }

    fn generate_composite_equality_oracles(
        package: &filament_contract_model::ContractPackageV1,
        original: Option<&CheckedPackageV2>,
        admitted: Option<&fsl_replay_spine::admitted::AdmittedContext>,
        requested: &[ContractRequestPosition],
        positions: &[usize],
        items: &[crate::oracle::equality::CompositeEqualityItem],
        limits: crate::oracle::equality::CompositeEqualityLimits,
    ) -> Result<
        crate::oracle::equality::CompositeEqualityOracles,
        crate::oracle::claim::OracleGenerationError,
    > {
        let (bounds, storage) = test_owner_pair();
        crate::oracle::equality::generate_composite_equality_oracles(
            package, original, admitted, requested, positions, items, limits, &bounds, &storage,
        )
    }

    fn copy_empty_bound_item(item: &RequestItem) -> RequestItem {
        RequestItem {
            kind: item.kind.clone(),
            extent: item.extent.as_ref().map(|extent| {
                assert!(extent.bounds.is_empty(), "test item has no proof bounds");
                ExtentClassification {
                    extent: extent.extent,
                    finite_bound_available: extent.finite_bound_available,
                    domains: extent.domains.clone(),
                    bounds: Vec::new(),
                }
            }),
            named_backend: item.named_backend.clone(),
            candidates: item.candidates.clone(),
            kani_input: item.kani_input.clone(),
            requirements: item.requirements.clone(),
        }
    }

    fn package_items<'a>(
        source: &'a CheckedPackageV2,
        package: &'a filament_contract_model::ContractPackageV1,
        positions: &'a [ContractRequestPosition],
    ) -> Result<PackageItems<'a>, PackageRequestError> {
        let bounds = filament_exact::Bounds::new(
            crate::kani::abi::SCALAR_HARNESS_LIMITS,
            filament_exact::Cancel::new(),
        );
        let storage =
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 65_536);
        PackageItems::new(source, package, positions, &bounds, &storage)
    }

    fn negotiate_contract_package(
        source: &CheckedPackageV2,
        package: &filament_contract_model::ContractPackageV1,
        positions: &[ContractRequestPosition],
        envelope: &BackendProviderEnvelope,
    ) -> Result<Vec<ContractItemSettlement>, crate::routed::capability::ContractNegotiationError>
    {
        let mut context = generation_context();
        negotiate_contract_package_bounded(source, package, positions, &mut context, envelope)
    }

    fn generation_context() -> crate::kani::generate::context::GenerationContext {
        crate::kani::generate::context::GenerationContext::new(
            filament_exact::Bounds::new(
                crate::kani::abi::SCALAR_HARNESS_LIMITS,
                filament_exact::Cancel::new(),
            ),
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 65_536),
        )
    }

    fn lower_for_test(
        checked: &CheckedPackageV2,
        requested: &[CheckedNodeId],
        profile: &CompleteLoweringProfileV2,
    ) -> filament_contract_model::CompleteLoweringResultV2 {
        let bounds = filament_exact::Bounds::new(
            crate::kani::abi::SCALAR_HARNESS_LIMITS,
            filament_exact::Cancel::new(),
        );
        let storage =
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 65_536);
        checked
            .lower(requested, profile, &bounds, &storage)
            .expect("test request remains within explicit bounded owners")
    }

    fn negotiate_backend_provider(
        envelope: &BackendProviderEnvelope,
    ) -> Result<
        Vec<crate::routed::capability::ItemSettlement>,
        crate::routed::capability::EnvelopeRefusal,
    > {
        let mut context = generation_context();
        negotiate_backend_provider_bounded(&mut context, envelope)
    }

    /// The FSL requirement item and record for every `OwnResult` driver position: the result
    /// bound is the semantic type of the selected conversion, or of the application when there is
    /// none, and the path condition is empty.
    fn projected_requirements(
        checked: &CheckedPackageV2,
        positions: &[ContractRequestPosition],
    ) -> std::collections::BTreeMap<usize, RoutedRequirement> {
        let semantic_type = |node: &CheckedNodeId| {
            checked
                .resolved_graph()
                .nodes
                .iter()
                .find(|candidate| &candidate.node_id == node)
                .map(|candidate| candidate.semantic_type.clone())
        };
        positions
            .iter()
            .filter(|position| !matches!(position, ContractRequestPosition::ContextRoot { .. }))
            .enumerate()
            .filter_map(|(index, position)| {
                let ContractRequestPosition::DriverItem {
                    result_selection:
                        ContractDriverResultSelection::OwnResult {
                            application,
                            conversion,
                        },
                    ..
                } = position
                else {
                    return None;
                };
                let result_bound =
                    semantic_type(&conversion.as_ref().unwrap_or(application).node_id)?;
                Some((
                    index,
                    RoutedRequirement {
                        occurrence: RequirementOccurrence::from(application),
                        result_bound,
                        conversion_context: conversion.as_ref().map(RequirementOccurrence::from),
                        path_condition: Vec::new(),
                    },
                ))
            })
            .collect()
    }

    /// `generate_routed` with each `OwnResult` item carrying its projected requirement and the
    /// context reading the matching records.
    fn generate_routed(
        source: &CheckedPackageV2,
        package: &filament_contract_model::ContractPackageV1,
        positions: &[ContractRequestPosition],
        routed: &[RoutedGenerationItem],
        contexts: &GenerationContexts<'_>,
    ) -> Result<RoutedGeneration, RoutedGenerationError> {
        let requirements = projected_requirements(source, positions);
        let records = RequirementRecords::new(
            requirements
                .values()
                .map(|requirement| {
                    (
                        requirement.occurrence.clone(),
                        RequirementRecordInput {
                            result_bound: requirement.result_bound.clone(),
                            conversion_context: requirement.conversion_context.clone(),
                            path_condition: requirement.path_condition.clone(),
                        },
                    )
                })
                .collect(),
        );
        let bound = routed
            .iter()
            .cloned()
            .map(|item| match requirements.get(&item.request_index) {
                Some(requirement) => item.with_requirement(requirement.clone()),
                None => item,
            })
            .collect::<Vec<_>>();
        let contexts = GenerationContexts {
            kani: contexts.kani.map(|kani| KaniGenerationContext {
                requirement_records: &records,
                ..kani
            }),
        };
        generate_routed_impl(
            crate::generation_context::generation_context!(),
            source,
            package,
            positions,
            &bound,
            &contexts,
        )
    }

    fn application_identity(node: &CheckedSemanticNodeV2) -> Option<&str> {
        let CheckedTerm::Application { operation, .. } = &node.body else {
            return None;
        };
        operation.identity()
    }

    fn argument_target(node: &CheckedSemanticNodeV2, index: usize) -> Option<&CheckedNodeId> {
        let CheckedTerm::Application { arguments, .. } = &node.body else {
            return None;
        };
        match arguments.get(index)? {
            CheckedTerm::Reference { target } => Some(target),
            _ => None,
        }
    }

    fn bound_member_literal(node: &CheckedSemanticNodeV2, index: usize) -> Option<&str> {
        let CheckedTerm::Aggregate { members, .. } = &node.body else {
            return None;
        };
        let CheckedTerm::Binding { value, .. } = members.get(index)? else {
            return None;
        };
        let CheckedTerm::Literal { value, .. } = value.as_ref() else {
            return None;
        };
        value.as_str()
    }

    fn oversized_function_item() -> RequestItem {
        use exact_function_fixture::{
            SOURCE_CALL, SOURCE_FUNCTION, SOURCE_PARAM_A, SOURCE_PARAM_B, code_id,
            oversized_source_bound_call_package,
        };
        let (package, ids) = oversized_source_bound_call_package();
        RequestItem {
            kind: RequestedKind::Known(CapabilityKind::ValueValidity),
            extent: Some(ExtentClassification {
                extent: Mode::Bounded,
                finite_bound_available: true,
                domains: Vec::new(),
                bounds: Vec::new(),
            }),
            named_backend: None,
            candidates: Candidates::Set(vec![Candidate::new(fsl_foundation::BackendId::new(
                "kani",
            ))]),
            kani_input: Some(KaniRequestInput::Projected(
                KaniForm::V2FunctionApplication {
                    package: std::sync::Arc::new(package),
                    function_node_id: ids.resolve(&code_id(SOURCE_FUNCTION)),
                    call_node_id: ids.resolve(&code_id(SOURCE_CALL)),
                    argument_node_ids: vec![
                        ids.resolve(&code_id(SOURCE_PARAM_A)),
                        ids.resolve(&code_id(SOURCE_PARAM_B)),
                    ],
                },
            )),
            requirements: Default::default(),
        }
    }

    #[trace("TC-030", "FR-019-AC-51")]
    #[test]
    fn first_reader_failure_wins_after_an_earlier_supported_item() {
        let (checked, ids, _) = imported_integer_function_case();
        let refused_item = RequestItem {
            kind: RequestedKind::Known(CapabilityKind::ValueValidity),
            extent: Some(ExtentClassification {
                extent: Mode::Bounded,
                finite_bound_available: true,
                domains: Vec::new(),
                bounds: Vec::new(),
            }),
            named_backend: None,
            candidates: Candidates::Set(vec![Candidate::new(fsl_foundation::BackendId::new(
                "kani",
            ))]),
            kani_input: Some(KaniRequestInput::Projected(
                KaniForm::V2FunctionApplication {
                    package: checked.into(),
                    function_node_id: ids[0].clone(),
                    call_node_id: ids[2].clone(),
                    argument_node_ids: vec![ids[3].clone()],
                },
            )),
            requirements: Default::default(),
        };
        let incomplete_item = oversized_function_item();
        let mut valid = copy_empty_bound_item(&refused_item);
        valid.candidates = Candidates::Set(vec![Candidate::new(fsl_foundation::BackendId::new(
            "process",
        ))]);
        let manifest = vec![
            crate::negotiation_descriptor! {
                identity: "kani".to_owned(),
                advertised: vec![(CapabilityKind::ValueValidity, Mode::Bounded)],
                origin: ProviderOrigin::Linked,
                profile: Default::default(),
                domains: None,
                bounds: None,
            },
            crate::negotiation_descriptor! {
                identity: "process".to_owned(),
                advertised: vec![(CapabilityKind::ValueValidity, Mode::Bounded)],
                origin: ProviderOrigin::Process,
                profile: Default::default(),
                domains: Some(Default::default()),
                bounds: None,
            },
        ];
        let envelope = |items| BackendProviderEnvelope {
            contract_version: BACKEND_PROVIDER_CONTRACT.to_owned(),
            capability_vocabulary: CAPABILITY_VOCABULARY.to_owned(),
            manifest: manifest.clone(),
            items,
        };
        let valid_result =
            negotiate_backend_provider(&envelope(vec![copy_empty_bound_item(&valid)]))
                .expect("process item settles");
        assert!(matches!(
            valid_result[0].disposition,
            crate::routed::vocabulary::SettlementDisposition::Supported { .. }
        ));
        let refused =
            negotiate_backend_provider(&envelope(vec![copy_empty_bound_item(&refused_item)]))
                .expect_err("imported package read must refuse");
        let incomplete =
            negotiate_backend_provider(&envelope(vec![copy_empty_bound_item(&incomplete_item)]))
                .expect_err("oversized package read must be incomplete");
        assert!(matches!(
            refused,
            EnvelopeRefusal::ContractPackageReadRefused { .. }
        ));
        assert!(matches!(
            incomplete,
            EnvelopeRefusal::ContractPackageReadIncomplete { .. }
        ));
        assert_eq!(
            negotiate_backend_provider(&envelope(vec![
                copy_empty_bound_item(&valid),
                copy_empty_bound_item(&refused_item),
                copy_empty_bound_item(&incomplete_item),
            ])),
            Err(refused)
        );
        assert_eq!(
            negotiate_backend_provider(&envelope(vec![valid, incomplete_item, refused_item])),
            Err(incomplete)
        );
    }

    fn imported_integer_function_case()
    -> (Box<CheckedPackageV2>, Vec<CheckedNodeId>, CheckedPackageV2) {
        let library_source = "language \"ix:native\" edition \"1-draft\";\n\
            profile v = \"filament.value.complete/v1\";\n\
            function add using v(a: Integer): Integer pure { a + a }\n";
        let library_source_id = SourceIdentity::new("test", "reader-library");
        let (library_bounds, library_storage) = test_owner_pair();
        let library_exec = fsl_foundation::exec::Exec::route_root(
            &library_bounds,
            fsl_foundation::exec::StorageOwner::new(library_storage, "test.geometry_library"),
        );
        let library_compiled = compile_package(
            CompileRequest::new(
                crate::replay::CompileUnit {
                    source: library_source_id.clone(),
                    package_name: "test/reader-library".to_owned(),
                    path: "reader-library.native",
                    bytes: library_source.as_bytes(),
                },
                &fsl_model_intake::ModelPackageInput::new(),
                &DependencyInput::default(),
                StageLimits::default(),
                ReplayLimits::default(),
            ),
            &library_exec,
        )
        .expect("integer library compiles");
        let mut library_evidence = CheckedPackageEvidence::new();
        library_evidence.support_feature("filament.value.complete/v1");
        let library = match CheckedPackageV2::read(
            library_compiled.package().bytes(),
            CheckedPackageReadLimits::bounded(),
            &library_evidence,
        ) {
            CheckedPackageV2ReadResult::Admitted(package) => package,
            other => panic!("integer library must admit: {other:?}"),
        };
        let program_source = "language \"ix:native\" edition \"1-draft\";\n\
            profile v = \"filament.value.complete/v1\";\n\
            import \"test/reader-library\" as g;\n\
            function q using v(a: Integer): Integer pure { a + g::add(a) }\n\
            function r using v(a: Integer): Integer pure { q(a) }\n";
        let dependencies = DependencyInput::new([SuppliedLibrary {
            identity: "test/reader-library".to_owned(),
            source: library_source_id,
            path: "reader-library.native".to_owned(),
            bytes: library_source.as_bytes().to_vec(),
        }])
        .expect("one imported library");
        let (program_bounds, program_storage) = test_owner_pair();
        let program_exec = fsl_foundation::exec::Exec::route_root(
            &program_bounds,
            fsl_foundation::exec::StorageOwner::new(program_storage, "test.reader_program"),
        );
        let program = compile_package(
            CompileRequest::new(
                crate::replay::CompileUnit {
                    source: SourceIdentity::new("test", "reader-program"),
                    package_name: "reader-program".to_owned(),
                    path: "reader-program.native",
                    bytes: program_source.as_bytes(),
                },
                &fsl_model_intake::ModelPackageInput::new(),
                &dependencies,
                StageLimits::default(),
                ReplayLimits::default(),
            ),
            &program_exec,
        )
        .expect("imported integer call compiles");
        let mut evidence = CheckedPackageEvidence::new();
        evidence.support_feature("filament.value.complete/v1");
        let library_copy = (*library).clone();
        evidence
            .insert_dependency_package("test/reader-library", std::sync::Arc::new(*library))
            .expect("retain imported library");
        let checked = match CheckedPackageV2::read(
            program.package().bytes(),
            CheckedPackageReadLimits::bounded(),
            &evidence,
        ) {
            CheckedPackageV2ReadResult::Admitted(package) => package,
            other => panic!("imported integer program must admit: {other:?}"),
        };
        let function = checked
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.declaration.as_ref().is_some_and(|declaration| {
                    declaration.qualified_name.len() == 1
                        && declaration.qualified_name[0].as_ref() == "q"
                })
            })
            .expect("q function");
        let function_id = function.node_id.clone();
        let CheckedTerm::Aggregate { members, .. } = &function.body else {
            panic!("function body members");
        };
        let body_id = members
            .iter()
            .find_map(|member| match member {
                CheckedTerm::Binding { name, value, .. } if name.as_ref() == "body" => {
                    match value.as_ref() {
                        CheckedTerm::Reference { target } => Some(target.clone()),
                        _ => None,
                    }
                }
                _ => None,
            })
            .expect("body binding references a node");
        let call = checked
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                application_identity(node) == Some("filament.op.function.call")
                    && argument_target(node, 0) == Some(&function_id)
            })
            .expect("r calls q");
        let call_id = call.node_id.clone();
        let argument_id = argument_target(call, 1).expect("call argument id").clone();
        (
            checked,
            vec![function_id, body_id, call_id, argument_id],
            library_copy,
        )
    }

    #[trace("TC-030", "FR-019-AC-54")]
    #[test]
    fn imported_function_reader_refusal_is_whole_envelope() {
        let (checked, ids, library) = imported_integer_function_case();
        let requested = [ids[1].clone(), ids[2].clone()];
        let lowered = lower_for_test(&checked, &requested, &routed_contract_lowering_profile());
        let direct = ContractPackageWireV1::read(
            lowered.package.canonical_bytes().expect("lowered bytes"),
            CheckedPackageReadLimits::bounded(),
            &ContractDependencies::new(),
        );
        let ContractPackageReadResult::Refused(expected) = direct else {
            panic!("missing imported package must refuse: {direct:?}");
        };
        assert_eq!(expected.code, CheckedPackageRefusalCode::MissingImport);
        let wrong = admitted_source(SOURCE);
        let mut dependencies = ContractDependencies::new();
        dependencies.insert(
            "test/reader-library",
            ContractDependencyInput {
                identity: "test/reader-library",
                package: &wrong,
            },
        );
        let stale = ContractPackageWireV1::read(
            lowered.package.canonical_bytes().expect("lowered bytes"),
            CheckedPackageReadLimits::bounded(),
            &dependencies,
        );
        let ContractPackageReadResult::Refused(stale) = stale else {
            panic!("wrong admitted dependency must refuse: {stale:?}");
        };
        assert_ne!(wrong, library);
        assert!(!stale.loci.is_empty(), "{stale:?}");
        let projected = crate::routed::capability::project_contract_package_refusal(&stale);
        let wire = serde_json::to_value(projected).expect("serialize dependency mismatch");
        assert_eq!(wire["loci"], serde_json::to_value(&stale.loci).unwrap());
        assert!(wire.get("expected").is_none());
        assert!(wire.get("actual").is_none());
        let item = RequestItem {
            kind: RequestedKind::Known(CapabilityKind::ValueValidity),
            extent: Some(ExtentClassification {
                extent: Mode::Bounded,
                finite_bound_available: true,
                domains: Vec::new(),
                bounds: Vec::new(),
            }),
            named_backend: None,
            candidates: Candidates::Set(vec![Candidate::new(fsl_foundation::BackendId::new(
                "kani",
            ))]),
            kani_input: Some(KaniRequestInput::Projected(
                KaniForm::V2FunctionApplication {
                    package: checked.into(),
                    function_node_id: ids[0].clone(),
                    call_node_id: ids[2].clone(),
                    argument_node_ids: vec![ids[3].clone()],
                },
            )),
            requirements: Default::default(),
        };
        let result = negotiate_backend_provider(&BackendProviderEnvelope {
            contract_version: BACKEND_PROVIDER_CONTRACT.to_owned(),
            capability_vocabulary: CAPABILITY_VOCABULARY.to_owned(),
            manifest: vec![crate::negotiation_descriptor! {
                identity: "kani".to_owned(),
                advertised: vec![(CapabilityKind::ValueValidity, Mode::Bounded)],
                origin: ProviderOrigin::Linked,
                profile: Default::default(),
                domains: None,
                bounds: None,
            }],
            items: vec![item],
        });
        let Err(EnvelopeRefusal::ContractPackageReadRefused { refusal }) = result else {
            panic!("reader refusal must stop negotiation: {result:?}");
        };
        assert_eq!(refusal.code, expected.code);
        assert_eq!(refusal.loci, expected.loci);
        assert_eq!(refusal.cause, expected.cause);
        assert_eq!(refusal.locus.as_ref(), expected.locus.as_ref());
        assert_eq!(
            refusal.contract_version.as_deref(),
            expected.contract_version.as_deref()
        );
        assert_eq!(
            refusal.document_pointer.as_deref(),
            expected.document_pointer.as_ref().map(|path| path.as_str())
        );
        assert_eq!(refusal.extension_detail, expected.extension_detail);
        assert_eq!(refusal.protocol_detail, expected.protocol_detail);
        let serialized = serde_json::to_value(&refusal).expect("serialize reader projection");
        assert_eq!(
            serialized["code"],
            serde_json::to_value(expected.code).unwrap()
        );
        assert_eq!(
            serialized["loci"],
            serde_json::to_value(&expected.loci).unwrap()
        );
        assert_eq!(
            serialized["cause"],
            serde_json::to_value(expected.cause).unwrap()
        );
        assert_eq!(
            serialized["locus"],
            serde_json::to_value(&expected.locus).unwrap()
        );
        assert_eq!(
            serialized["contract_version"],
            serde_json::to_value(&expected.contract_version).unwrap()
        );
        assert_eq!(
            serialized["document_pointer"],
            serde_json::to_value(&expected.document_pointer).unwrap()
        );
        assert_eq!(
            serialized["extension_detail"],
            serde_json::to_value(&expected.extension_detail).unwrap()
        );
        assert_eq!(
            serialized["protocol_detail"],
            serde_json::to_value(&expected.protocol_detail).unwrap()
        );
        assert!(serialized.get("path").is_none());
        assert!(serialized.get("expected").is_none());
        assert!(serialized.get("actual").is_none());
        assert!(serialized.get("expected_node_id").is_none());
    }

    const SOURCE: &str = "language \"ix:native\" edition \"1-draft\";\n\
        profile v = \"filament.value.complete/v1\";\n\
        function f using v(a: Int[0, 9]): Boolean pure { a = a }\n";

    /// A lowered package's own node identities. Package identity is structural: the source name
    /// and lock alone do not tell two packages of one name apart, their node identities do.
    fn package_node_ids(
        package: &filament_contract_model::ContractPackageV1,
    ) -> Vec<CheckedNodeId> {
        package
            .wire()
            .semantic_graph
            .nodes
            .iter()
            .map(|node| node.node_id.clone())
            .collect()
    }

    fn admitted_source(source: &str) -> CheckedPackageV2 {
        admitted_named_source("package-items", source)
    }

    /// Admits `source` as the package `name`, whose one source file is `<name>.native`. Package
    /// identity is its name and lock, so another name is another admitted package.
    fn admitted_named_source(name: &str, source: &str) -> CheckedPackageV2 {
        admitted_source_with_identity(name, &format!("{name}.native"), source)
    }

    fn admitted_source_with_identity(name: &str, identity: &str, source: &str) -> CheckedPackageV2 {
        let path = format!("{name}.native");
        let (bounds, storage) = test_owner_pair();
        let exec = fsl_foundation::exec::Exec::route_root(
            &bounds,
            fsl_foundation::exec::StorageOwner::new(storage, "test.admitted_source"),
        );
        let compiled = compile_package(
            CompileRequest::new(
                crate::replay::CompileUnit {
                    source: SourceIdentity::new("test", identity),
                    package_name: name.to_owned(),
                    path: &path,
                    bytes: source.as_bytes(),
                },
                &fsl_model_intake::ModelPackageInput::new(),
                &DependencyInput::default(),
                StageLimits::default(),
                ReplayLimits::default(),
            ),
            &exec,
        )
        .expect("FSL compiles the source");
        let mut evidence = CheckedPackageEvidence::new();
        evidence.support_feature("filament.value.complete/v1");
        match CheckedPackageV2::read(
            compiled.package().bytes(),
            CheckedPackageReadLimits::bounded(),
            &evidence,
        ) {
            CheckedPackageV2ReadResult::Admitted(package) => *package,
            other => panic!("IR must admit FSL output: {other:?}"),
        }
    }

    fn profile() -> CompleteLoweringProfileV2 {
        CompleteLoweringProfileV2 {
            reference: LoweringProfileRef {
                authority: "filament".into(),
                identity: "complete-v1".into(),
            },
            required_source_selections: Vec::new(),
            supported_tags: [
                CheckedNodeTag::ScalarType,
                CheckedNodeTag::CompositeType,
                CheckedNodeTag::BoundedDomain,
                CheckedNodeTag::Value,
                CheckedNodeTag::Expression,
                CheckedNodeTag::Function,
                CheckedNodeTag::Model,
                CheckedNodeTag::Relation,
                CheckedNodeTag::State,
                CheckedNodeTag::Temporal,
                CheckedNodeTag::Protocol,
                CheckedNodeTag::Claim,
                CheckedNodeTag::Correspondence,
            ]
            .into(),
            require_bounds: false,
        }
    }

    fn drivers(node_ids: &[CheckedNodeId]) -> Vec<ContractRequestPosition> {
        node_ids
            .iter()
            .cloned()
            .map(|node_id| ContractRequestPosition::DriverItem {
                node_id,
                result_selection: ContractDriverResultSelection::NotApplicable,
            })
            .collect()
    }

    fn excluded_fixture() -> (
        CheckedPackageV2,
        filament_contract_model::ContractPackageV1,
        Vec<ContractRequestPosition>,
        CheckedNodeId,
        CheckedNodeId,
    ) {
        let source = admitted_source(SOURCE);
        let function = source
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.declaration.as_ref().is_some_and(|declaration| {
                    declaration.qualified_name.len() == 1
                        && declaration.qualified_name[0].as_ref() == "f"
                })
            })
            .expect("function")
            .node_id
            .clone();
        let excluded = source_function_body(&source, "f");
        let positions = vec![
            ContractRequestPosition::DriverItem {
                node_id: function.clone(),
                result_selection: ContractDriverResultSelection::NotApplicable,
            },
            ContractRequestPosition::Excluded {
                node_id: excluded.clone(),
            },
            ContractRequestPosition::DriverItem {
                node_id: function.clone(),
                result_selection: ContractDriverResultSelection::NotApplicable,
            },
        ];
        let requested = positions
            .iter()
            .map(|position| position.node_id().clone())
            .collect::<Vec<_>>();
        let lowered = lower_for_test(&source, &requested, &profile());
        let admitted = match ContractPackageWireV1::read(
            lowered.package.canonical_bytes().expect("FR-330 bytes"),
            CheckedPackageReadLimits::bounded(),
            &ContractDependencies::new(),
        ) {
            ContractPackageReadResult::Admitted(package) => *package,
            other => panic!("FR-330 admission: {other:?}"),
        };
        (source, admitted, positions, function, excluded)
    }

    #[trace("TC-053", "FR-039-AC-9")]
    #[test]
    fn excluded_position_keeps_accounting_and_driver_index() {
        let (source, admitted, positions, function, excluded) = excluded_fixture();
        let items =
            package_items(&source, &admitted, &positions).expect("all positions correspond");
        assert!(items.driver_node(3).is_none());
        assert_eq!(items.bound_count(), 2);
        assert_eq!(items.driver_node(1), Some(&excluded));
        assert_eq!(items.driver_node(2), Some(&function));
        for changed in [
            positions[..1]
                .iter()
                .chain(&positions[2..])
                .cloned()
                .collect::<Vec<_>>(),
            {
                let mut extra = positions.clone();
                extra.insert(1, positions[1].clone());
                extra
            },
            {
                let mut wrong = positions.clone();
                wrong[1] = ContractRequestPosition::Excluded {
                    node_id: function.clone(),
                };
                wrong
            },
        ] {
            let expected = if changed.len() == positions.len() {
                PackageRequestError::AccountingIdentity {
                    accounting_index: 1,
                    requested: function.clone(),
                    accounted: excluded.clone(),
                }
            } else {
                PackageRequestError::Count {
                    requested: changed.len(),
                    accounted: positions.len(),
                }
            };
            assert_eq!(
                package_items(&source, &admitted, &changed).err(),
                Some(expected.clone())
            );
            assert_eq!(
                negotiate_contract_package(
                    &source,
                    &admitted,
                    &changed,
                    &empty_backend_request(2, &admitted_source(SOURCE), &function)
                )
                .err(),
                Some(crate::routed::capability::ContractNegotiationError::Package(expected))
            );
        }
    }

    #[trace("TC-053", "FR-039-AC-9")]
    #[test]
    fn source_name_and_lock_must_match_admitted_accounting() {
        let (source, admitted, positions, _, _) = excluded_fixture();
        let other_name = admitted_named_source("other-package", SOURCE);
        let other_lock = admitted_source_with_identity("package-items", "other.native", SOURCE);
        assert_ne!(other_name.name(), source.name());
        assert_ne!(other_lock.lock(), source.lock());

        for wrong in [&other_name, &other_lock] {
            assert!(matches!(
                package_items(wrong, &admitted, &positions),
                Err(PackageRequestError::SourceMismatch { expected, actual })
                    if expected.name.as_ref() == source.name()
                        && expected.lock == *source.lock()
                        && actual.name.as_ref() == wrong.name()
                        && actual.lock == *wrong.lock()
            ));
        }
    }

    #[trace("TC-053", "FR-039-AC-9")]
    #[test]
    fn excluded_position_refuses_function_oracle_before_claim_or_artifact() {
        use crate::oracle::claim::OracleGenerationError;
        use crate::oracle::function::{
            ExactFunctionBody, ExactFunctionDeclaration, ExactFunctionItem,
        };
        use crate::oracle::operator_catalog::IntegerOperator;
        let (source, admitted, positions, _, excluded) = excluded_fixture();
        let result = generate_exact_function_oracles(
            &source,
            &admitted,
            &positions,
            &[],
            &[],
            &[1],
            &[ExactFunctionItem {
                call_node_id: excluded.clone(),
                function: "f".to_owned(),
                argument_node_ids: Vec::new(),
            }],
        );
        assert!(
            matches!(result, Err(OracleGenerationError::PackageRequest(PackageRequestError::ExcludedDriverIndex { request_index: 1, node_id })) if node_id == excluded)
        );
        let declaration = ExactFunctionDeclaration {
            node_id: excluded.clone(),
            name: "f".to_owned(),
            parameters: Vec::new(),
            result_type: excluded.clone(),
            body: ExactFunctionBody::Scalar {
                operator: IntegerOperator::Add,
            },
            capability_requirements: Vec::new(),
        };
        let declaration_result = generate_exact_function_oracles(
            &source,
            &admitted,
            &positions,
            &[1],
            &[declaration],
            &[],
            &[],
        );
        assert!(
            matches!(declaration_result, Err(OracleGenerationError::PackageRequest(PackageRequestError::ExcludedDriverIndex { request_index: 1, node_id })) if node_id == excluded)
        );
    }

    #[trace("TC-053", "FR-039-AC-9")]
    #[test]
    fn excluded_position_refuses_equality_oracle_before_claim_or_artifact() {
        use crate::oracle::claim::OracleGenerationError;
        use crate::oracle::equality::{
            CompositeEqualityItem, EqualityOperandDescriptor, EqualityOperatorKind,
        };
        let (source, admitted, positions, _, excluded) = excluded_fixture();
        let result = generate_composite_equality_oracles(
            &admitted,
            Some(&source),
            None,
            &positions,
            &[1],
            &[CompositeEqualityItem {
                node_id: excluded.clone(),
                operator: EqualityOperatorKind::Equal,
                left: EqualityOperandDescriptor::typed(excluded.clone()),
                right: EqualityOperandDescriptor::typed(excluded.clone()),
            }],
            Default::default(),
        );
        assert!(
            matches!(result, Err(OracleGenerationError::PackageRequest(PackageRequestError::ExcludedDriverIndex { request_index: 1, node_id })) if node_id == excluded)
        );
    }

    #[trace("TC-053", "FR-039-AC-9")]
    #[test]
    fn excluded_position_refuses_scalar_oracle_before_claim_or_artifact() {
        use crate::oracle::scalar::ContractScalarError;
        let (source, admitted, positions, _, excluded) = excluded_fixture();
        let result = generate_contract_scalar_oracles(&source, &admitted, &positions, &[1]);
        assert!(
            matches!(result, Err(ContractScalarError::Request(PackageRequestError::ExcludedDriverIndex { request_index: 1, node_id })) if node_id == excluded)
        );
    }

    #[trace("TC-053", "FR-039-AC-10")]
    #[test]
    fn excluded_position_ends_context_span_and_orphans_following_root() {
        let (source, _, positions, function, _) = excluded_fixture();
        let admit = |positions: &[ContractRequestPosition]| {
            let requested = positions
                .iter()
                .map(|position| position.node_id().clone())
                .collect::<Vec<_>>();
            let lowered = lower_for_test(&source, &requested, &profile());
            match ContractPackageWireV1::read(
                lowered.package.canonical_bytes().expect("FR-330 bytes"),
                CheckedPackageReadLimits::bounded(),
                &ContractDependencies::new(),
            ) {
                ContractPackageReadResult::Admitted(package) => package,
                other => panic!("FR-330 admission: {other:?}"),
            }
        };
        let mut before = positions.clone();
        before.insert(
            1,
            ContractRequestPosition::ContextRoot {
                node_id: function.clone(),
            },
        );
        let admitted_before = admit(&before);
        let items = package_items(&source, &admitted_before, &before).expect("owned context");
        assert!(items.has_context_root(0, &function));
        assert_eq!(items.bound_driver_index(1), Some(2));

        let mut after = positions;
        after.insert(
            2,
            ContractRequestPosition::ContextRoot {
                node_id: function.clone(),
            },
        );
        let admitted_after = admit(&after);
        assert!(matches!(
            package_items(&source, &admitted_after, &after),
            Err(PackageRequestError::OrphanContextRoot { accounting_index: 2, node_id }) if node_id == function
        ));
        assert!(matches!(
            negotiate_contract_package(
                &source,
                &admitted_after,
                &after,
                &empty_backend_request(2, &source, &function)
            ),
            Err(
                crate::routed::capability::ContractNegotiationError::Package(
                    PackageRequestError::OrphanContextRoot {
                        accounting_index: 2,
                        ..
                    }
                )
            )
        ));
    }

    #[trace("TC-030", "FR-019-AC-53")]
    #[test]
    fn excluded_position_consumes_no_envelope_item_and_preserves_both_indices() {
        let (source, admitted, positions, function, excluded) = excluded_fixture();
        assert!(matches!(
            &admitted.wire().feature_accounting[1],
            ContractFeatureRecordV1::Lowered { node_id } if node_id == &excluded
        ));
        let envelope = empty_backend_request(2, &source, &function);
        let settled = negotiate_contract_package(&source, &admitted, &positions, &envelope)
            .expect("two bound items");
        assert_eq!(settled.len(), 2);
        assert!(settled.iter().all(|item| item.node_id != excluded));
        assert_eq!(crate::oracle::function::take_function_preflight_reads(), 0);
        assert_eq!(
            settled
                .iter()
                .map(|item| item.request_index)
                .collect::<Vec<_>>(),
            vec![0, 2]
        );
        assert_eq!(
            settled
                .iter()
                .map(|item| item.backend.as_ref().expect("lowered").request_index)
                .collect::<Vec<_>>(),
            vec![0, 2]
        );
        let mut with_context = positions.clone();
        with_context.insert(
            1,
            ContractRequestPosition::ContextRoot {
                node_id: function.clone(),
            },
        );
        let roots = with_context
            .iter()
            .map(|position| position.node_id().clone())
            .collect::<Vec<_>>();
        let lowered = lower_for_test(&source, &roots, &routed_contract_lowering_profile());
        let contextual = match ContractPackageWireV1::read(
            lowered.package.canonical_bytes().expect("FR-330 bytes"),
            CheckedPackageReadLimits::bounded(),
            &ContractDependencies::new(),
        ) {
            ContractPackageReadResult::Admitted(package) => package,
            other => panic!("FR-330 admission: {other:?}"),
        };
        let contextual_settled =
            negotiate_contract_package(&source, &contextual, &with_context, &envelope)
                .expect("context root has no envelope item");
        assert_eq!(contextual_settled.len(), 2);
        assert_eq!(
            contextual_settled
                .iter()
                .map(|item| item.request_index)
                .collect::<Vec<_>>(),
            vec![0, 2]
        );
        assert_eq!(
            contextual_settled
                .iter()
                .map(|item| item.backend.as_ref().expect("lowered").request_index)
                .collect::<Vec<_>>(),
            vec![0, 2]
        );
        for count in [1, 3] {
            let error = negotiate_contract_package(
                &source,
                &admitted,
                &positions,
                &empty_backend_request(count, &source, &function),
            )
            .expect_err("envelope count");
            assert!(
                matches!(error, crate::routed::capability::ContractNegotiationError::EnvelopeItemCount { requested: 2, supplied } if supplied == count)
            );
        }
        let mut invalid_version = empty_backend_request(1, &source, &function);
        invalid_version.contract_version = "unsupported-version".to_owned();
        assert!(matches!(
            negotiate_contract_package(&source, &admitted, &positions, &invalid_version),
            Err(
                crate::routed::capability::ContractNegotiationError::Envelope(
                    EnvelopeRefusal::InvalidCapability {
                        member: "contract_version",
                        ..
                    }
                )
            )
        ));
    }

    #[trace("TC-030", "FR-019-AC-53")]
    #[test]
    fn kani_function_after_excluded_position_settles_at_driver_index() {
        assert_kani_function_with_exclusion(false);
    }

    #[trace("TC-030", "FR-019-AC-53")]
    #[test]
    fn excluded_position_before_function_body_preserves_body_driver_index() {
        assert_kani_function_with_exclusion(true);
    }

    fn assert_kani_function_with_exclusion(before_body: bool) {
        use exact_function_fixture::{
            SOURCE_BODY, SOURCE_CALL, SOURCE_FUNCTION, SOURCE_PARAM_A, SOURCE_PARAM_B, code_id,
            source_bound_call_package,
        };
        let (checked, ids) = source_bound_call_package().admit_resolved();
        let body = ids.resolve(&code_id(SOURCE_BODY));
        let function = ids.resolve(&code_id(SOURCE_FUNCTION));
        let call = ids.resolve(&code_id(SOURCE_CALL));
        let roots = if before_body {
            [function.clone(), body.clone(), call.clone()]
        } else {
            [body.clone(), function.clone(), call.clone()]
        };
        let lowered = lower_for_test(&checked, &roots, &routed_contract_lowering_profile());
        let admitted = match ContractPackageWireV1::read(
            lowered.package.canonical_bytes().expect("FR-330 bytes"),
            CheckedPackageReadLimits::bounded(),
            &ContractDependencies::new(),
        ) {
            ContractPackageReadResult::Admitted(package) => package,
            other => panic!("FR-330 admission: {other:?}"),
        };
        assert!(matches!(
            &admitted.wire().feature_accounting[usize::from(!before_body)],
            ContractFeatureRecordV1::Lowered { node_id } if node_id == &function
        ));
        let bound_body = ContractRequestPosition::DriverItem {
            node_id: body.clone(),
            result_selection: ContractDriverResultSelection::NotApplicable,
        };
        let excluded_function = ContractRequestPosition::Excluded {
            node_id: function.clone(),
        };
        let positions = [
            if before_body {
                excluded_function.clone()
            } else {
                bound_body.clone()
            },
            if before_body {
                bound_body
            } else {
                excluded_function
            },
            ContractRequestPosition::DriverItem {
                node_id: call.clone(),
                result_selection: ContractDriverResultSelection::NotApplicable,
            },
        ];
        let mut envelope = empty_backend_request(2, &checked, &body);
        envelope.manifest.push(crate::negotiation_descriptor! {
            identity: "kani".to_owned(),
            advertised: vec![(CapabilityKind::ValueValidity, Mode::Bounded)],
            origin: ProviderOrigin::Linked,
            profile: Default::default(),
            domains: None,
            bounds: None,
        });
        envelope.items[1] = RequestItem {
            kind: RequestedKind::Known(CapabilityKind::ValueValidity),
            extent: Some(ExtentClassification {
                extent: Mode::Bounded,
                finite_bound_available: true,
                domains: Vec::new(),
                bounds: Vec::new(),
            }),
            named_backend: None,
            candidates: Candidates::Set(vec![Candidate::new(fsl_foundation::BackendId::new(
                "kani",
            ))]),
            kani_input: Some(KaniRequestInput::Projected(
                KaniForm::V2FunctionApplication {
                    package: std::sync::Arc::new(checked),
                    function_node_id: function.clone(),
                    call_node_id: call,
                    argument_node_ids: vec![
                        ids.resolve(&code_id(SOURCE_PARAM_A)),
                        ids.resolve(&code_id(SOURCE_PARAM_B)),
                    ],
                },
            )),
            requirements: Default::default(),
        };
        assert!(crate::routed::capability::take_package_classifier_indices().is_empty());
        assert!(crate::oracle::function::take_function_preflight_indices().is_empty());
        assert_eq!(crate::oracle::function::take_function_preflight_reads(), 0);
        let checked = match &envelope.items[1].kani_input {
            Some(KaniRequestInput::Projected(KaniForm::V2FunctionApplication {
                package, ..
            })) => package.as_ref(),
            _ => unreachable!("bound call has a V2 source"),
        };
        let settled = negotiate_contract_package(checked, &admitted, &positions, &envelope)
            .expect("Kani settles bound call");
        assert_eq!(settled.len(), 2);
        assert_eq!(settled[0].request_index, usize::from(before_body));
        assert_eq!(settled[1].request_index, 2);
        let backend = settled[1].backend.as_ref().expect("lowered bound item");
        assert_eq!(backend.request_index, 2);
        assert!(matches!(
            backend.disposition,
            crate::routed::vocabulary::SettlementDisposition::Supported { .. }
        ));
        assert!(settled.iter().all(|item| item.node_id != function));
        assert_eq!(
            crate::routed::capability::take_package_classifier_indices(),
            vec![2]
        );
        assert_eq!(
            crate::oracle::function::take_function_preflight_indices(),
            vec![2]
        );
        assert_eq!(crate::oracle::function::take_function_preflight_reads(), 0);
    }

    #[trace("TC-033", "FR-022-AC-29", "FR-039-AC-9")]
    #[test]
    fn routed_excluded_driver_index_is_refused_before_generation() {
        let (source, admitted, positions, function, excluded) = excluded_fixture();
        let process = crate::negotiation_descriptor! {
            identity: "process".to_owned(),
            advertised: Vec::new(),
            origin: ProviderOrigin::Process,
            profile: Default::default(),
            domains: None,
            bounds: None,
        };
        let route = |request_index, node_id| {
            RoutedGenerationItem::from_descriptor(
                request_index,
                node_id,
                Candidate::new(fsl_foundation::BackendId::new(
                    process.identity().to_owned(),
                )),
                &process,
            )
            .expect("process route")
        };
        let invalid = route(1, excluded.clone());
        assert!(
            matches!(generate_routed(&source, &admitted, &positions, &[invalid], &GenerationContexts::default()), Err(crate::routed::generate::RoutedGenerationError::ExcludedDriverIndex { request_index: 1, node_id }) if node_id == excluded)
        );
        let mismatched = route(1, function.clone());
        assert!(matches!(
            generate_routed(&source, &admitted, &positions, &[mismatched], &GenerationContexts::default()),
            Err(crate::routed::generate::RoutedGenerationError::ExcludedDriverIndex { request_index: 1, node_id }) if node_id == excluded
        ));
        let valid = [route(0, function.clone()), route(2, function)];
        let generated = generate_routed(
            &source,
            &admitted,
            &positions,
            &valid,
            &GenerationContexts::default(),
        )
        .expect("bound routes");
        assert_eq!(
            generated
                .items
                .iter()
                .map(|item| item.request_index)
                .collect::<Vec<_>>(),
            vec![0, 2]
        );
    }

    fn source_call_arguments(
        checked: &CheckedPackageV2,
        call_id: &CheckedNodeId,
    ) -> Vec<CheckedNodeId> {
        let CheckedTerm::Application { arguments, .. } =
            checked.term(call_id).expect("checked source call")
        else {
            panic!("source call arguments");
        };
        arguments
            .iter()
            .skip(1)
            .map(|argument| {
                crate::oracle::function::reference_node_id(
                    argument,
                    checked.resolved_graph().nodes.iter(),
                )
                .expect("call argument reference")
                .clone()
            })
            .collect()
    }

    #[trace("TC-030", "FR-019-AC-50", "FR-039-AC-5")]
    #[test]
    fn admitted_function_settlement_does_not_read_again() {
        assert_admitted_function_settlement(false);
    }

    #[trace("TC-030", "FR-019-AC-50", "FR-039-AC-5")]
    #[test]
    fn admitted_function_settlement_with_context_root_is_supported() {
        assert_admitted_function_settlement(true);
    }

    fn assert_admitted_function_settlement(context_first: bool) {
        use exact_function_fixture::{
            SOURCE_BODY, SOURCE_CALL, SOURCE_FUNCTION, SOURCE_PARAM_A, SOURCE_PARAM_B, code_id,
            source_bound_call_package,
        };
        let (checked, ids) = source_bound_call_package().admit_resolved();
        let function = ids.resolve(&code_id(SOURCE_FUNCTION));
        let body = ids.resolve(&code_id(SOURCE_BODY));
        let call = ids.resolve(&code_id(SOURCE_CALL));
        let mut requested = vec![body.clone(), call.clone()];
        if context_first {
            requested.insert(0, function.clone());
        }
        let lowered = lower_for_test(&checked, &requested, &routed_contract_lowering_profile());
        let admitted = match ContractPackageWireV1::read(
            lowered.package.canonical_bytes().expect("lowered bytes"),
            CheckedPackageReadLimits::bounded(),
            &ContractDependencies::new(),
        ) {
            ContractPackageReadResult::Admitted(package) => package,
            other => panic!("package must admit: {other:?}"),
        };
        let request = RequestItem {
            kind: RequestedKind::Known(CapabilityKind::ValueValidity),
            extent: Some(ExtentClassification {
                extent: Mode::Bounded,
                finite_bound_available: true,
                domains: Vec::new(),
                bounds: Vec::new(),
            }),
            named_backend: None,
            candidates: Candidates::Set(vec![Candidate::new(fsl_foundation::BackendId::new(
                "kani",
            ))]),
            kani_input: Some(KaniRequestInput::Projected(
                KaniForm::V2FunctionApplication {
                    package: std::sync::Arc::new(checked),
                    function_node_id: function.clone(),
                    call_node_id: call,
                    argument_node_ids: vec![
                        ids.resolve(&code_id(SOURCE_PARAM_A)),
                        ids.resolve(&code_id(SOURCE_PARAM_B)),
                    ],
                },
            )),
            requirements: Default::default(),
        };
        let mut envelope = empty_backend_request(
            2,
            match &request.kani_input {
                Some(KaniRequestInput::Projected(KaniForm::V2FunctionApplication {
                    package,
                    ..
                })) => package,
                _ => unreachable!(),
            },
            &body,
        );
        envelope.manifest.push(crate::negotiation_descriptor! {
            identity: "kani".to_owned(),
            advertised: vec![(CapabilityKind::ValueValidity, Mode::Bounded)],
            origin: ProviderOrigin::Linked,
            profile: Default::default(),
            domains: None,
            bounds: None,
        });
        envelope.items[1] = request;
        assert_eq!(crate::oracle::function::take_function_preflight_reads(), 0);
        let mut positions = drivers(&requested);
        if context_first {
            positions[0] = ContractRequestPosition::ContextRoot {
                node_id: function.clone(),
            };
        }
        let checked = match &envelope.items[1].kani_input {
            Some(KaniRequestInput::Projected(KaniForm::V2FunctionApplication {
                package, ..
            })) => package.as_ref(),
            _ => unreachable!("bound call has a V2 source"),
        };
        let result = negotiate_contract_package(checked, &admitted, &positions, &envelope)
            .expect("admitted package settles");
        assert!(
            matches!(result[1].backend.as_ref().map(|item| &item.disposition), Some(crate::routed::vocabulary::SettlementDisposition::Supported { backend }) if backend == "kani")
        );
        assert_eq!(
            crate::oracle::function::take_function_preflight_reads(),
            0,
            "FR-330 must not call the internal V1 reader"
        );
    }

    /// One envelope indexes each admitted package instance's function graph once.
    #[trace("FR-019-AC-25", "TC-030")]
    #[test]
    fn function_preflight_graph_index_is_shared_only_within_one_package_instance() {
        use exact_function_fixture::{
            SOURCE_CALL, SOURCE_FUNCTION, SOURCE_OTHER_FUNCTION, SOURCE_PARAM_A, SOURCE_PARAM_B,
            ac11_classifier_package, code_id, source_bound_call_package,
        };

        let (shared, shared_ids) = source_bound_call_package().admit_resolved();
        let (different, different_ids) = ac11_classifier_package().admit_resolved();
        assert_ne!(
            shared.resolved_graph().nodes,
            different.resolved_graph().nodes
        );
        assert_eq!(
            shared_ids.resolve(&code_id(SOURCE_CALL)),
            different_ids.resolve(&code_id(SOURCE_CALL)),
            "heterogeneous packages retain an overlapping checked call ID"
        );
        let foreign_view = crate::oracle::function::FunctionPreflightGraph::new(&different);
        let (bounds, storage) = test_owner_pair();
        assert!(matches!(
            crate::oracle::function::checked_integer_function_application_is_supported_with_graph(
                &shared,
                &foreign_view,
                &shared_ids.resolve(&code_id(SOURCE_FUNCTION)),
                &shared_ids.resolve(&code_id(SOURCE_CALL)),
                &[
                    shared_ids.resolve(&code_id(SOURCE_PARAM_A)),
                    shared_ids.resolve(&code_id(SOURCE_PARAM_B)),
                ],
                None,
                &bounds,
                &storage,
            ),
            Ok(false)
        ));
        let _ = crate::oracle::function::take_function_preflight_graph_visits();
        let _ = crate::oracle::function::take_function_preflight_graph_lookup_comparisons();
        // Cloned requests share the admitted instance; independently admitted packages with
        // overlapping identities remain separate.
        let expected_visits =
            shared.resolved_graph().nodes.len() + different.resolved_graph().nodes.len();
        let max_graph_nodes = shared
            .resolved_graph()
            .nodes
            .len()
            .max(different.resolved_graph().nodes.len());
        let first = RequestItem {
            kind: RequestedKind::Known(CapabilityKind::ValueValidity),
            extent: Some(ExtentClassification {
                extent: Mode::Bounded,
                finite_bound_available: true,
                domains: Vec::new(),
                bounds: Vec::new(),
            }),
            named_backend: None,
            candidates: Candidates::Set(vec![Candidate::new(fsl_foundation::BackendId::new(
                "kani",
            ))]),
            kani_input: Some(KaniRequestInput::Projected(
                KaniForm::V2FunctionApplication {
                    package: std::sync::Arc::new(shared),
                    function_node_id: shared_ids.resolve(&code_id(SOURCE_FUNCTION)),
                    call_node_id: shared_ids.resolve(&code_id(SOURCE_CALL)),
                    argument_node_ids: vec![
                        shared_ids.resolve(&code_id(SOURCE_PARAM_A)),
                        shared_ids.resolve(&code_id(SOURCE_PARAM_B)),
                    ],
                },
            )),
            requirements: Default::default(),
        };
        let second = copy_empty_bound_item(&first);
        let mut wrong_callee = copy_empty_bound_item(&first);
        wrong_callee.kani_input = Some(KaniRequestInput::Projected(
            KaniForm::V2FunctionApplication {
                package: match first.kani_input.as_ref() {
                    Some(KaniRequestInput::Projected(KaniForm::V2FunctionApplication {
                        package,
                        ..
                    })) => std::sync::Arc::clone(package),
                    _ => unreachable!("first function form"),
                },
                function_node_id: shared_ids.resolve(&code_id(SOURCE_OTHER_FUNCTION)),
                call_node_id: shared_ids.resolve(&code_id(SOURCE_CALL)),
                argument_node_ids: vec![
                    shared_ids.resolve(&code_id(SOURCE_PARAM_A)),
                    shared_ids.resolve(&code_id(SOURCE_PARAM_B)),
                ],
            },
        ));
        let mut third = copy_empty_bound_item(&first);
        third.kani_input = Some(KaniRequestInput::Projected(
            KaniForm::V2FunctionApplication {
                package: std::sync::Arc::new(different),
                function_node_id: different_ids.resolve(&code_id(SOURCE_FUNCTION)),
                call_node_id: different_ids.resolve(&code_id(SOURCE_CALL)),
                argument_node_ids: vec![
                    different_ids.resolve(&code_id(SOURCE_PARAM_A)),
                    different_ids.resolve(&code_id(SOURCE_PARAM_B)),
                ],
            },
        ));
        let envelope = BackendProviderEnvelope {
            contract_version: BACKEND_PROVIDER_CONTRACT.to_owned(),
            capability_vocabulary: CAPABILITY_VOCABULARY.to_owned(),
            manifest: vec![crate::negotiation_descriptor! {
                identity: "kani".to_owned(),
                advertised: vec![(CapabilityKind::ValueValidity, Mode::Bounded)],
                origin: ProviderOrigin::Linked,
                profile: Default::default(),
                domains: None,
                bounds: None,
            }],
            items: vec![first, second, third, wrong_callee],
        };

        assert_eq!(
            crate::oracle::function::take_function_preflight_graph_visits(),
            0
        );
        let settled = negotiate_backend_provider(&envelope).expect("valid function envelope");
        assert_eq!(settled.len(), 4);
        for item in &settled[..3] {
            assert!(matches!(
                item.disposition,
                SettlementDisposition::Supported { .. }
            ));
        }
        assert!(matches!(
            settled[3].disposition,
            SettlementDisposition::InvalidRequest { .. }
        ));
        assert_eq!(
            crate::oracle::function::take_function_preflight_graph_visits(),
            expected_visits,
            "cloned requests share one index; independently admitted packages remain separate"
        );
        let lookup_work =
            crate::oracle::function::take_function_preflight_graph_lookup_comparisons();
        assert_eq!(
            lookup_work.len(),
            70,
            "every node lookup must use the indexed view"
        );
        assert!(
            lookup_work
                .iter()
                .all(|&comparisons| (1..=max_graph_nodes).contains(&comparisons)),
            "{lookup_work:?}"
        );
    }

    /// Shared outside-form packages are walked once for graph and scalar derivation.
    #[trace("TC-030")]
    #[test]
    fn routed_forms_batch_graph_lookup_and_scalar_family_derivation() {
        use crate::routed::vocabulary::{Cause, KaniFormFamily};
        use exact_function_fixture::{
            SOURCE_CALL, SOURCE_FUNCTION, ac11_classifier_package, code_id,
            source_bound_call_package,
        };

        let (checked, ids) = source_bound_call_package().admit_resolved();
        let (other, other_ids) = ac11_classifier_package().admit_resolved();
        let checked = std::sync::Arc::new(checked);
        let other = std::sync::Arc::new(other);
        let node_count = checked.resolved_graph().nodes.len() + other.resolved_graph().nodes.len();
        let call = ids.resolve(&code_id(SOURCE_CALL));
        let function = ids.resolve(&code_id(SOURCE_FUNCTION));
        let other_call = other_ids.resolve(&code_id(SOURCE_CALL));
        assert_ne!(checked.resolved_graph().nodes, other.resolved_graph().nodes);
        assert_eq!(
            call, other_call,
            "distinct packages share a checked node id"
        );
        let item =
            |package: &std::sync::Arc<CheckedPackageV2>, node_id: CheckedNodeId| RequestItem {
                kind: RequestedKind::Known(CapabilityKind::ValueValidity),
                extent: Some(ExtentClassification {
                    extent: Mode::Bounded,
                    finite_bound_available: true,
                    domains: Vec::new(),
                    bounds: Vec::new(),
                }),
                named_backend: None,
                candidates: Candidates::Set(vec![Candidate::new(fsl_foundation::BackendId::new(
                    "kani",
                ))]),
                kani_input: Some(KaniRequestInput::Projected(KaniForm::OutsideSet {
                    package: std::sync::Arc::clone(package),
                    node_id,
                })),
                requirements: Default::default(),
            };
        let envelope = BackendProviderEnvelope {
            contract_version: BACKEND_PROVIDER_CONTRACT.to_owned(),
            capability_vocabulary: CAPABILITY_VOCABULARY.to_owned(),
            manifest: vec![crate::negotiation_descriptor! {
                identity: "kani".to_owned(),
                advertised: vec![(CapabilityKind::ValueValidity, Mode::Bounded)],
                origin: ProviderOrigin::Linked,
                profile: Default::default(),
                domains: None,
                bounds: None,
            }],
            items: vec![
                item(&checked, call.clone()),
                item(&checked, function.clone()),
                item(&other, other_call),
                item(&checked, call),
                item(&checked, function),
            ],
        };
        let _ = crate::oracle::scalar::derive::take_scalar_derive_graph_visits();
        let _ = crate::oracle::function::take_function_preflight_graph_visits();
        let settled = negotiate_backend_provider(&envelope).expect("valid capability envelope");
        assert_eq!(settled.len(), 5);
        let refused_forms = settled
            .iter()
            .map(|item| match &item.disposition {
                SettlementDisposition::Unsupported {
                    cause: Cause::UnsupportedKaniForm { form, backend },
                } if backend == "kani" && form.family == KaniFormFamily::OutsideSet => {
                    form.operation_identity.as_deref()
                }
                other => panic!("expected exact outside-set refusal, got {other:?}"),
            })
            .collect::<Vec<_>>();
        assert_eq!(
            refused_forms,
            [
                Some("call"),
                Some("pure_function"),
                Some("call"),
                Some("call"),
                Some("pure_function")
            ]
        );
        assert_eq!(
            crate::oracle::scalar::derive::take_scalar_derive_graph_visits(),
            node_count
        );
        assert_eq!(
            crate::oracle::function::take_function_preflight_graph_visits(),
            node_count
        );
    }

    fn source_function_body(checked: &CheckedPackageV2, name: &str) -> CheckedNodeId {
        let function = checked
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.node_tag.as_ref() == "function"
                    && node.semantic_form.as_ref() == "pure_function"
                    && node.declaration.as_ref().is_some_and(|declaration| {
                        declaration.qualified_name.len() == 1
                            && declaration.qualified_name[0].as_ref() == name
                    })
            })
            .expect("named checked function");
        let term = checked
            .term(&function.node_id)
            .expect("checked function body");
        let body =
            crate::oracle::function::binding_value(term, "body").expect("function body binding");
        crate::oracle::function::reference_node_id(body, checked.resolved_graph().nodes.iter())
            .expect("function body reference")
            .clone()
    }

    fn occurrence(checked: &CheckedPackageV2, node_id: &CheckedNodeId) -> ContractOccurrenceKeyV1 {
        let sources = checked
            .source_map()
            .iter()
            .filter(|source| {
                &source.node_id == node_id && source.role == CheckedOccurrenceRole::Expression
            })
            .collect::<Vec<_>>();
        let [source] = sources.as_slice() else {
            panic!("one FSL expression occurrence required for selected key");
        };
        ContractOccurrenceKeyV1 {
            node_id: node_id.clone(),
            role: source.role.clone(),
            ordinal: source.ordinal,
        }
    }

    fn own_result(
        checked: &CheckedPackageV2,
        application: &CheckedNodeId,
        conversion: Option<&CheckedNodeId>,
    ) -> ContractDriverResultSelection {
        ContractDriverResultSelection::OwnResult {
            application: occurrence(checked, application),
            conversion: conversion.map(|node_id| occurrence(checked, node_id)),
        }
    }

    fn empty_backend_request(
        count: usize,
        package: &CheckedPackageV2,
        node_id: &CheckedNodeId,
    ) -> BackendProviderEnvelope {
        BackendProviderEnvelope {
            contract_version: BACKEND_PROVIDER_CONTRACT.to_owned(),
            capability_vocabulary: CAPABILITY_VOCABULARY.to_owned(),
            manifest: Vec::new(),
            items: (0..count)
                .map(|_| RequestItem {
                    kind: RequestedKind::Absent,
                    extent: None,
                    named_backend: None,
                    candidates: Candidates::Set(Vec::new()),
                    kani_input: Some(KaniRequestInput::Projected(
                        crate::routed::capability::KaniForm::OutsideSet {
                            package: std::sync::Arc::new(package.clone()),
                            node_id: node_id.clone(),
                        },
                    )),
                    requirements: Default::default(),
                })
                .collect(),
        }
    }

    fn replace_exact_node(
        value: &mut serde_json::Value,
        old: &serde_json::Value,
        new: &serde_json::Value,
    ) {
        if value == old {
            *value = new.clone();
            return;
        }
        match value {
            serde_json::Value::Array(items) => {
                for item in items {
                    replace_exact_node(item, old, new);
                }
            }
            serde_json::Value::Object(members) => {
                for member in members.values_mut() {
                    replace_exact_node(member, old, new);
                }
            }
            serde_json::Value::Null
            | serde_json::Value::Bool(_)
            | serde_json::Value::Number(_)
            | serde_json::Value::String(_) => {}
        }
    }

    /// Controls exact positions and source occurrences for FR-039-AC-2.
    #[test]
    fn admitted_fsl_positions_keep_repeated_keys_and_absent_sibling_sources() {
        let source = admitted_source(SOURCE);
        let function = source
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.declaration.as_ref().is_some_and(|declaration| {
                    declaration.qualified_name.len() == 1
                        && declaration.qualified_name[0].as_ref() == "f"
                })
            })
            .expect("FSL function node")
            .node_id
            .clone();
        let absent = CheckedNodeId {
            package: source.name().into(),
            path: vec![filament_contract_model::CheckedNodePathSegment::Name(
                "absent".into(),
            )],
            ordinal: 0,
        };
        let requested = vec![
            function.clone(),
            function.clone(),
            absent.clone(),
            function.clone(),
        ];
        let positions = vec![
            ContractRequestPosition::DriverItem {
                node_id: function.clone(),
                result_selection: ContractDriverResultSelection::NotApplicable,
            },
            ContractRequestPosition::ContextRoot {
                node_id: function.clone(),
            },
            ContractRequestPosition::DriverItem {
                node_id: absent.clone(),
                result_selection: ContractDriverResultSelection::NotApplicable,
            },
            ContractRequestPosition::DriverItem {
                node_id: function.clone(),
                result_selection: ContractDriverResultSelection::NotApplicable,
            },
        ];
        let lowered = lower_for_test(&source, &requested, &profile());
        let bytes = lowered.package.canonical_bytes().expect("FR-330 bytes");
        let admitted = match ContractPackageWireV1::read(
            bytes,
            CheckedPackageReadLimits::bounded(),
            &ContractDependencies::new(),
        ) {
            ContractPackageReadResult::Admitted(package) => package,
            other => panic!("FR-330 reader must admit IR output: {other:?}"),
        };
        let items =
            package_items(&source, &admitted, &positions).expect("positions and keys match");
        let settled = negotiate_contract_package(
            &source,
            &admitted,
            &positions,
            &empty_backend_request(3, &source, &function),
        )
        .expect("production settlement consumes the admitted package");
        assert_eq!(settled.len(), 3);
        for index in [0, 2] {
            let ContractItemSettlement { backend, .. } = &settled[index];
            assert!(
                matches!(
                    backend,
                    Some(crate::routed::capability::ItemSettlement {
                        disposition:
                            crate::routed::vocabulary::SettlementDisposition::InvalidRequest {
                                cause: crate::routed::vocabulary::Cause::AbsentKind,
                            },
                        ..
                    })
                ),
                "lowered sibling retains its own FR-019 settlement"
            );
        }
        assert!(settled[1].backend.is_none());
        for (index, settlement) in settled.iter().enumerate() {
            let accounting_index = [0, 2, 3][index];
            assert_eq!(settlement.request_index, index);
            assert_eq!(settlement.node_id, requested[accounting_index]);
            assert_eq!(
                settlement.admitted.record,
                admitted.wire().feature_accounting[accounting_index]
            );
            assert_eq!(
                settlement.admitted.occurrences,
                admitted.wire().source_map.requested_items[accounting_index].occurrences
            );
        }
        assert!(items.driver_node(3).is_none());
        assert_eq!(items.driver_node(2), Some(&function));
        assert!(matches!(
            &settled[1].admitted.record,
            ContractFeatureRecordV1::InvalidInput { node_id } if *node_id == absent
        ));
        assert!(settled[1].admitted.occurrences.is_empty());
        let process = crate::negotiation_descriptor! {
            identity: "context-test-process".to_owned(),
            advertised: Vec::new(),
            origin: ProviderOrigin::Process,
            profile: Default::default(),
            domains: None,
            bounds: None,
        };
        let routes = [function.clone(), absent.clone(), function.clone()]
            .into_iter()
            .enumerate()
            .map(|(request_index, node_id)| {
                RoutedGenerationItem::from_descriptor(
                    request_index,
                    node_id,
                    Candidate::new(fsl_foundation::BackendId::new(
                        process.identity().to_owned(),
                    )),
                    &process,
                )
                .expect("process route")
            })
            .collect::<Vec<_>>();
        let generated = generate_routed(
            &source,
            &admitted,
            &positions,
            &routes,
            &GenerationContexts::default(),
        )
        .expect("context root does not shift routed driver positions");
        assert_eq!(generated.items.len(), 3);
        for (request_index, output) in generated.items.iter().enumerate() {
            let accounting_index = [0, 2, 3][request_index];
            assert_eq!(output.request_index, request_index);
            assert_eq!(
                output.admitted.record,
                admitted.wire().feature_accounting[accounting_index]
            );
            assert_eq!(
                output.admitted.occurrences,
                admitted.wire().source_map.requested_items[accounting_index].occurrences
            );
        }
        assert_eq!(generated.items[0].output, KindOutput::Process);
        assert_eq!(generated.items[1].output, KindOutput::PackageRefused);
        assert_eq!(generated.items[2].output, KindOutput::Process);
        for index in [0, 2] {
            match items.at(index, &function).expect("lowered position") {
                PackageItem::Lowered {
                    closure,
                    occurrences,
                    ..
                } => {
                    assert_eq!(closure.root.node_id, function);
                    assert!(
                        closure
                            .nodes
                            .iter()
                            .any(|entry| entry.node.node_id == function)
                    );
                    assert!(
                        closure.nodes.len() > 1,
                        "the admitted function reaches its typed body nodes"
                    );
                    assert!(
                        !occurrences.is_empty(),
                        "FSL function has a source occurrence"
                    );
                }
                PackageItem::Refused { .. } => panic!("function must lower"),
            }
        }
        match items.at(1, &absent).expect("absent sibling position") {
            PackageItem::Refused {
                record,
                occurrences,
            } => {
                assert!(
                    matches!(record, ContractFeatureRecordV1::InvalidInput { node_id } if *node_id == absent)
                );
                assert!(occurrences.is_empty(), "absent key has no invented region");
            }
            PackageItem::Lowered { .. } => panic!("absent sibling cannot lower"),
        }
        let mut swapped = positions;
        swapped[0] = ContractRequestPosition::DriverItem {
            node_id: absent,
            result_selection: ContractDriverResultSelection::NotApplicable,
        };
        assert!(matches!(
            package_items(&source, &admitted, &swapped),
            Err(PackageRequestError::AccountingIdentity {
                accounting_index: 0,
                ..
            })
        ));
        swapped[0] = ContractRequestPosition::DriverItem {
            node_id: function.clone(),
            result_selection: ContractDriverResultSelection::NotApplicable,
        };
        swapped[1] = ContractRequestPosition::ContextRoot {
            node_id: requested[2].clone(),
        };
        assert!(matches!(
            package_items(&source, &admitted, &swapped),
            Err(PackageRequestError::AccountingIdentity {
                accounting_index: 1,
                ..
            })
        ));
        assert!(matches!(
            package_items(&source, &admitted, &drivers(&requested[..3])),
            Err(PackageRequestError::Count {
                requested: 3,
                accounted: 4,
            })
        ));
    }

    /// Controls the independently admitted operation input for FR-039-AC-1.
    #[test]
    fn independently_admitted_fsl_operations_reach_distinct_package_nodes() {
        let not_equal = SOURCE.replace("a = a", "a != a");
        let variants = [
            (SOURCE, "filament.op.integer.eq"),
            (&not_equal, "filament.op.integer.ne"),
        ];
        let mut identities = Vec::new();
        for (source_text, operation) in variants {
            let source = admitted_source(source_text);
            let expression = source
                .resolved_graph()
                .nodes
                .iter()
                .find(|node| {
                    node.node_tag.as_ref() == "expression"
                        && node.semantic_form.as_ref() == "binary"
                })
                .expect("FSL comparison expression")
                .node_id
                .clone();
            let lowered = lower_for_test(&source, std::slice::from_ref(&expression), &profile());
            let admitted = match ContractPackageWireV1::read(
                lowered.package.canonical_bytes().expect("FR-330 bytes"),
                CheckedPackageReadLimits::bounded(),
                &ContractDependencies::new(),
            ) {
                ContractPackageReadResult::Admitted(package) => package,
                other => panic!("IR must admit its own FR-330 output: {other:?}"),
            };
            let positions = drivers(std::slice::from_ref(&expression));
            let items = package_items(&source, &admitted, &positions).expect("exact request");
            match items.at(0, &expression).expect("first position") {
                PackageItem::Lowered { closure, .. } => {
                    assert_eq!(
                        serde_json::to_value(&closure.root.body)
                            .expect("checked json serializes")
                            .pointer("/operation/identity")
                            .and_then(serde_json::Value::as_str),
                        Some(operation)
                    );
                }
                PackageItem::Refused { record, .. } => panic!("comparison must lower: {record:?}"),
            }
            identities.push(package_node_ids(&admitted));
        }
        assert_ne!(
            identities[0], identities[1],
            "changed admitted operation changes the package's node identities"
        );
    }

    #[trace("FR-039-AC-1", "FR-039-AC-2", "TC-053")]
    #[test]
    fn admitted_ordering_variants_change_routed_oracle_bytes_and_keep_refused_sibling() {
        let mut emitted = Vec::new();
        for (symbol, operation, rendered) in [
            ("<", "filament.op.integer.lt", "rt::OrderingOperator::Less"),
            (
                ">",
                "filament.op.integer.gt",
                "rt::OrderingOperator::Greater",
            ),
        ] {
            let source = SOURCE.replace("a = a", &format!("a {symbol} a"));
            let checked = admitted_source(&source);
            let expression = checked
                .resolved_graph()
                .nodes
                .iter()
                .find(|node| application_identity(node) == Some(operation))
                .expect("FSL integer ordering node")
                .node_id
                .clone();
            let absent = CheckedNodeId {
                package: checked.name().into(),
                path: vec![filament_contract_model::CheckedNodePathSegment::Name(
                    "absent".into(),
                )],
                ordinal: 0,
            };
            let requested = vec![expression.clone(), absent.clone()];
            let lowered = lower_for_test(&checked, &requested, &routed_contract_lowering_profile());
            let admitted = match ContractPackageWireV1::read(
                lowered.package.canonical_bytes().expect("FR-330 bytes"),
                CheckedPackageReadLimits::bounded(),
                &ContractDependencies::new(),
            ) {
                ContractPackageReadResult::Admitted(package) => package,
                other => panic!("IR must admit the ordering package: {other:?}"),
            };
            let accounted = admitted.wire().feature_accounting[0].node_id();
            let accounted_index = admitted
                .wire()
                .source_keys
                .iter()
                .position(|key| key == accounted)
                .expect("admitted accounting key has a source entry");
            assert_eq!(
                admitted.source_key_at(accounted_index),
                filament_contract_model::ContractSourceKeyV1::from_v2_request(
                    &checked,
                    &requested[0]
                )
            );
            let descriptor = crate::negotiation_descriptor! {
                identity: "kani".to_owned(),
                advertised: Vec::new(),
                origin: ProviderOrigin::Linked,
                profile: Default::default(),
                domains: None,
                bounds: None,
            };
            let routes = [expression, absent]
                .into_iter()
                .enumerate()
                .map(|(index, node_id)| {
                    RoutedGenerationItem::from_descriptor(
                        index,
                        node_id,
                        Candidate::new(fsl_foundation::BackendId::new("kani")),
                        &descriptor,
                    )
                    .expect("linked Kani route")
                })
                .collect::<Vec<_>>();
            let contexts = GenerationContexts {
                kani: Some(KaniGenerationContext {
                    ceilings: crate::kani::identity::ProofCeilings {
                        memory_bytes: std::num::NonZeroU64::new(64 * 1024 * 1024)
                            .expect("nonzero ceiling"),
                        wall_clock: std::time::Duration::from_secs(10),
                    },
                    unwind: filament_codegen_kani_gen::kani::abi::KaniUnwind::Explicit(1),
                    requirement_records: &NO_RECORDS,
                }),
            };
            let mut positions = drivers(&requested);
            positions[0] = ContractRequestPosition::DriverItem {
                node_id: requested[0].clone(),
                result_selection: own_result(&checked, &requested[0], None),
            };
            let routes = routes
                .into_iter()
                .enumerate()
                .map(|(index, route)| {
                    let ContractRequestPosition::DriverItem {
                        result_selection, ..
                    } = &positions[index]
                    else {
                        unreachable!("driver position")
                    };
                    route.with_scalar_selection(&admitted, result_selection.clone())
                })
                .collect::<Vec<_>>();
            let generated = generate_routed(&checked, &admitted, &positions, &routes, &contexts)
                .expect("routed generation consumes admitted package");
            assert_eq!(generated.items[0].request_index, 0);
            assert_eq!(generated.items[1].request_index, 1);
            for (index, output) in generated.items.iter().enumerate() {
                assert_eq!(
                    output.admitted.record,
                    admitted.wire().feature_accounting[index]
                );
                assert_eq!(
                    output.admitted.occurrences,
                    admitted.wire().source_map.requested_items[index].occurrences
                );
            }
            assert_eq!(generated.items[1].output, KindOutput::PackageRefused);
            assert!(matches!(
                &generated.items[1].admitted.record,
                ContractFeatureRecordV1::InvalidInput { node_id } if *node_id == requested[1]
            ));
            assert!(generated.items[1].admitted.occurrences.is_empty());
            let source = generated
                .oracle_artifacts
                .expect("one admitted ordering oracle")
                .into_iter()
                .find(|artifact| artifact.path == "src/lib.rs")
                .expect("oracle source");
            assert!(
                source.contents.contains(rendered),
                "the admitted operation is rendered"
            );
            emitted.push((package_node_ids(&admitted), source.contents));
        }
        assert_ne!(
            emitted[0].0, emitted[1].0,
            "the packages' node identities differ"
        );
        assert_ne!(
            emitted[0].1, emitted[1].1,
            "the admitted operation drives bytes"
        );
    }

    /// A scalar caller must select its own checked application occurrence.
    #[trace("FR-039-AC-2", "TC-053", "TC-001", "NFR-002-AC-1", "NFR-002-AC-2")]
    #[test]
    fn scalar_own_result_without_conversion_differs_from_not_applicable() {
        use crate::oracle::claim::ClaimDisposition;
        use crate::oracle::scalar::ExactScalarRefusal;

        let checked = admitted_source(&SOURCE.replace("a = a", "a < 5"));
        let expression = checked
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| application_identity(node) == Some("filament.op.integer.lt"))
            .expect("FSL ordering application")
            .node_id
            .clone();
        let lowered = lower_for_test(
            &checked,
            std::slice::from_ref(&expression),
            &routed_contract_lowering_profile(),
        );
        let admitted = match ContractPackageWireV1::read(
            lowered.package.canonical_bytes().expect("FR-330 bytes"),
            CheckedPackageReadLimits::bounded(),
            &ContractDependencies::new(),
        ) {
            ContractPackageReadResult::Admitted(package) => package,
            other => panic!("IR must admit ordering: {other:?}"),
        };
        let (omitted, _) = generate_contract_scalar_oracles(
            &checked,
            &admitted,
            &drivers(std::slice::from_ref(&expression)),
            &[0],
        )
        .expect("typed scalar refusal");
        assert!(matches!(
            &omitted.claim_map.items[0].result,
            ClaimDisposition::Refused {
                refusal: ExactScalarRefusal::IncompleteContext
            }
        ));
        let selected = [ContractRequestPosition::DriverItem {
            node_id: expression.clone(),
            result_selection: own_result(&checked, &expression, None),
        }];
        let (generated, _) = generate_contract_scalar_oracles(&checked, &admitted, &selected, &[0])
            .expect("selected scalar generation");
        let lib = generated
            .artifacts
            .iter()
            .find(|artifact| artifact.path == "src/lib.rs")
            .expect("contract scalar library");
        let subject = format!("{expression:?}").escape_debug().to_string();
        let header = lib
            .contents
            .lines()
            .take_while(|line| !line.is_empty())
            .collect::<Vec<_>>();
        assert!(header.contains(&"// SPDX-License-Identifier: MIT OR Apache-2.0"));
        assert!(
            header
                .iter()
                .any(|line| line.starts_with("// @generated by filament-contract-codegen"))
        );
        assert!(header.contains(&format!("// Subject: {subject}").as_str()));
        assert!(matches!(
            &generated.claim_map.items[0].result,
            ClaimDisposition::Generated(_)
        ));
    }

    /// RR-16 supplies two result contexts for one semantic add key.
    #[trace(
        "FR-039-AC-2",
        "FR-019-AC-43",
        "FR-019-AC-44",
        "FR-022-AC-23",
        "FR-022-AC-24",
        "FR-039-AC-10",
        "TC-030",
        "TC-033",
        "TC-053"
    )]
    #[test]
    fn duplicate_expression_uses_each_selected_conversion_context() {
        use crate::oracle::claim::ClaimDisposition;
        use crate::oracle::scalar::ExactScalarRefusal;

        let checked = admitted_source(
            "language \"ix:native\" edition \"1-draft\";\n\
             profile v = \"filament.value.complete/v1\";\n\
             function g using v(p: Int[0, 10]): Boolean pure { true }\n\
             function h using v(q: Int[0, 20]): Boolean pure { true }\n\
             function f using v(x: Int[0, 9]): Boolean pure { g(x + 1) and h(x + 1) }\n",
        );
        let adds = checked
            .resolved_graph()
            .nodes
            .iter()
            .filter(|node| application_identity(node) == Some("filament.op.integer.add"))
            .collect::<Vec<_>>();
        let [add] = adds.as_slice() else {
            panic!("RR-16 must share one addition node");
        };
        let add = add.node_id.clone();
        let applications = checked
            .source_map()
            .iter()
            .filter(|entry| entry.node_id == add && entry.role == CheckedOccurrenceRole::Expression)
            .map(|entry| ContractOccurrenceKeyV1 {
                node_id: add.clone(),
                role: entry.role.clone(),
                ordinal: entry.ordinal,
            })
            .collect::<Vec<_>>();
        let [first, second] = applications.as_slice() else {
            panic!("RR-16 must retain two source occurrences");
        };
        assert_ne!(first.ordinal, second.ordinal);
        let mut conversions = checked
            .resolved_graph()
            .nodes
            .iter()
            .filter(|node| {
                application_identity(node) == Some("filament.op.numeric.narrow")
                    && argument_target(node, 0) == Some(&add)
            })
            .map(|node| {
                let bound = checked
                    .resolved_graph()
                    .nodes
                    .iter()
                    .find(|bound| bound.node_id == node.semantic_type)
                    .expect("narrow target bound");
                let maximum = bound_member_literal(bound, 1).expect("integer upper endpoint");
                (
                    maximum.to_owned(),
                    node.node_id.clone(),
                    bound.node_id.clone(),
                )
            })
            .collect::<Vec<_>>();
        conversions.sort_by(|left, right| left.0.cmp(&right.0));
        let [
            (first_max, first_conversion, first_bound),
            (second_max, second_conversion, second_bound),
        ] = conversions.as_slice()
        else {
            panic!("RR-16 must have two direct narrows");
        };
        assert_eq!((first_max.as_str(), second_max.as_str()), ("10", "20"));
        assert_ne!(first_bound, second_bound);
        let roots = [
            add.clone(),
            first_conversion.clone(),
            add.clone(),
            second_conversion.clone(),
        ];
        let lowered = lower_for_test(&checked, &roots, &routed_contract_lowering_profile());
        let admitted = match ContractPackageWireV1::read(
            lowered.package.canonical_bytes().expect("FR-330 bytes"),
            CheckedPackageReadLimits::bounded(),
            &ContractDependencies::new(),
        ) {
            ContractPackageReadResult::Admitted(package) => package,
            other => panic!("RR-16 IR package must admit: {other:?}"),
        };
        let positions = [
            ContractRequestPosition::DriverItem {
                node_id: add.clone(),
                result_selection: ContractDriverResultSelection::OwnResult {
                    application: first.clone(),
                    conversion: Some(occurrence(&checked, first_conversion)),
                },
            },
            ContractRequestPosition::ContextRoot {
                node_id: first_conversion.clone(),
            },
            ContractRequestPosition::DriverItem {
                node_id: add.clone(),
                result_selection: ContractDriverResultSelection::OwnResult {
                    application: second.clone(),
                    conversion: Some(occurrence(&checked, second_conversion)),
                },
            },
            ContractRequestPosition::ContextRoot {
                node_id: second_conversion.clone(),
            },
        ];
        let (result, _) =
            generate_contract_scalar_oracles(&checked, &admitted, &positions, &[0, 1])
                .expect("two selected scalar items");
        for (item, expected) in result
            .claim_map
            .items
            .iter()
            .zip([first_bound, second_bound])
        {
            let ClaimDisposition::Generated(claim) = &item.result else {
                panic!(
                    "each occurrence generates from its own context: {:?}",
                    item.result
                );
            };
            let actual = claim
                .checked_bounds
                .first()
                .expect("selected checked bound");
            assert_eq!(
                actual, expected,
                "published checked bounds retain their original V2 identities"
            );
        }
        let admit_positions = |positions: &[ContractRequestPosition]| {
            let roots = positions
                .iter()
                .map(|position| position.node_id().clone())
                .collect::<Vec<_>>();
            let lowered = lower_for_test(&checked, &roots, &routed_contract_lowering_profile());
            match ContractPackageWireV1::read(
                lowered.package.canonical_bytes().expect("FR-330 bytes"),
                CheckedPackageReadLimits::bounded(),
                &ContractDependencies::new(),
            ) {
                ContractPackageReadResult::Admitted(package) => package,
                other => panic!("excluded-context package admission: {other:?}"),
            }
        };
        let mut before_excluded = positions.to_vec();
        before_excluded.insert(
            2,
            ContractRequestPosition::Excluded {
                node_id: add.clone(),
            },
        );
        let admitted_before = admit_positions(&before_excluded);
        let (with_excluded, _) =
            generate_contract_scalar_oracles(&checked, &admitted_before, &before_excluded, &[0, 2])
                .expect("selected root before excluded position remains owned");
        assert!(
            with_excluded
                .claim_map
                .items
                .iter()
                .all(|item| matches!(&item.result, ClaimDisposition::Generated(_)))
        );
        let mut after_next_bound = before_excluded.clone();
        let first_root = after_next_bound.remove(1);
        after_next_bound.insert(3, first_root);
        let admitted_after = admit_positions(&after_next_bound);
        let (outside_span, _) =
            generate_contract_scalar_oracles(&checked, &admitted_after, &after_next_bound, &[0])
                .expect("typed incomplete result context");
        assert!(matches!(
            &outside_span.claim_map.items[0].result,
            ClaimDisposition::Refused {
                refusal: ExactScalarRefusal::IncompleteContext,
                ..
            }
        ));
        // The same admitted source and node must settle each selected result
        // occurrence independently before a generation artifact exists.
        // Trace: FR-019-AC-43, FR-019-AC-44, TC-030.
        let settle = |source: &CheckedPackageV2,
                      positions: Vec<ContractRequestPosition>,
                      request_index: usize| {
            negotiate_backend_provider(&BackendProviderEnvelope {
                contract_version: BACKEND_PROVIDER_CONTRACT.to_owned(),
                capability_vocabulary: CAPABILITY_VOCABULARY.to_owned(),
                manifest: vec![crate::negotiation_descriptor! {
                    identity: "kani".to_owned(),
                    advertised: vec![(
                        crate::routed::vocabulary::CapabilityKind::ValueValidity,
                        crate::routed::vocabulary::Mode::Bounded,
                    )],
                    origin: ProviderOrigin::Linked,
                    profile: Default::default(),
                    domains: None,
                    bounds: None,
                }],
                items: vec![RequestItem {
                    kind: RequestedKind::Known(
                        crate::routed::vocabulary::CapabilityKind::ValueValidity,
                    ),
                    extent: Some(crate::routed::vocabulary::ExtentClassification {
                        extent: crate::routed::vocabulary::Mode::Bounded,
                        finite_bound_available: true,
                        domains: Vec::new(),
                        bounds: Vec::new(),
                    }),
                    named_backend: None,
                    candidates: Candidates::Set(vec![Candidate::new(
                        fsl_foundation::BackendId::new("kani"),
                    )]),
                    kani_input: Some(KaniRequestInput::Projected(
                        crate::routed::capability::KaniForm::V2ScalarClaim {
                            package: std::sync::Arc::new(source.clone()),
                            contract: admitted.clone(),
                            positions,
                            request_index,
                            node_id: add.clone(),
                        },
                    )),
                    requirements: Default::default(),
                }],
            })
            .expect("valid capability envelope")
            .remove(0)
            .disposition
        };
        for request_index in 0..2 {
            assert!(
                matches!(
                    settle(&checked, positions.to_vec(), request_index),
                    crate::routed::vocabulary::SettlementDisposition::Supported { .. }
                ),
                "selected occurrence {request_index} must settle"
            );
        }
        let mut missing = positions.to_vec();
        if let ContractRequestPosition::DriverItem {
            result_selection, ..
        } = &mut missing[2]
        {
            *result_selection = ContractDriverResultSelection::NotApplicable;
        }
        assert!(matches!(
            settle(&checked, missing, 1),
            crate::routed::vocabulary::SettlementDisposition::InvalidRequest {
                cause: crate::routed::vocabulary::Cause::KaniFormInvalid {
                    refusal:
                        crate::kani::generate::outcome::InvalidObligationItem::ScalarResultMissing,
                    ..
                }
            }
        ));
        let mut cross_context = positions.to_vec();
        if let ContractRequestPosition::DriverItem {
            result_selection, ..
        } = &mut cross_context[2]
        {
            *result_selection = ContractDriverResultSelection::OwnResult {
                application: second.clone(),
                conversion: Some(occurrence(&checked, first_conversion)),
            };
        }
        assert!(matches!(
            settle(&checked, cross_context.clone(), 1),
            crate::routed::vocabulary::SettlementDisposition::InvalidRequest {
                cause: crate::routed::vocabulary::Cause::KaniFormInvalid {
                    refusal:
                        crate::kani::generate::outcome::InvalidObligationItem::ScalarContextMismatch,
                    ..
                }
            }
        ));
        assert!(matches!(
            settle(&checked, cross_context.clone(), 0),
            crate::routed::vocabulary::SettlementDisposition::Supported { .. }
        ));
        let foreign_checked = admitted_named_source("foreign-items", SOURCE);
        assert!(matches!(
            settle(&foreign_checked, positions.to_vec(), 0),
            crate::routed::vocabulary::SettlementDisposition::InvalidRequest {
                cause: crate::routed::vocabulary::Cause::KaniFormInvalid {
                    refusal:
                        crate::kani::generate::outcome::InvalidObligationItem::ScalarSourceMismatch,
                    ..
                }
            }
        ));
        let mut absent_application = positions.to_vec();
        if let ContractRequestPosition::DriverItem {
            result_selection: ContractDriverResultSelection::OwnResult { application, .. },
            ..
        } = &mut absent_application[0]
        {
            application.ordinal = u64::MAX;
        }
        assert!(matches!(
            settle(&checked, absent_application, 0),
            crate::routed::vocabulary::SettlementDisposition::InvalidRequest {
                cause: crate::routed::vocabulary::Cause::KaniFormInvalid {
                    refusal:
                        crate::kani::generate::outcome::InvalidObligationItem::ScalarContextMismatch,
                    ..
                }
            }
        ));
        let mut foreign_conversion = positions.to_vec();
        if let ContractRequestPosition::DriverItem {
            result_selection:
                ContractDriverResultSelection::OwnResult {
                    conversion: Some(conversion),
                    ..
                },
            ..
        } = &mut foreign_conversion[0]
        {
            conversion.node_id = foreign_checked
                .resolved_graph()
                .nodes
                .iter()
                .find(|node| &*node.node_tag == "expression")
                .expect("foreign expression")
                .node_id
                .clone();
        }
        assert!(matches!(
            settle(&checked, foreign_conversion, 0),
            crate::routed::vocabulary::SettlementDisposition::InvalidRequest {
                cause: crate::routed::vocabulary::Cause::KaniFormInvalid {
                    refusal:
                        crate::kani::generate::outcome::InvalidObligationItem::ScalarContextMismatch,
                    ..
                }
            }
        ));
        let mut missing_root = positions.to_vec();
        missing_root.remove(1);
        assert!(matches!(
            settle(&checked, missing_root, 0),
            crate::routed::vocabulary::SettlementDisposition::InvalidRequest {
                cause: crate::routed::vocabulary::Cause::KaniFormInvalid {
                    refusal: crate::kani::generate::outcome::InvalidObligationItem::ScalarPositionMismatch,
                    ..
                }
            }
        ));
        let descriptor = crate::negotiation_descriptor! {
            identity: "kani".to_owned(),
            advertised: Vec::new(),
            origin: ProviderOrigin::Linked,
            profile: Default::default(),
            domains: None,
            bounds: None,
        };
        let second_selection = match &before_excluded[3] {
            ContractRequestPosition::DriverItem {
                result_selection, ..
            } => result_selection.clone(),
            ContractRequestPosition::Excluded { .. }
            | ContractRequestPosition::ContextRoot { .. } => unreachable!("second bound item"),
        };
        let route_after_excluded = RoutedGenerationItem::from_descriptor(
            2,
            add.clone(),
            Candidate::new(fsl_foundation::BackendId::new("kani")),
            &descriptor,
        )
        .expect("Kani route")
        .with_scalar_selection(&admitted_before, second_selection);
        let after_excluded_output = generate_routed(
            &checked,
            &admitted_before,
            &before_excluded,
            &[route_after_excluded],
            &GenerationContexts {
                kani: Some(KaniGenerationContext {
                    ceilings: crate::kani::identity::ProofCeilings {
                        memory_bytes: std::num::NonZeroU64::new(64 * 1024 * 1024).expect("nonzero"),
                        wall_clock: std::time::Duration::from_secs(10),
                    },
                    unwind: filament_codegen_kani_gen::kani::abi::KaniUnwind::Explicit(1),
                    requirement_records: &NO_RECORDS,
                }),
            },
        )
        .expect("bound item after excluded position routes by driver index");
        assert_eq!(after_excluded_output.items[0].request_index, 2);
        assert!(matches!(
            after_excluded_output.items[0].output,
            KindOutput::Kani { .. }
        ));
        let routes = (0..2)
            .map(|request_index| {
                RoutedGenerationItem::from_descriptor(
                    request_index,
                    add.clone(),
                    Candidate::new(fsl_foundation::BackendId::new("kani")),
                    &descriptor,
                )
                .expect("linked Kani route")
                .with_scalar_selection(
                    &admitted,
                    match &positions[request_index * 2] {
                        ContractRequestPosition::DriverItem {
                            result_selection, ..
                        } => result_selection.clone(),
                        ContractRequestPosition::Excluded { .. }
                        | ContractRequestPosition::ContextRoot { .. } => {
                            unreachable!("driver position")
                        }
                    },
                )
            })
            .collect::<Vec<_>>();
        let changed_selection = match &cross_context[2] {
            ContractRequestPosition::DriverItem {
                result_selection, ..
            } => result_selection.clone(),
            ContractRequestPosition::Excluded { .. }
            | ContractRequestPosition::ContextRoot { .. } => unreachable!("second driver"),
        };
        let changed_routes = [
            routes[0].clone(),
            routes[1]
                .clone()
                .with_scalar_selection(&admitted, changed_selection),
        ];
        assert!(matches!(
            generate_routed(
                &checked,
                &admitted,
                &cross_context,
                &changed_routes,
                &GenerationContexts {
                    kani: Some(KaniGenerationContext {
                        ceilings: crate::kani::identity::ProofCeilings {
                            memory_bytes: std::num::NonZeroU64::new(64 * 1024 * 1024)
                                .expect("nonzero"),
                            wall_clock: std::time::Duration::from_secs(10),
                        },
                        unwind: filament_codegen_kani_gen::kani::abi::KaniUnwind::Explicit(1),
                        requirement_records: &NO_RECORDS,
                    }),
                },
            ),
            Err(
                crate::routed::generate::RoutedGenerationError::ScalarSelectionMismatch {
                    request_index: 1
                }
            )
        ));
        let routed = generate_routed(
            &checked,
            &admitted,
            &positions,
            &routes,
            &GenerationContexts {
                kani: Some(KaniGenerationContext {
                    ceilings: crate::kani::identity::ProofCeilings {
                        memory_bytes: std::num::NonZeroU64::new(64 * 1024 * 1024)
                            .expect("nonzero ceiling"),
                        wall_clock: std::time::Duration::from_secs(10),
                    },
                    unwind: filament_codegen_kani_gen::kani::abi::KaniUnwind::Explicit(1),
                    requirement_records: &NO_RECORDS,
                }),
            },
        )
        .expect("both selected scalar contexts route");
        assert!(
            routed.rejected.is_empty(),
            "distinct selections are independent: {:?}",
            routed.items
        );
        assert_eq!(routed.items.len(), 2);
        let mut harness_paths = Vec::new();
        for (item, maximum) in routed.items.iter().zip([10, 20]) {
            let KindOutput::Kani { record, harness } = &item.output else {
                panic!("selected scalar routes to Kani");
            };
            assert!(
                matches!(
                    record.disposition,
                    crate::kani::generate::outcome::ObligationDisposition::Supported { .. }
                ),
                "each selected occurrence has its own supported disposition: {record:?}"
            );
            let harness = harness
                .as_ref()
                .expect("each selected occurrence has a harness");
            assert!(
                harness
                    .rust
                    .contents
                    .contains(&format!("exact <= i128::from({maximum}_i64)")),
                "each proof uses its own selected result bound: {}",
                harness.rust.contents
            );
            harness_paths.push(&harness.rust.path);
        }
        assert_ne!(harness_paths[0], harness_paths[1]);
        let mut forged = positions.clone();
        if let ContractRequestPosition::DriverItem {
            result_selection, ..
        } = &mut forged[2]
        {
            *result_selection = ContractDriverResultSelection::OwnResult {
                application: second.clone(),
                conversion: Some(occurrence(&checked, first_conversion)),
            };
        }
        let (refusal, _) = generate_contract_scalar_oracles(&checked, &admitted, &forged, &[1])
            .expect("cross-context choice is a per-item refusal");
        assert!(matches!(
            &refusal.claim_map.items[0].result,
            ClaimDisposition::Refused {
                refusal: ExactScalarRefusal::IncompleteContext
            }
        ));

        let repeated_roots = [
            add.clone(),
            first_conversion.clone(),
            add.clone(),
            first_conversion.clone(),
        ];
        let repeated_lowered = lower_for_test(
            &checked,
            &repeated_roots,
            &routed_contract_lowering_profile(),
        );
        let repeated = match ContractPackageWireV1::read(
            repeated_lowered
                .package
                .canonical_bytes()
                .expect("FR-330 bytes"),
            CheckedPackageReadLimits::bounded(),
            &ContractDependencies::new(),
        ) {
            ContractPackageReadResult::Admitted(package) => package,
            other => panic!("repeated selected package must admit: {other:?}"),
        };
        let repeated_positions = [
            positions[0].clone(),
            positions[1].clone(),
            positions[0].clone(),
            positions[1].clone(),
        ];
        let (duplicate, _) =
            generate_contract_scalar_oracles(&checked, &repeated, &repeated_positions, &[0, 1])
                .expect("duplicate pair receives typed refusals");
        assert!(duplicate.claim_map.items.iter().all(|item| matches!(
            &item.result,
            ClaimDisposition::Refused {
                refusal: ExactScalarRefusal::DuplicateRequest
            }
        )));
    }

    #[trace("FR-039-AC-1", "FR-039-AC-11", "TC-053")]
    #[test]
    fn admitted_bounded_integer_operation_generates_from_reached_bounds() {
        let source = SOURCE.replace("Boolean pure { a = a }", "Int[0, 18] pure { a + a }");
        let checked = admitted_source(&source);
        let expression = checked
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| application_identity(node) == Some("filament.op.integer.add"))
            .expect("FSL integer addition")
            .node_id
            .clone();
        let conversions = checked
            .resolved_graph()
            .nodes
            .iter()
            .filter(|node| {
                application_identity(node) == Some("filament.op.numeric.narrow")
                    && argument_target(node, 0) == Some(&expression)
            })
            .collect::<Vec<_>>();
        let [conversion] = conversions.as_slice() else {
            panic!("FSL must select one direct narrow for bounded result");
        };
        let conversion = conversion.node_id.clone();
        let roots = [expression.clone(), conversion.clone()];
        let lowered = lower_for_test(&checked, &roots, &routed_contract_lowering_profile());
        let admitted = match ContractPackageWireV1::read(
            lowered.package.canonical_bytes().expect("FR-330 bytes"),
            CheckedPackageReadLimits::bounded(),
            &ContractDependencies::new(),
        ) {
            ContractPackageReadResult::Admitted(package) => package,
            other => panic!("IR must admit bounded expression: {other:?}"),
        };
        let positions = [
            ContractRequestPosition::DriverItem {
                node_id: expression.clone(),
                result_selection: own_result(&checked, &expression, Some(&conversion)),
            },
            ContractRequestPosition::ContextRoot {
                node_id: conversion,
            },
        ];
        let (bounds, storage) = test_owner_pair();
        let (generated, _) = crate::oracle::scalar::generate_contract_scalar_oracles(
            &checked,
            &admitted,
            &positions,
            &[0],
            &bounds,
            &storage,
        )
        .expect("admitted bounded operation generates");
        let claim = &generated.claim_map.items[0];
        let crate::oracle::claim::ClaimDisposition::Generated(generated_claim) = &claim.result
        else {
            panic!("bounded operation must generate: {:?}", claim.result);
        };
        assert!(
            !generated_claim.checked_bounds.is_empty(),
            "the admitted closure names checked result and operand bounds"
        );
        assert_eq!(
            generated_claim.contract_package_identity,
            admitted.wire().package.source
        );
        assert_eq!(claim.node_id, expression);
        assert_eq!(generated_claim.node_id, expression);
        let serialized = serde_json::to_value(generated_claim).expect("scalar claim serializes");
        assert_eq!(
            serialized["contract_package_identity"],
            serde_json::to_value(&admitted.wire().package.source).expect("source serializes")
        );
        assert_eq!(
            serialized["node_id"],
            serde_json::to_value(&expression).expect("V2 request serializes")
        );
        assert!(serialized.get("ir_id").is_none());
        assert!(
            generated
                .artifacts
                .iter()
                .find(|artifact| artifact.path == "src/lib.rs")
                .expect("oracle source")
                .contents
                .contains("rt::IntegerArithmetic::Add")
        );
    }

    fn repeated_bounded_scalar_fixture(
        maximum: u32,
    ) -> (
        CheckedPackageV2,
        filament_contract_model::ContractPackageV1,
        Vec<ContractRequestPosition>,
        CheckedNodeId,
    ) {
        let source = SOURCE.replace(
            "Boolean pure { a = a }",
            &format!("Int[0, {maximum}] pure {{ a + a }}"),
        );
        let checked = admitted_source(&source);
        let expression = checked
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| application_identity(node) == Some("filament.op.integer.add"))
            .expect("FSL integer addition")
            .node_id
            .clone();
        let conversions = checked
            .resolved_graph()
            .nodes
            .iter()
            .filter(|node| {
                application_identity(node) == Some("filament.op.numeric.narrow")
                    && argument_target(node, 0) == Some(&expression)
            })
            .collect::<Vec<_>>();
        let [conversion] = conversions.as_slice() else {
            panic!("FSL must retain one direct result narrow");
        };
        let pair = [
            ContractRequestPosition::DriverItem {
                node_id: expression.clone(),
                result_selection: own_result(&checked, &expression, Some(&conversion.node_id)),
            },
            ContractRequestPosition::ContextRoot {
                node_id: conversion.node_id.clone(),
            },
        ];
        let positions = pair.iter().chain(&pair).cloned().collect::<Vec<_>>();
        let roots = positions
            .iter()
            .map(|position| position.node_id().clone())
            .collect::<Vec<_>>();
        let lowered = lower_for_test(&checked, &roots, &routed_contract_lowering_profile());
        let admitted = match ContractPackageWireV1::read(
            lowered.package.canonical_bytes().expect("FR-330 bytes"),
            CheckedPackageReadLimits::bounded(),
            &ContractDependencies::new(),
        ) {
            ContractPackageReadResult::Admitted(package) => *package,
            other => panic!("repeated bounded scalar package must admit: {other:?}"),
        };
        (checked, admitted, positions, expression)
    }

    #[trace("FR-039-AC-2", "TC-053")]
    #[test]
    fn scalar_selected_occurrence_refusals_preserve_generated_sibling() {
        use crate::oracle::claim::ClaimDisposition;
        use crate::oracle::scalar::ExactScalarRefusal;

        let (checked, admitted, positions, _) = repeated_bounded_scalar_fixture(18);
        let (baseline, baseline_indexes) =
            generate_contract_scalar_oracles(&checked, &admitted, &positions, &[0])
                .expect("one selected scalar baseline");
        assert!(matches!(
            baseline.claim_map.items[baseline_indexes[0]].result,
            ClaimDisposition::Generated(_)
        ));
        for (case, change_conversion, change_role) in [
            ("application role", false, true),
            ("application ordinal", false, false),
            ("conversion role", true, true),
            ("conversion ordinal", true, false),
        ] {
            let mut changed = positions.clone();
            let ContractRequestPosition::DriverItem {
                result_selection:
                    ContractDriverResultSelection::OwnResult {
                        application,
                        conversion: Some(conversion),
                    },
                ..
            } = &mut changed[2]
            else {
                panic!("second driver selects its application and conversion");
            };
            let selected = if change_conversion {
                conversion
            } else {
                application
            };
            if change_role {
                selected.role = CheckedOccurrenceRole::Type;
            } else {
                selected.ordinal = u64::MAX;
            }
            let (generated, indexes) =
                generate_contract_scalar_oracles(&checked, &admitted, &changed, &[0, 1])
                    .expect("malformed selection is a per-item refusal");
            assert_eq!(generated.claim_map.items.len(), 2, "{case}");
            assert_eq!(
                generated.claim_map.items[indexes[0]],
                baseline.claim_map.items[baseline_indexes[0]],
                "{case} preserves the complete generated sibling"
            );
            assert!(
                matches!(
                    generated.claim_map.items[indexes[1]].result,
                    ClaimDisposition::Refused {
                        refusal: ExactScalarRefusal::IncompleteContext
                    }
                ),
                "{case}: {:?}",
                generated.claim_map.items[indexes[1]].result
            );
            let library = generated
                .artifacts
                .iter()
                .find(|artifact| artifact.path == "src/lib.rs")
                .expect("generated sibling library");
            assert_eq!(
                library.contents.matches("\npub fn oracle_").count(),
                1,
                "{case}"
            );
        }
    }

    #[trace("FR-039-AC-7", "FR-039-AC-11", "TC-053")]
    #[test]
    fn scalar_selected_occurrences_remain_package_local() {
        use crate::oracle::claim::ClaimDisposition;
        let (first_source, first, first_positions, first_expression) =
            repeated_bounded_scalar_fixture(18);
        let (second_source, second, second_positions, second_expression) =
            repeated_bounded_scalar_fixture(19);
        assert_eq!(
            first_expression, second_expression,
            "shared application identity"
        );
        assert_ne!(
            package_node_ids(&first),
            package_node_ids(&second),
            "distinct admitted authorities"
        );
        let generate = |source: &CheckedPackageV2,
                        package: &filament_contract_model::ContractPackageV1,
                        positions: &[ContractRequestPosition]| {
            let (generated, indexes) =
                generate_contract_scalar_oracles(source, package, positions, &[0])
                    .expect("selected package-local scalar");
            let claim = &generated.claim_map.items[indexes[0]];
            let ClaimDisposition::Generated(value) = &claim.result else {
                panic!("package-local scalar must generate: {:?}", claim.result);
            };
            assert_eq!(
                &value.contract_package_identity,
                &package.wire().package.source
            );
            assert_eq!(value.node_id, first_expression);
            let items = package_items(source, package, positions)
                .expect("selected package-local positions");
            assert_eq!(
                value.source_map,
                source
                    .source_map()
                    .iter()
                    .filter(|entry| entry.node_id == first_expression)
                    .cloned()
                    .collect::<Vec<_>>()
            );
            let conversion = positions[1].node_id();
            let admitted_conversion = items
                .represented_node(conversion)
                .expect("source-bound conversion key");
            assert!(
                package.node(admitted_conversion).is_some(),
                "conversion is represented in its V1 frame"
            );
            let target = source
                .resolved_graph()
                .nodes
                .iter()
                .find(|node| &node.node_id == conversion)
                .expect("original result conversion")
                .semantic_type
                .clone();
            assert_eq!(value.checked_bounds.first(), Some(&target));
            generated
        };
        let first_output = generate(&first_source, &first, &first_positions);
        let second_output = generate(&second_source, &second, &second_positions);
        let first_again = generate(&first_source, &first, &first_positions);
        assert_ne!(
            first_output.claim_map.items[0].result, second_output.claim_map.items[0].result,
            "the shared application retains each package's result bound and authority"
        );
        let (ClaimDisposition::Generated(first_claim), ClaimDisposition::Generated(second_claim)) = (
            &first_output.claim_map.items[0].result,
            &second_output.claim_map.items[0].result,
        ) else {
            panic!("both admitted authorities must generate");
        };
        assert_ne!(first_claim.checked_bounds, second_claim.checked_bounds);
        assert_eq!(
            first_claim.contract_package_identity, second_claim.contract_package_identity,
            "body-only changes retain the same source-bound package identity"
        );
        assert_eq!(first_claim.node_id, second_claim.node_id);
        assert_ne!(first_claim.oracle_source, second_claim.oracle_source);
        assert_eq!(first_output, first_again, "B cannot contaminate A's lookup");
    }

    #[trace("FR-039-AC-6", "TC-053")]
    #[test]
    fn cancelled_contract_lowering_preserves_the_requested_stop() {
        let checked = admitted_source(SOURCE);
        let expression = checked
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| application_identity(node) == Some("filament.op.integer.eq"))
            .expect("FSL equality expression")
            .node_id
            .clone();
        let cancel = filament_exact::Cancel::new();
        cancel.cancel(filament_exact::CancelCause::Requested);
        let bounds = filament_exact::Bounds::new(crate::kani::abi::SCALAR_HARNESS_LIMITS, cancel);
        let storage =
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 65_536);
        let stopped = checked
            .lower(
                std::slice::from_ref(&expression),
                &routed_contract_lowering_profile(),
                &bounds,
                &storage,
            )
            .expect_err("pre-cancelled request stops before publishing a package");
        assert_eq!(
            stopped,
            filament_exact::Stop::Cancelled {
                cause: filament_exact::CancelCause::Requested,
            }
        );
    }

    #[trace("FR-039-AC-7", "FR-039-AC-8", "FR-039-AC-11", "TC-053")]
    #[test]
    fn genuine_fsl_function_claim_uses_admitted_package_identity_and_reached_keys() {
        use crate::oracle::function::{
            ExactFunctionBody, ExactFunctionDeclaration, ExactFunctionItem, FunctionParameter,
        };
        use crate::oracle::operator_catalog::IntegerOperator;

        let source = "language \"ix:native\" edition \"1-draft\";\n\
            profile v = \"filament.value.complete/v1\";\n\
            function unused using v(A: Integer): Integer pure { A }\n\
            function add using v(a: Integer, b: Integer): Integer pure { a + b }\n\
            function caller using v(a: Integer, b: Integer): Integer pure { add(a, b) }\n";
        let checked = admitted_source(source);
        let addition = checked
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| application_identity(node) == Some("filament.op.integer.add"))
            .expect("FSL addition body")
            .node_id
            .clone();
        let call = checked
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.node_tag.as_ref() == "expression" && node.semantic_form.as_ref() == "call"
            })
            .expect("FSL function call")
            .node_id
            .clone();
        let integer = checked
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.node_tag.as_ref() == "scalar_type" && node.semantic_form.as_ref() == "integer"
            })
            .expect("FSL Integer type")
            .node_id
            .clone();
        let call_arguments = source_call_arguments(&checked, &call);
        // The lowered package remaps each `Index` segment of a source-frame id into a position in its
        // own source-key table, which holds only the referenced nodes and their operand closure.
        // `unused` is never referenced, and its parameter `A` sorts before `a` and `b`, so the table
        // omits a graph position below the call's operands. The accounting id then differs from the V2
        // request id (here `Index(7), Index(4), Index(5)` against `Index(5), Index(2), Index(3)`) while
        // the claim keeps the request id.
        assert!(
            call.path.iter().any(|segment| matches!(
                segment,
                filament_contract_model::CheckedNodePathSegment::Index(_)
            )),
            "the requested call key must carry an Index segment"
        );
        let requested = vec![addition.clone(), call.clone()];
        let lowered = lower_for_test(&checked, &requested, &routed_contract_lowering_profile());
        let admitted = match ContractPackageWireV1::read(
            lowered.package.canonical_bytes().expect("FR-330 bytes"),
            CheckedPackageReadLimits::bounded(),
            &ContractDependencies::new(),
        ) {
            ContractPackageReadResult::Admitted(package) => package,
            other => panic!("function package must admit: {other:?}"),
        };
        let function = ExactFunctionDeclaration {
            node_id: addition,
            name: "add".to_owned(),
            parameters: ["a", "b"]
                .into_iter()
                .map(|name| FunctionParameter {
                    name: name.to_owned(),
                    type_node_id: integer.clone(),
                })
                .collect(),
            result_type: integer,
            body: ExactFunctionBody::Scalar {
                operator: IntegerOperator::Add,
            },
            capability_requirements: Vec::new(),
        };
        let call_item = ExactFunctionItem {
            call_node_id: call.clone(),
            function: "add".to_owned(),
            argument_node_ids: call_arguments,
        };
        let generated = generate_exact_function_oracles(
            &checked,
            &admitted,
            &drivers(&requested),
            &[0],
            &[function],
            &[1],
            &[call_item],
        )
        .expect("admitted function generation");
        let crate::oracle::claim::ClaimDisposition::Generated(claim) =
            &generated.claim_map.items[0].result
        else {
            panic!(
                "genuine call should generate: {:?}",
                generated.claim_map.items[0].result
            );
        };
        assert_eq!(
            claim.contract_package_identity,
            admitted.wire().package.source
        );
        assert_eq!(claim.node_id, requested[1]);
        assert_eq!(generated.claim_map.items[0].node_id, requested[1]);
        assert_ne!(
            admitted.wire().feature_accounting[1].node_id(),
            &requested[1],
            "the V1 accounting id is remapped into the source-key table"
        );
        let serialized = serde_json::to_value(claim).expect("function claim serializes");
        assert_eq!(
            serialized["contract_package_identity"],
            serde_json::to_value(&admitted.wire().package.source).expect("source serializes")
        );
        assert_eq!(
            serialized["node_id"],
            serde_json::to_value(&requested[1]).expect("V2 request serializes")
        );
        assert!(serialized.get("ir_id").is_none());
        let source_key =
            filament_contract_model::ContractSourceKeyV1::from_v2_request(&checked, &requested[1])
                .expect("admitted source-frame key");
        let ContractRootViewV1::Lowered(closure) = admitted
            .reached_closure(&source_key)
            .expect("authoritative call closure")
        else {
            panic!("requested call must be lowered");
        };
        assert_eq!(claim.claims, closure.claims);
        assert_eq!(claim.bounds, closure.bounds);
        let original_occurrences = checked
            .source_map()
            .iter()
            .filter(|entry| entry.node_id == requested[1])
            .cloned()
            .collect::<Vec<_>>();
        assert_ne!(
            original_occurrences,
            admitted.wire().source_map.requested_items[1].occurrences,
            "the lowered occurrence table is keyed by the remapped accounting id"
        );
        assert_eq!(claim.source_map, original_occurrences);
        assert!(
            generated
                .artifacts
                .iter()
                .find(|artifact| artifact.path == "src/lib.rs")
                .expect("generated source")
                .contents
                .contains("pub fn oracle_")
        );
    }

    #[trace("FR-039-AC-2", "FR-039-AC-7", "FR-039-AC-11", "TC-053")]
    #[test]
    fn one_routed_profile_admits_function_and_equality_beside_scalar_bound_refusal() {
        use crate::oracle::claim::ClaimDisposition;
        use crate::oracle::equality::{
            CompositeEqualityItem, EqualityOperandDescriptor, EqualityOperatorKind,
        };
        use crate::oracle::function::{
            ExactFunctionBody, ExactFunctionDeclaration, ExactFunctionItem, FunctionParameter,
        };
        use crate::oracle::operator_catalog::IntegerOperator;
        use crate::oracle::scalar::ExactScalarRefusal;

        let source = "language \"ix:native\" edition \"1-draft\";\n\
            profile v = \"filament.value.complete/v1\";\n\
            function add using v(a: Integer, b: Integer): Integer pure { a + b }\n\
            function caller using v(a: Integer, b: Integer): Integer pure { add(a, b) }\n\
            function same using v(a: Integer): Boolean pure { a = a }\n\
            function mixed using v(a: Int[0, 9], p: Integer): Integer pure { a + p }\n";
        let (library_bounds, library_storage) = test_owner_pair();
        let library_exec = fsl_foundation::exec::Exec::route_root(
            &library_bounds,
            fsl_foundation::exec::StorageOwner::new(library_storage, "test.package_items"),
        );
        let checked = admitted_source(source);
        let genuine = crate::replay::compile_admitted(
            crate::replay::CompileRequest::new(
                crate::replay::CompileUnit {
                    source: SourceIdentity::new("test", "package-items.native"),
                    package_name: "package-items".to_owned(),
                    path: "package-items.native",
                    bytes: source.as_bytes(),
                },
                &fsl_model_intake::ModelPackageInput::new(),
                &DependencyInput::default(),
                StageLimits::default(),
                ReplayLimits::default(),
            ),
            &library_exec,
        )
        .expect("same original source supplies the admitted context");
        let mut evidence = CheckedPackageEvidence::new();
        evidence.support_feature("filament.value.complete/v1");
        let recompiled = match CheckedPackageV2::read(
            genuine.package().bytes(),
            CheckedPackageReadLimits::bounded(),
            &evidence,
        ) {
            CheckedPackageV2ReadResult::Admitted(package) => *package,
            other => panic!("actual admitted facade output must read: {other:?}"),
        };
        assert_eq!(
            checked, recompiled,
            "retain the whole unchanged source package"
        );
        assert_eq!(genuine.context().package_name().as_str(), checked.name());

        let integer = checked
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.node_tag.as_ref() == "scalar_type" && node.semantic_form.as_ref() == "integer"
            })
            .expect("Integer scalar type")
            .node_id
            .clone();
        let addition = source_function_body(&checked, "add");
        let unbounded = checked
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                application_identity(node) == Some("filament.op.integer.add")
                    && argument_target(node, 1)
                        .and_then(|target| {
                            checked
                                .resolved_graph()
                                .nodes
                                .iter()
                                .find(|operand| &operand.node_id == target)
                        })
                        .and_then(|operand| bound_member_literal(operand, 0))
                        == Some("p")
            })
            .expect("mixed addition with plain parameter p")
            .node_id
            .clone();
        let call = checked
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.node_tag.as_ref() == "expression" && node.semantic_form.as_ref() == "call"
            })
            .expect("function call")
            .node_id
            .clone();
        let equality = checked
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| application_identity(node) == Some("filament.op.integer.eq"))
            .expect("FSL integer equality")
            .node_id
            .clone();
        let requested = vec![
            addition.clone(),
            call.clone(),
            equality.clone(),
            unbounded.clone(),
        ];
        let call_arguments = source_call_arguments(&checked, &call);
        let lowered = lower_for_test(&checked, &requested, &routed_contract_lowering_profile());
        let admitted = match ContractPackageWireV1::read(
            lowered.package.canonical_bytes().expect("FR-330 bytes"),
            CheckedPackageReadLimits::bounded(),
            &ContractDependencies::new(),
        ) {
            ContractPackageReadResult::Admitted(package) => package,
            other => panic!("one mixed package must admit: {other:?}"),
        };
        assert!(
            admitted
                .wire()
                .feature_accounting
                .iter()
                .all(|record| matches!(record, ContractFeatureRecordV1::Lowered { .. }))
        );
        let function = ExactFunctionDeclaration {
            node_id: addition,
            name: "add".to_owned(),
            parameters: ["a", "b"]
                .into_iter()
                .map(|name| FunctionParameter {
                    name: name.to_owned(),
                    type_node_id: integer.clone(),
                })
                .collect(),
            result_type: integer.clone(),
            body: ExactFunctionBody::Scalar {
                operator: IntegerOperator::Add,
            },
            capability_requirements: Vec::new(),
        };
        let functions = generate_exact_function_oracles(
            &checked,
            &admitted,
            &drivers(&requested),
            &[0],
            &[function],
            &[1],
            &[ExactFunctionItem {
                call_node_id: call,
                function: "add".to_owned(),
                argument_node_ids: call_arguments,
            }],
        )
        .expect("function generation");
        assert!(matches!(
            functions.claim_map.items[0].result,
            ClaimDisposition::Generated(_)
        ));
        let equality = generate_composite_equality_oracles(
            &admitted,
            Some(&checked),
            Some(genuine.context()),
            &drivers(&requested),
            &[2],
            &[CompositeEqualityItem {
                node_id: equality,
                operator: EqualityOperatorKind::Equal,
                left: EqualityOperandDescriptor::typed(integer.clone()),
                right: EqualityOperandDescriptor::typed(integer.clone()),
            }],
            Default::default(),
        )
        .expect("equality generation");
        let ClaimDisposition::Generated(equality_claim) = &equality.claim_map.items[0].result
        else {
            panic!("mixed equality must generate");
        };
        assert_eq!(equality.claim_map.items[0].node_id, requested[2]);
        assert_eq!(equality_claim.node_id, requested[2]);
        assert_eq!(
            equality_claim.contract_package_identity,
            admitted.wire().package.source
        );
        let serialized = serde_json::to_value(equality_claim).expect("equality claim serializes");
        assert_eq!(
            serialized["contract_package_identity"],
            serde_json::to_value(&admitted.wire().package.source).expect("source serializes")
        );
        assert_eq!(
            serialized["node_id"],
            serde_json::to_value(&requested[2]).expect("V2 request serializes")
        );
        assert!(serialized.get("source").is_none());
        assert!(serialized.get("ir_id").is_none());
        let mut positions = drivers(&requested);
        positions[3] = ContractRequestPosition::DriverItem {
            node_id: unbounded.clone(),
            result_selection: own_result(&checked, &unbounded, None),
        };
        let (scalar, _) = generate_contract_scalar_oracles(&checked, &admitted, &positions, &[3])
            .expect("scalar settlement");
        assert!(
            matches!(
                &scalar.claim_map.items[0].result,
                ClaimDisposition::Refused {
                    refusal: ExactScalarRefusal::RequiresBound { unbounded_type }
                } if *unbounded_type == integer
            ),
            "actual scalar decision: {:?}",
            scalar.claim_map.items[0].result
        );
        assert_eq!(scalar.claim_map.items[0].node_id, unbounded);
        assert!(!scalar.artifacts[1].contents.contains("pub fn oracle_"));
        let kani = crate::negotiation_descriptor! {
            identity: "kani".to_owned(),
            advertised: Vec::new(),
            origin: ProviderOrigin::Linked,
            profile: Default::default(),
            domains: None,
            bounds: None,
        };
        let routed = [RoutedGenerationItem::from_descriptor(
            3,
            unbounded,
            Candidate::new(fsl_foundation::BackendId::new("kani")),
            &kani,
        )
        .expect("linked Kani route")
        .with_scalar_selection(
            &admitted,
            package_items(&checked, &admitted, &positions)
                .expect("admitted positions")
                .result_selection(3)
                .expect("fourth driver selection")
                .clone(),
        )];
        let contexts = GenerationContexts {
            kani: Some(KaniGenerationContext {
                ceilings: crate::kani::identity::ProofCeilings {
                    memory_bytes: std::num::NonZeroU64::new(64 * 1024 * 1024)
                        .expect("nonzero ceiling"),
                    wall_clock: std::time::Duration::from_secs(10),
                },
                unwind: filament_codegen_kani_gen::kani::abi::KaniUnwind::Explicit(1),
                requirement_records: &NO_RECORDS,
            }),
        };
        let generated = generate_routed(&checked, &admitted, &positions, &routed, &contexts)
            .expect("Kani produces a typed backend refusal");
        let [output] = generated.items.as_slice() else {
            panic!("one routed driver item");
        };
        assert_eq!(output.request_index, 3);
        assert_eq!(
            output.admitted.record,
            admitted.wire().feature_accounting[3]
        );
        assert_eq!(
            output.admitted.occurrences,
            admitted.wire().source_map.requested_items[3].occurrences
        );
        assert!(matches!(
            &output.output,
            KindOutput::Kani { record, harness }
                if matches!(record.disposition,
                    crate::kani::generate::outcome::ObligationDisposition::RequiresBound { .. })
                    && harness.is_none()
        ));
    }

    struct SelectedFixture {
        checked_bytes: Vec<u8>,
        library: CheckedPackageV2,
        checked: Box<CheckedPackageV2>,
        target: CheckedNodeId,
        second_target: CheckedNodeId,
        call: CheckedNodeId,
        evidence: CheckedPackageEvidence,
    }

    fn selected_fixture() -> SelectedFixture {
        let (bounds, storage) = test_owner_pair();
        let exec = fsl_foundation::exec::Exec::route_root(
            &bounds,
            fsl_foundation::exec::StorageOwner::new(storage, "test.selected_fixture"),
        );
        let library_source = format!(
            "{}function h using v(a: Int[0, 9]): Boolean pure {{ a > 1 }}\n",
            SOURCE.replace("a = a", "a < 5")
        );
        let library_compiled = compile_package(
            CompileRequest::new(
                crate::replay::CompileUnit {
                    source: SourceIdentity::new("test", "geometry"),
                    package_name: "test/geometry".to_owned(),
                    path: "geometry.native",
                    bytes: library_source.as_bytes(),
                },
                &fsl_model_intake::ModelPackageInput::new(),
                &DependencyInput::default(),
                StageLimits::default(),
                ReplayLimits::default(),
            ),
            &exec,
        )
        .expect("library compiles with its own identity");
        let mut library_evidence = CheckedPackageEvidence::new();
        library_evidence.support_feature("filament.value.complete/v1");
        let library = match CheckedPackageV2::read(
            library_compiled.package().bytes(),
            CheckedPackageReadLimits::bounded(),
            &library_evidence,
        ) {
            CheckedPackageV2ReadResult::Admitted(package) => *package,
            other => panic!("library source must admit: {other:?}"),
        };
        let target = library
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.declaration.as_ref().is_some_and(|declaration| {
                    declaration.qualified_name.len() == 1
                        && declaration.qualified_name[0].as_ref() == "f"
                })
            })
            .expect("library function")
            .node_id
            .clone();
        let second_target = library
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.declaration.as_ref().is_some_and(|declaration| {
                    declaration.qualified_name.len() == 1
                        && declaration.qualified_name[0].as_ref() == "h"
                })
            })
            .expect("second library function")
            .node_id
            .clone();
        let import = "import \"test/geometry\" as g;\n";
        let program_source = format!(
            "language \"ix:native\" edition \"1-draft\";\n\
             profile v = \"filament.value.complete/v1\";\n\
             {import}\
             function f using v(a: Int[0, 9]): Boolean pure {{ a < 5 }}\n\
             function p using v(a: Int[0, 9]): Boolean pure {{ g::f(a) and g::h(a) }}\n"
        );
        let dependencies = DependencyInput::new([SuppliedLibrary {
            identity: "test/geometry".to_owned(),
            source: SourceIdentity::new("test", "geometry"),
            path: "geometry.native".to_owned(),
            bytes: library_source.into_bytes(),
        }])
        .expect("one supplied library");
        let (bounds, storage) = test_owner_pair();
        let exec = fsl_foundation::exec::Exec::route_root(
            &bounds,
            fsl_foundation::exec::StorageOwner::new(storage, "test.geometry_program"),
        );
        let compiled = compile_package(
            CompileRequest::new(
                crate::replay::CompileUnit {
                    source: SourceIdentity::new("test", "program"),
                    package_name: "program".to_owned(),
                    path: "program.native",
                    bytes: program_source.as_bytes(),
                },
                &fsl_model_intake::ModelPackageInput::new(),
                &dependencies,
                StageLimits::default(),
                ReplayLimits::default(),
            ),
            &exec,
        )
        .expect("imported call compiles");
        let mut evidence = CheckedPackageEvidence::new();
        evidence.support_feature("filament.value.complete/v1");
        evidence
            .insert_dependency_package("test/geometry", std::sync::Arc::new(library.clone()))
            .expect("retain imported geometry package");
        let checked = match CheckedPackageV2::read(
            compiled.package().bytes(),
            CheckedPackageReadLimits::bounded(),
            &evidence,
        ) {
            CheckedPackageV2ReadResult::Admitted(package) => package,
            other => panic!("selected call must admit: {other:?}"),
        };
        assert!(checked.resolved_graph().nodes.iter().any(|node| {
            node.declaration.as_ref().is_some_and(|declaration| {
                declaration.qualified_name.len() == 1
                    && declaration.qualified_name[0].as_ref() == "f"
            })
        }));
        let call = checked
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.declaration.as_ref().is_some_and(|declaration| {
                    declaration.qualified_name.len() == 1
                        && declaration.qualified_name[0].as_ref() == "p"
                })
            })
            .expect("function reaching both imported calls")
            .node_id
            .clone();
        SelectedFixture {
            checked_bytes: compiled.package().bytes().to_vec(),
            library,
            checked,
            target,
            second_target,
            call,
            evidence,
        }
    }

    #[trace("FR-039-AC-3", "TC-053")]
    #[test]
    fn selected_function_targets_keep_reader_identity_and_order() {
        let SelectedFixture {
            checked_bytes: _,
            library,
            checked,
            target,
            second_target,
            call,
            evidence: _,
        } = selected_fixture();
        let lowered = lower_for_test(&checked, std::slice::from_ref(&call), &profile());
        let bytes = lowered.package.canonical_bytes().expect("FR-330 bytes");
        assert!(matches!(
            ContractPackageWireV1::read(
                bytes,
                CheckedPackageReadLimits::bounded(),
                &ContractDependencies::new(),
            ),
            ContractPackageReadResult::Refused(refusal)
                if refusal.code == CheckedPackageRefusalCode::MissingImport
        ));
        let mut selected_contract = ContractDependencies::new();
        selected_contract.insert(
            "test/geometry",
            ContractDependencyInput {
                identity: "test/geometry",
                package: &library,
            },
        );
        let admitted = match ContractPackageWireV1::read(
            bytes,
            CheckedPackageReadLimits::bounded(),
            &selected_contract,
        ) {
            ContractPackageReadResult::Admitted(package) => package,
            other => panic!("FR-330 reader must admit selected call: {other:?}"),
        };
        let positions = drivers(std::slice::from_ref(&call));
        let items = package_items(&checked, &admitted, &positions).expect("exact request identity");
        let PackageItem::Lowered { closure, .. } = items.at(0, &call).expect("root view") else {
            panic!("selected call must lower");
        };
        assert_eq!(closure.selected_references.len(), 2);
        assert!(closure.selected_references.iter().any(|selected| {
            selected.package.as_ref() == library.name() && selected.node == target
        }));
        assert!(closure.selected_references.iter().any(|selected| {
            selected.package.as_ref() == library.name() && selected.node == second_target
        }));
        assert!(
            closure
                .nodes
                .iter()
                .all(|entry| entry.node.node_id != target)
        );
        let selected = closure
            .selected_references
            .into_iter()
            .map(|reference| (reference.package, reference.node))
            .collect::<Vec<_>>();

        let (bounds, storage) = test_owner_pair();
        let (generated, _) = crate::oracle::scalar::generate_contract_scalar_oracles(
            &checked,
            &admitted,
            &drivers(std::slice::from_ref(&call)),
            &[0],
            &bounds,
            &storage,
        )
        .expect("backend returns a typed result");
        assert!(matches!(
            &generated.claim_map.items[0].result,
            crate::oracle::claim::ClaimDisposition::Refused {
                refusal: crate::oracle::scalar::ExactScalarRefusal::SelectedDependencyUnsupported {
                    references,
                },
            } if references == &selected
        ));

        selected_contract.insert(
            "test/unselected",
            ContractDependencyInput {
                identity: "test/unselected",
                package: &library,
            },
        );
        let extra = match ContractPackageWireV1::read(
            bytes,
            CheckedPackageReadLimits::bounded(),
            &selected_contract,
        ) {
            ContractPackageReadResult::Admitted(package) => package,
            other => panic!("unselected evidence must not replace selected targets: {other:?}"),
        };
        let (bounds, storage) = test_owner_pair();
        let (extra_generated, _) = crate::oracle::scalar::generate_contract_scalar_oracles(
            &checked,
            &extra,
            &drivers(std::slice::from_ref(&call)),
            &[0],
            &bounds,
            &storage,
        )
        .expect("extra unselected package does not redirect CG");
        assert_eq!(extra.wire().package.source, admitted.wire().package.source);
        assert_eq!(extra_generated, generated);
    }

    #[trace("FR-039-AC-3", "TC-053")]
    #[test]
    fn checked_reader_refuses_forged_same_key_local_function() {
        let SelectedFixture {
            checked_bytes,
            library: _,
            checked,
            target,
            second_target: _,
            call: _,
            evidence,
        } = selected_fixture();
        // The source compiler gives independent local and library declarations
        // different keys. Rebinding the local key in canonical checked wire
        // must be refused by Contract IR before the forged pair can reach CG.
        let local = checked
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.declaration.as_ref().is_some_and(|declaration| {
                    declaration.qualified_name.len() == 1
                        && declaration.qualified_name[0].as_ref() == "f"
                })
            })
            .expect("local function")
            .node_id
            .clone();
        assert_ne!(local, target);
        let mut collision: serde_json::Value =
            serde_json::from_slice(&checked_bytes).expect("FSL checked wire");
        replace_exact_node(
            &mut collision,
            &serde_json::to_value(&local).expect("local key"),
            &serde_json::to_value(&target).expect("selected target key"),
        );
        let local_position = checked
            .resolved_graph()
            .nodes
            .iter()
            .position(|node| node.node_id == local)
            .expect("local original position");
        let collision_bytes =
            filament_canonical::to_vec(&collision, filament_canonical::Limits::new(1 << 24))
                .expect("checked wire canonicalizes");
        let refusal = match CheckedPackageV2::read(
            &collision_bytes,
            CheckedPackageReadLimits::bounded(),
            &evidence,
        ) {
            CheckedPackageV2ReadResult::Refused(refusal) => refusal,
            other => panic!("forged same-key wire must refuse before CG: {other:?}"),
        };
        assert_eq!(
            refusal.code,
            CheckedPackageRefusalCode::InvalidSemanticGraph
        );
        assert_eq!(refusal.cause, None);
        assert_eq!(
            refusal.loci[0].path.as_ref().map(|path| path.as_str()),
            Some(format!("/semantic_graph/nodes/{local_position}/node_id/package").as_str())
        );
    }

    /// The FSL temporal fixture of FR-039-AC-12: one clause over a closed one-type model, with an
    /// event-position clock selected for it, emitted by FSL and admitted by Contract IR.
    fn admitted_temporal_source() -> CheckedPackageV2 {
        use filament_semantic_value::checking::{CheckMode, CheckingLimits};
        use serde_json::json;

        let model_id = "qsl4203/model";
        let model_uri = format!("ix://{model_id}");
        let cell_uri = format!("{model_uri}/Cell");
        let cells_uri = format!("{model_uri}/cells");
        let provenance = || {
            json!({"source": {"sourceIdentity": format!("{model_uri}/spec"),
                "path": "model.fspec", "startLine": 1, "startColumn": 1}})
        };
        let model_document = json!({
            "contractVersion": "2.0.0",
            "canonicalization": {"algorithm": "rfc8785-v1"},
            "source": {"identity": format!("{model_uri}/spec"), "version": "1.0.0", "dialect": "spec-bundle"},
            "package": {"identity": model_id, "version": "1.0.0", "mappingVersions": [], "profileVersions": []},
            "occurrences": [], "extensions": [],
            "constructs": [
                {"kind": {"module": model_id, "name": "object_type"}, "moduleVersion": "1.0.0",
                    "construct": {"identity": "none", "shape": "record", "members": {},
                        "meaning": fsl_semantics::model::intake::meaning::OBJECT_TYPE}},
                {"kind": {"module": model_id, "name": "population"}, "moduleVersion": "1.0.0",
                    "construct": {"identity": "none", "shape": "record", "members": {},
                        "meaning": fsl_semantics::model::intake::meaning::POPULATION}}
            ],
            "types": [{"identity": cell_uri, "displayName": "Cell",
                "kind": {"module": model_id, "name": "object_type"}, "roles": [],
                "origin": provenance(), "constraints": [], "extensions": [], "unknownPolicy": "reject",
                "supertypes": [], "fields": [], "operations": [], "relationships": []}],
            "populations": [{"identity": cells_uri, "displayName": "cells",
                "kind": {"module": model_id, "name": "population"}, "members": [cell_uri],
                "extent": "closed", "origin": provenance()}]
        })
        .to_string()
        .into_bytes();
        let (bounds, storage) = test_owner_pair();
        let model_input =
            fsl_model_intake::package_input([model_document.as_slice()], &bounds, &storage)
                .expect("the model package input admits");
        let source = "language \"ix:native\" edition \"1-draft\";\n\
            profile v = \"filament.value.complete/v1\";\n\
            profile t = \"filament.temporal.event-position.false-extension/v1\";\n\
            model M = \"qsl4203/model\";\n\
            temporal Safe using t over (x: M::Cell) clock \"model-steps\" on origin { always[0,0] holds(true) }\n";
        let parsed = fsl_cst::parse(
            &fsl_cst::ParserContext::new(),
            SourceIdentity::new("test", "temporal-routed"),
            "temporal-routed.native",
            source.as_bytes(),
            fsl_cst::SyntaxLimits::default(),
        )
        .expect("the temporal unit parses");
        let unit = fsl_forms::build_unit(&parsed).expect("the temporal unit builds");
        let selections = fsl_semantics::model::intake::admit_unit(
            &unit.selections().models,
            &model_input,
            fsl_semantics::model::accounting::ModelNormalizationLimits::default(),
            &bounds,
            &storage,
        )
        .expect("the model selection admits");
        let graph = fsl_semantics::check::PackageDeclarations::assemble(
            parsed.source().reference().clone(),
            "temporal-routed".to_owned(),
            unit,
            selections,
            Vec::new(),
            &bounds,
            &storage,
        )
        .expect("the package assembles")
        .check(
            CheckMode::Linked,
            CheckingLimits::default(),
            &fsl_eval::value::S6aRewardEvaluator,
        )
        .expect("the temporal package checks");
        let declaration_start = source.find("temporal Safe").expect("temporal declaration");
        let declaration_end = source[declaration_start..]
            .find('\n')
            .map_or(source.len(), |offset| declaration_start + offset);
        let declaration_span = fsl_foundation::Span {
            start: declaration_start,
            end: declaration_end,
        };
        let clocks = graph
            .checked()
            .temporal_clauses()
            .iter()
            .map(|_| {
                fsl_package::temporal_clock_selection(
                    graph.source().clone(),
                    declaration_span,
                    filament_contract_model::ClockConfiguration::EventPosition {
                        sequence_authority: "order-events".into(),
                    },
                )
            })
            .collect::<Vec<_>>();
        let package = fsl_package::CheckedPackage::link(graph);
        let emission = fsl_package::emit(
            &package,
            &fsl_package::EmitRequest::new(fsl_package::EmitLimits::fixture()).selections(&clocks),
        )
        .expect("FSL emits the temporal clause with its clock");
        let bytes = emission.package().bytes();
        let wire: serde_json::Value = serde_json::from_slice(bytes).expect("emitted wire");
        let mut evidence = CheckedPackageEvidence::new();
        for feature in wire["lock"]["required_features"]
            .as_array()
            .expect("required features")
        {
            evidence.support_feature(feature.as_str().expect("feature name"));
        }
        evidence
            .insert_domain_package_document(model_id, model_document)
            .expect("a fresh evidence key");
        match CheckedPackageV2::read(bytes, CheckedPackageReadLimits::bounded(), &evidence) {
            CheckedPackageV2ReadResult::Admitted(package) => *package,
            other => panic!("IR must admit the temporal package: {other:?}"),
        }
    }

    /// One `temporal-satisfaction` envelope item and a candidate advertising the given `advertised` modes for it.
    fn temporal_envelope(
        package: &CheckedPackageV2,
        clause: &CheckedNodeId,
        advertised: Vec<(CapabilityKind, Mode)>,
    ) -> BackendProviderEnvelope {
        BackendProviderEnvelope {
            contract_version: BACKEND_PROVIDER_CONTRACT.to_owned(),
            capability_vocabulary: CAPABILITY_VOCABULARY.to_owned(),
            manifest: vec![crate::negotiation_descriptor! {
                identity: "temporal-engine".to_owned(),
                advertised: advertised,
                origin: ProviderOrigin::Linked,
                profile: Default::default(),
                domains: None,
                bounds: None,
            }],
            items: vec![RequestItem {
                kind: RequestedKind::Known(CapabilityKind::TemporalSatisfaction),
                extent: Some(ExtentClassification {
                    extent: Mode::Bounded,
                    finite_bound_available: true,
                    domains: Vec::new(),
                    bounds: Vec::new(),
                }),
                named_backend: None,
                candidates: Candidates::Set(vec![Candidate::new(fsl_foundation::BackendId::new(
                    "temporal-engine",
                ))]),
                kani_input: Some(KaniRequestInput::Projected(KaniForm::OutsideSet {
                    package: std::sync::Arc::new(package.clone()),
                    node_id: clause.clone(),
                })),
                requirements: Default::default(),
            }],
        }
    }

    #[trace("TC-053", "FR-039-AC-12")]
    #[test]
    fn routed_profile_lowers_an_event_position_temporal_clause_and_negotiates_it() {
        let checked = admitted_temporal_source();
        let clause = checked
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.node_tag.as_ref() == "temporal"
                    && node.semantic_form.as_ref() == "temporal_clause"
            })
            .expect("the FSL temporal clause")
            .node_id
            .clone();
        let lowered = lower_for_test(
            &checked,
            std::slice::from_ref(&clause),
            &routed_contract_lowering_profile(),
        );
        let admitted = match ContractPackageWireV1::read(
            lowered.package.canonical_bytes().expect("FR-330 bytes"),
            CheckedPackageReadLimits::bounded(),
            &ContractDependencies::new(),
        ) {
            ContractPackageReadResult::Admitted(package) => package,
            other => panic!("the temporal package must admit: {other:?}"),
        };
        assert!(
            matches!(
                admitted.wire().feature_accounting.as_slice(),
                [ContractFeatureRecordV1::Lowered { .. }]
            ),
            "the clause must lower, not refuse: {:?}",
            admitted.wire().feature_accounting
        );
        let positions = drivers(std::slice::from_ref(&clause));
        let items = package_items(&checked, &admitted, &positions).expect("one bound item");
        assert!(matches!(
            items.at(0, &clause).expect("the clause position"),
            PackageItem::Lowered { .. }
        ));

        // A candidate advertising the kind settles the lowered item by FR-290 negotiation.
        let supported = negotiate_contract_package(
            &checked,
            &admitted,
            &positions,
            &temporal_envelope(
                &checked,
                &clause,
                vec![(CapabilityKind::TemporalSatisfaction, Mode::Bounded)],
            ),
        )
        .expect("the lowered temporal item negotiates");
        let [settled] = supported.as_slice() else {
            panic!("one item: {supported:?}");
        };
        assert_eq!(
            settled.backend.as_ref().map(|backend| &backend.disposition),
            Some(&SettlementDisposition::Supported {
                backend: "temporal-engine".to_owned()
            })
        );

        // A candidate that does not advertise it is a typed per-item refusal, still negotiated.
        let refused = negotiate_contract_package(
            &checked,
            &admitted,
            &positions,
            &temporal_envelope(
                &checked,
                &clause,
                vec![(CapabilityKind::ValueValidity, Mode::Bounded)],
            ),
        )
        .expect("an unadvertised kind is a per-item disposition");
        let refusal = refused[0]
            .backend
            .as_ref()
            .map(|backend| &backend.disposition);
        assert!(
            matches!(
                refusal,
                Some(
                    SettlementDisposition::Unsupported { .. }
                        | SettlementDisposition::InvalidRequest { .. }
                )
            ),
            "{refusal:?}"
        );
    }

    const VALUE_CLAUSE_SOURCE: &str = "language \"ix:native\" edition \"1-draft\";\n\
        profile v = \"filament.value.complete/v1\";\n\
        function Small using v(n: Int[0, 9]): Boolean pure { n <= 9 }\n";

    /// The body root of the only function of `checked`: the expression node that carries a
    /// `claim` or `declaration` occurrence.
    fn value_clause_root(checked: &CheckedPackageV2) -> (CheckedNodeId, Vec<CheckedOccurrence>) {
        let node = checked
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                &*node.node_tag == "expression"
                    && node.occurrences.iter().any(|occurrence| {
                        matches!(
                            occurrence.role,
                            CheckedOccurrenceRole::Claim | CheckedOccurrenceRole::Declaration
                        )
                    })
            })
            .expect("the function body root carries a claim or declaration occurrence");
        (node.node_id.clone(), node.occurrences.clone())
    }

    /// Settles one Kani item under `form` through the public negotiation entry.
    fn settle_value_clause_form(
        form: KaniForm,
    ) -> crate::routed::vocabulary::SettlementDisposition {
        negotiate_backend_provider(&value_clause_envelope([form]))
            .expect("a valid capability envelope")
            .remove(0)
            .disposition
    }

    fn value_clause_envelope(forms: impl IntoIterator<Item = KaniForm>) -> BackendProviderEnvelope {
        use crate::routed::vocabulary::{CapabilityKind as Kind, ExtentClassification, Mode};
        BackendProviderEnvelope {
            contract_version: BACKEND_PROVIDER_CONTRACT.to_owned(),
            capability_vocabulary: CAPABILITY_VOCABULARY.to_owned(),
            manifest: vec![crate::negotiation_descriptor! {
                identity: "kani".to_owned(),
                advertised: vec![(Kind::ValueValidity, Mode::Bounded)],
                origin: ProviderOrigin::Linked,
                profile: Default::default(),
                domains: None,
                bounds: None,
            }],
            items: forms
                .into_iter()
                .map(|form| RequestItem {
                    kind: RequestedKind::Known(Kind::ValueValidity),
                    extent: Some(ExtentClassification {
                        extent: Mode::Bounded,
                        finite_bound_available: true,
                        domains: Vec::new(),
                        bounds: Vec::new(),
                    }),
                    named_backend: None,
                    candidates: Candidates::Set(vec![Candidate::new(
                        fsl_foundation::BackendId::new("kani"),
                    )]),
                    kani_input: Some(KaniRequestInput::Projected(form)),
                    requirements: Default::default(),
                })
                .collect(),
        }
    }

    fn value_clause(
        package: &CheckedPackageV2,
        node_id: &CheckedNodeId,
        role: CheckedOccurrenceRole,
        ordinal: u64,
    ) -> KaniForm {
        KaniForm::V2ValueClause {
            package: std::sync::Arc::new(package.clone()),
            node_id: node_id.clone(),
            occurrence: CheckedOccurrence { role, ordinal },
        }
    }

    fn invalid_form_refusal(
        disposition: crate::routed::vocabulary::SettlementDisposition,
    ) -> crate::kani::generate::outcome::InvalidObligationItem {
        match disposition {
            SettlementDisposition::InvalidRequest {
                cause: Cause::KaniFormInvalid { refusal, .. },
            } => refusal,
            other => panic!("expected KaniFormInvalid: {other:?}"),
        }
    }

    /// Both authenticated source occurrences select the bounded expression proof.
    #[trace("TC-030", "FR-019-AC-55")]
    #[test]
    fn a_boolean_function_body_root_settles_supported_as_a_value_clause() {
        let checked = admitted_source(VALUE_CLAUSE_SOURCE);
        let (root, occurrences) = value_clause_root(&checked);
        for role in [
            CheckedOccurrenceRole::Claim,
            CheckedOccurrenceRole::Declaration,
        ] {
            let occurrence = occurrences
                .iter()
                .find(|occurrence| occurrence.role == role)
                .expect("authentic value clause occurrence");
            let disposition =
                settle_value_clause_form(value_clause(&checked, &root, role, occurrence.ordinal));
            assert_eq!(
                disposition,
                SettlementDisposition::Supported {
                    backend: "kani".to_owned()
                }
            );
        }
    }

    #[trace("TC-030", "FR-019-AC-55")]
    #[test]
    fn value_clause_nonliteral_narrowing_preserves_the_operator_refusal() {
        let package = admitted_source(
            "language \"ix:native\" edition \"1-draft\";\n\
            profile v = \"filament.value.complete/v1\";\n\
            function f using v(n: Int[0,20], m: Int[0,9]): Boolean pure {\n\
                if n <= 9 then let x = convert<Int[0,9]>(n) in x = m else false\n\
            }",
        );
        let (root, occurrences) = value_clause_root(&package);
        let claim = occurrences
            .iter()
            .find(|seen| seen.role == CheckedOccurrenceRole::Claim)
            .unwrap();
        let disposition = settle_value_clause_form(value_clause(
            &package,
            &root,
            claim.role.clone(),
            claim.ordinal,
        ));
        assert!(
            matches!(
                &disposition,
                SettlementDisposition::Unsupported {
                    cause: Cause::KaniFormRefused {
                        refusal: crate::kani::generate::outcome::UnsupportedObligation::V2ClauseOperatorNotSupported {
                            node_id, operation_identity,
                            ..
                        }, ..
                    }
                } if node_id == &root && operation_identity == "filament.op.numeric.narrow"
            ),
            "{disposition:?}"
        );
    }

    #[trace("TC-030", "FR-019-AC-55")]
    #[test]
    fn value_clause_batch_settles_on_a_live_caller_and_stops_on_a_cancelled_one() {
        use crate::kani::generate::context::GenerationContext;
        use crate::routed::capability::{EnvelopeRefusal, negotiate_backend_provider_with_context};
        use std::sync::Arc;

        let checked = Arc::new(admitted_source(
            "language \"ix:native\" edition \"1-draft\";\n\
            profile v = \"filament.value.complete/v1\";\n\
            function Small using v(n: Int[0,9]): Boolean pure { n <= 9 }\n\
            function Wide using v(m: Int[0,20]): Boolean pure { m >= 0 }\n",
        ));
        let forms = checked.resolved_graph().nodes.iter().filter_map(|node| {
            let claim = node
                .occurrences
                .iter()
                .find(|occurrence| occurrence.role == CheckedOccurrenceRole::Claim)?;
            Some(KaniForm::V2ValueClause {
                package: Arc::clone(&checked),
                node_id: node.node_id.clone(),
                occurrence: claim.clone(),
            })
        });
        let batch = value_clause_envelope(forms);
        assert_eq!(batch.items.len(), 2, "two distinct roots share the package");
        let cancel = filament_exact::Cancel::new();
        for item in &batch.items {
            let singleton = BackendProviderEnvelope {
                contract_version: batch.contract_version.clone(),
                capability_vocabulary: batch.capability_vocabulary.clone(),
                manifest: batch.manifest.clone(),
                items: vec![copy_empty_bound_item(item)],
            };
            negotiate_backend_provider_with_context(
                &mut GenerationContext::new(
                    filament_exact::Bounds::new(
                        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
                        cancel.clone(),
                    ),
                    filament_exact::StorageBudget::new(
                        filament_exact::StorageClass::Workspace,
                        10_000,
                    ),
                ),
                &singleton,
            )
            .unwrap();
        }

        let settled = negotiate_backend_provider_with_context(
            &mut GenerationContext::new(
                filament_exact::Bounds::new(
                    filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
                    cancel.clone(),
                ),
                filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 10_000),
            ),
            &batch,
        )
        .expect("the batch settles on a live caller");
        assert!(
            settled
                .iter()
                .all(|item| matches!(item.disposition, SettlementDisposition::Supported { .. }))
        );

        let cancelled = filament_exact::Cancel::new();
        cancelled.cancel(filament_exact::CancelCause::Requested);
        let error = negotiate_backend_provider_with_context(
            &mut GenerationContext::new(
                filament_exact::Bounds::new(
                    filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
                    cancelled,
                ),
                filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 10_000),
            ),
            &batch,
        )
        .expect_err("a cancelled caller stops the batch");
        assert!(
            matches!(
                error,
                EnvelopeRefusal::ValueClausePreflightStopped {
                    stop: filament_exact::Stop::Cancelled {
                        cause: filament_exact::CancelCause::Requested
                    }
                }
            ),
            "{error:?}"
        );
    }

    #[trace("TC-030", "FR-019-AC-55")]
    #[test]
    fn value_clause_cancelled_caller_stops_without_building_a_function_graph() {
        use crate::kani::generate::context::GenerationContext;
        use crate::oracle::function::take_function_preflight_graph_visits;
        use crate::routed::capability::negotiate_backend_provider_with_context;

        let package = admitted_source(VALUE_CLAUSE_SOURCE);
        let (root, occurrences) = value_clause_root(&package);
        let claim = occurrences
            .iter()
            .find(|seen| seen.role == CheckedOccurrenceRole::Claim)
            .unwrap();
        let envelope = value_clause_envelope([value_clause(
            &package,
            &root,
            claim.role.clone(),
            claim.ordinal,
        )]);
        let _ = take_function_preflight_graph_visits();
        let cancelled = filament_exact::Cancel::new();
        cancelled.cancel(filament_exact::CancelCause::Requested);
        let result = negotiate_backend_provider_with_context(
            &mut GenerationContext::new(
                filament_exact::Bounds::new(
                    filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
                    cancelled,
                ),
                filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 10_000),
            ),
            &envelope,
        );
        assert_eq!(
            take_function_preflight_graph_visits(),
            0,
            "value-clause identity must use the admitted term lookup"
        );
        assert!(
            matches!(
                result,
                Err(EnvelopeRefusal::ValueClausePreflightStopped {
                    stop: filament_exact::Stop::Cancelled {
                        cause: filament_exact::CancelCause::Requested
                    }
                })
            ),
            "{result:?}"
        );
    }

    /// The same node is a clause at its `declaration`/`claim` occurrence and a scalar-operation
    /// claim at its `expression` occurrence: the occurrence selects the form. As a value clause
    /// the expression occurrence is refused, and as a `V2ScalarClaim` the body root keeps its
    /// scalar refusal.
    #[trace("TC-030", "FR-019-AC-55")]
    #[test]
    fn the_occurrence_selects_between_the_value_clause_and_the_scalar_form() {
        let checked = admitted_source(VALUE_CLAUSE_SOURCE);
        let (root, occurrences) = value_clause_root(&checked);
        // An expression occurrence the node does carry is still not a clause occurrence.
        let expression = occurrences
            .iter()
            .find(|occurrence| occurrence.role == CheckedOccurrenceRole::Expression)
            .expect("the body root also carries an expression occurrence")
            .ordinal;
        assert!(matches!(
            invalid_form_refusal(settle_value_clause_form(value_clause(
                &checked,
                &root,
                CheckedOccurrenceRole::Expression,
                expression,
            ))),
            crate::kani::generate::outcome::InvalidObligationItem::ValueClauseOccurrenceMismatch
        ));
        // A `claim`/`declaration` ordinal the node does not carry is not authenticated.
        assert!(matches!(
            invalid_form_refusal(settle_value_clause_form(value_clause(
                &checked,
                &root,
                CheckedOccurrenceRole::Declaration,
                u64::MAX,
            ))),
            crate::kani::generate::outcome::InvalidObligationItem::ValueClauseOccurrenceMismatch
        ));

        // The scalar form for the same body root is unchanged: no scalar result selection.
        let lowered = lower_for_test(
            &checked,
            std::slice::from_ref(&root),
            &routed_contract_lowering_profile(),
        );
        let admitted = match ContractPackageWireV1::read(
            lowered.package.canonical_bytes().expect("FR-330 bytes"),
            CheckedPackageReadLimits::bounded(),
            &ContractDependencies::new(),
        ) {
            ContractPackageReadResult::Admitted(package) => package,
            other => panic!("the value-clause package must admit: {other:?}"),
        };
        let scalar = settle_value_clause_form(KaniForm::V2ScalarClaim {
            package: std::sync::Arc::new(checked.clone()),
            contract: Box::new((*admitted).clone()),
            positions: drivers(std::slice::from_ref(&root)),
            request_index: 0,
            node_id: root.clone(),
        });
        assert!(
            matches!(
                invalid_form_refusal(scalar),
                crate::kani::generate::outcome::InvalidObligationItem::ScalarResultMissing
            ),
            "the scalar form of a clause occurrence stays Invalid"
        );
    }

    /// Nodes that are not an FR-484 value clause keep their own typed refusal.
    #[trace("TC-030", "FR-019-AC-55")]
    #[test]
    fn nodes_that_are_not_boolean_expressions_are_refused_as_invalid_value_clauses() {
        use crate::kani::generate::outcome::InvalidObligationItem as Invalid;
        let checked = admitted_source(VALUE_CLAUSE_SOURCE);
        let (root, occurrences) = value_clause_root(&checked);
        let clause = occurrences
            .iter()
            .find(|occurrence| {
                matches!(
                    occurrence.role,
                    CheckedOccurrenceRole::Claim | CheckedOccurrenceRole::Declaration
                )
            })
            .expect("a clause occurrence")
            .clone();

        // A function declaration is not a form (FR-484 "Forms"): it is no `expression` node.
        let function = checked
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| &*node.node_tag == "function")
            .expect("the function declaration")
            .node_id
            .clone();
        assert!(matches!(
            invalid_form_refusal(settle_value_clause_form(value_clause(
                &checked,
                &function,
                clause.role.clone(),
                clause.ordinal,
            ))),
            Invalid::ValueClauseNotExpression
        ));

        // A node of another package is not in this package.
        let other = admitted_named_source("other-package", VALUE_CLAUSE_SOURCE);
        let (foreign, _) = value_clause_root(&other);
        assert_ne!(foreign, root);
        assert!(matches!(
            invalid_form_refusal(settle_value_clause_form(value_clause(
                &checked,
                &foreign,
                clause.role.clone(),
                clause.ordinal,
            ))),
            Invalid::UnknownNode
        ));

        // A function whose body root is not Boolean is no value clause.
        let wide = admitted_named_source(
            "wide-package",
            "language \"ix:native\" edition \"1-draft\";\n\
             profile v = \"filament.value.complete/v1\";\n\
             function Wide using v(n: Int[0, 9]): Int[0, 10] pure { n + 1 }\n",
        );
        // The integer sum is the body root; as a clause occurrence it is not Boolean.
        let wide_root = wide
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                &*node.node_tag == "expression"
                    && node
                        .occurrences
                        .iter()
                        .any(|occurrence| occurrence.role == CheckedOccurrenceRole::Expression)
            })
            .expect("the integer sum expression")
            .node_id
            .clone();
        assert!(matches!(
            invalid_form_refusal(settle_value_clause_form(value_clause(
                &wide,
                &wide_root,
                CheckedOccurrenceRole::Declaration,
                0,
            ))),
            Invalid::ValueClauseNotBoolean
        ));
    }

    /// QSL-4203: the Driver names every item with a `V2ScalarClaim` form. A lowered temporal
    /// clause under a Kani candidate that advertises the kind must settle by FR-290 as a typed
    /// `unsupported` (no finite encoding), never as `invalid-request` (`ScalarContextMismatch`),
    /// which the Driver renders as `inconsistent-candidates`.
    #[trace("TC-053", "FR-039-AC-12")]
    #[test]
    fn temporal_clause_under_a_scalar_claim_form_settles_unsupported_not_invalid() {
        let checked = admitted_temporal_source();
        let clause = checked
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.node_tag.as_ref() == "temporal"
                    && node.semantic_form.as_ref() == "temporal_clause"
            })
            .expect("the FSL temporal clause")
            .node_id
            .clone();
        let lowered = lower_for_test(
            &checked,
            std::slice::from_ref(&clause),
            &routed_contract_lowering_profile(),
        );
        let admitted = match ContractPackageWireV1::read(
            lowered.package.canonical_bytes().expect("FR-330 bytes"),
            CheckedPackageReadLimits::bounded(),
            &ContractDependencies::new(),
        ) {
            ContractPackageReadResult::Admitted(package) => package,
            other => panic!("the temporal package must admit: {other:?}"),
        };
        let positions = drivers(std::slice::from_ref(&clause));
        let mut envelope = temporal_envelope(
            &checked,
            &clause,
            vec![(CapabilityKind::TemporalSatisfaction, Mode::Bounded)],
        );
        envelope.manifest[0] = crate::negotiation_descriptor! {
            identity: "kani".to_owned(),
            advertised: vec![(CapabilityKind::TemporalSatisfaction, Mode::Bounded)],
            origin: ProviderOrigin::Linked,
            profile: Default::default(),
            domains: None,
            bounds: None,
        };
        envelope.items[0].candidates =
            Candidates::Set(vec![Candidate::new(fsl_foundation::BackendId::new("kani"))]);
        envelope.items[0].kani_input = Some(KaniRequestInput::Projected(KaniForm::V2ScalarClaim {
            package: std::sync::Arc::new(checked.clone()),
            contract: Box::new((*admitted).clone()),
            positions: positions.clone(),
            request_index: 0,
            node_id: clause.clone(),
        }));
        let settled = negotiate_contract_package(&checked, &admitted, &positions, &envelope)
            .expect("the lowered temporal item negotiates per item");
        let disposition = settled[0]
            .backend
            .as_ref()
            .map(|backend| &backend.disposition);
        match disposition {
            Some(SettlementDisposition::Unsupported {
                cause:
                    Cause::KaniFormRefused {
                        refusal:
                            crate::kani::generate::outcome::UnsupportedObligation::NoFiniteEncoding {
                                node_id,
                                node_tag,
                            },
                        ..
                    },
            }) => {
                assert_eq!(node_id, &clause);
                assert_eq!(*node_tag, "temporal");
            }
            other => panic!("expected KaniFormRefused NoFiniteEncoding temporal: {other:?}"),
        }

        // A temporal node with a bad driver position still settles as a position mismatch.
        let mut lookups = crate::kani::generate::negotiate::ScalarFormLookups::new();
        let context = generation_context();
        let mismatched = crate::kani::generate::negotiate::classify_scalar_form(
            &checked,
            &admitted,
            &positions,
            1,
            &clause,
            &mut lookups,
            context.bounds(),
            context.storage(),
        );
        assert!(
            matches!(
                mismatched,
                crate::kani::generate::negotiate::ScalarFormAssessment::Invalid(
                    crate::kani::generate::outcome::InvalidObligationItem::ScalarPositionMismatch
                )
            ),
            "a bad position is not masked by the temporal check"
        );
    }

    #[trace("TC-053", "FR-039-AC-12")]
    #[test]
    fn lowered_temporal_item_reaching_generation_is_typed_and_never_a_panic() {
        let checked = admitted_temporal_source();
        let clause = checked
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.node_tag.as_ref() == "temporal"
                    && node.semantic_form.as_ref() == "temporal_clause"
            })
            .expect("the FSL temporal clause")
            .node_id
            .clone();
        let lowered = lower_for_test(
            &checked,
            std::slice::from_ref(&clause),
            &routed_contract_lowering_profile(),
        );
        let admitted = match ContractPackageWireV1::read(
            lowered.package.canonical_bytes().expect("FR-330 bytes"),
            CheckedPackageReadLimits::bounded(),
            &ContractDependencies::new(),
        ) {
            ContractPackageReadResult::Admitted(package) => package,
            other => panic!("the temporal package must admit: {other:?}"),
        };
        let contexts = GenerationContexts {
            kani: Some(KaniGenerationContext {
                ceilings: crate::kani::identity::ProofCeilings {
                    memory_bytes: std::num::NonZeroU64::new(64 * 1024 * 1024)
                        .expect("nonzero ceiling"),
                    wall_clock: std::time::Duration::from_secs(10),
                },
                unwind: filament_codegen_kani_gen::kani::abi::KaniUnwind::Explicit(1),
                requirement_records: &NO_RECORDS,
            }),
        };
        let positions = drivers(std::slice::from_ref(&clause));
        for (identity, origin) in [
            ("kani", ProviderOrigin::Linked),
            ("temporal-process", ProviderOrigin::Process),
        ] {
            let descriptor = crate::negotiation_descriptor! {
                identity: identity.to_owned(),
                advertised: vec![(CapabilityKind::TemporalSatisfaction, Mode::Bounded)],
                origin: origin,
                profile: Default::default(),
                domains: None,
                bounds: None,
            };
            let item = RoutedGenerationItem::from_descriptor(
                0,
                clause.clone(),
                Candidate::new(fsl_foundation::BackendId::new(identity)),
                &descriptor,
            )
            .expect("routed item")
            .with_scalar_selection(
                &admitted,
                package_items(&checked, &admitted, &positions)
                    .expect("admitted positions")
                    .result_selection(0)
                    .expect("driver selection")
                    .clone(),
            );
            let result = generate_routed_impl(
                crate::generation_context::generation_context!(),
                &checked,
                &admitted,
                &positions,
                &[item],
                &contexts,
            );
            match origin {
                ProviderOrigin::Process => {
                    let generated = result.expect("a process arm admits the lowered temporal item");
                    assert!(matches!(generated.items[0].output, KindOutput::Process));
                }
                _ => {
                    let generated =
                        result.expect("Kani refuses the item per item, not the request");
                    let KindOutput::Kani { record, harness } = &generated.items[0].output else {
                        panic!("a Kani arm output: {:?}", generated.items[0].output);
                    };
                    assert!(
                        harness.is_none(),
                        "no harness for a lowered temporal clause"
                    );
                    assert!(
                        matches!(
                            record.disposition,
                            crate::kani::generate::outcome::ObligationDisposition::Unsupported { .. }
                        ),
                        "{:?}",
                        record.disposition
                    );
                }
            }
        }
    }
    /// FR-039-AC-12 control: a sibling scalar item of another tag keeps its disposition under the
    /// real routed profile, which now also lists `temporal` and `model`.
    #[trace("TC-053", "FR-039-AC-12")]
    #[test]
    fn routed_profile_keeps_a_sibling_scalar_item_disposition() {
        use crate::oracle::claim::ClaimDisposition;

        let source = SOURCE.replace("Boolean pure { a = a }", "Int[0, 18] pure { a + a }");
        let checked = admitted_source(&source);
        let expression = checked
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| application_identity(node) == Some("filament.op.integer.add"))
            .expect("FSL integer addition")
            .node_id
            .clone();
        let conversion = checked
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                application_identity(node) == Some("filament.op.numeric.narrow")
                    && argument_target(node, 0) == Some(&expression)
            })
            .expect("direct narrow for the bounded result")
            .node_id
            .clone();
        let roots = [expression.clone(), conversion.clone()];
        let lowered = lower_for_test(&checked, &roots, &routed_contract_lowering_profile());
        let admitted = match ContractPackageWireV1::read(
            lowered.package.canonical_bytes().expect("FR-330 bytes"),
            CheckedPackageReadLimits::bounded(),
            &ContractDependencies::new(),
        ) {
            ContractPackageReadResult::Admitted(package) => package,
            other => panic!("IR must admit the bounded expression: {other:?}"),
        };
        assert!(
            admitted
                .wire()
                .feature_accounting
                .iter()
                .all(|record| matches!(record, ContractFeatureRecordV1::Lowered { .. })),
            "{:?}",
            admitted.wire().feature_accounting
        );
        let positions = [
            ContractRequestPosition::DriverItem {
                node_id: expression.clone(),
                result_selection: own_result(&checked, &expression, Some(&conversion)),
            },
            ContractRequestPosition::ContextRoot {
                node_id: conversion,
            },
        ];
        let (bounds, storage) = test_owner_pair();
        let (generated, indexes) = crate::oracle::scalar::generate_contract_scalar_oracles(
            &checked,
            &admitted,
            &positions,
            &[0],
            &bounds,
            &storage,
        )
        .expect("the sibling scalar item generates");
        assert!(
            matches!(
                generated.claim_map.items[indexes[0]].result,
                ClaimDisposition::Generated(_)
            ),
            "{:?}",
            generated.claim_map.items[indexes[0]].result
        );
    }

    /// FR-039-AC-12: a requested `model` node used to settle IR `unsupported{model}`. Under the real
    /// routed profile it is now `lowered`, and the scalar oracle gives the typed per-item
    /// `BlockedOnUpstream` (FSpec-language #120) refusal by the node's graph tag, with no artifact.
    /// An enum `variant_type` node cannot be built here: the admitted fixture model declares no variants.
    #[trace("TC-053", "FR-039-AC-12")]
    #[test]
    fn routed_profile_lowers_a_requested_model_node_and_the_scalar_oracle_refuses_it() {
        use crate::oracle::claim::{ClaimDisposition, UpstreamBlocker};
        use crate::oracle::scalar::ExactScalarRefusal;

        let checked = admitted_temporal_source();
        let model = checked
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| node.node_tag.as_ref() == "model")
            .expect("the clause's model-typed node")
            .node_id
            .clone();
        let lowered = lower_for_test(
            &checked,
            std::slice::from_ref(&model),
            &routed_contract_lowering_profile(),
        );
        let admitted = match ContractPackageWireV1::read(
            lowered.package.canonical_bytes().expect("FR-330 bytes"),
            CheckedPackageReadLimits::bounded(),
            &ContractDependencies::new(),
        ) {
            ContractPackageReadResult::Admitted(package) => package,
            other => panic!("the model package must admit: {other:?}"),
        };
        assert!(
            matches!(
                admitted.wire().feature_accounting.as_slice(),
                [ContractFeatureRecordV1::Lowered { .. }]
            ),
            "a model node lowers rather than settling unsupported: {:?}",
            admitted.wire().feature_accounting
        );
        let positions = drivers(std::slice::from_ref(&model));
        let (bounds, storage) = test_owner_pair();
        let (generated, indexes) = crate::oracle::scalar::generate_contract_scalar_oracles(
            &checked,
            &admitted,
            &positions,
            &[0],
            &bounds,
            &storage,
        )
        .expect("a model root is a per-item refusal");
        assert!(
            matches!(
                generated.claim_map.items[indexes[0]].result,
                ClaimDisposition::Refused {
                    refusal: ExactScalarRefusal::BlockedOnUpstream {
                        issue: UpstreamBlocker::FilamentSpecLanguage120,
                        ..
                    }
                }
            ),
            "{:?}",
            generated.claim_map.items[indexes[0]].result
        );
        assert!(
            generated
                .artifacts
                .iter()
                .all(|artifact| !artifact.contents.contains("pub fn oracle_"))
        );
    }
}
