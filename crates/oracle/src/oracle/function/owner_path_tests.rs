use super::*;
use filament_contract_model::{
    CheckedNodeId, CheckedPackageEvidence, CheckedPackageReadLimits, CheckedPackageV2,
    CheckedPackageV2ReadResult,
};
use filament_eval::{Body, ChildRequest, FamilyOutcome, Resume, Transition};
use filament_exact::{Bounds, Cancel, Integer, NodeKey, Outcome, Stop, Value, ValueLimits};
use filament_semantic_value::catalog::InternalFault;
use filament_semantic_value::location::ExpressionLocation as Location;
use filament_semantic_value::object_closure::ObjectClosure;
use filament_codegen_core::core::fsl_replay::{
    DependencyInput, ReplayLimits, StageLimits, acquire_checked_closure,
};
use fsl_foundation::{SourceIdentity, exec::{Exec, StorageOwner}};
use fsl_replay_spine::spine::compile::CompileUnit;
use ix_trace_rs::trace;
use std::sync::Arc;

fn fsl_exec(bounds: &Bounds, storage: &filament_exact::StorageBudget) -> Exec<'_> {
    Exec::route_root(bounds, StorageOwner::new(storage.clone(), "test.oracle_owner"))
}

#[trace("FR-018-AC-33", "FR-021-AC-36")]
#[test]
fn original_encoders_preserve_absent_empty_and_populated_invariant_forms() {
    const MODEL: &str = "test/original-encoding";
    for slot in ["absent", "empty", "populated"] {
        let mut packages = fsl_model_intake::ModelPackageInput::new();
        let mut model_document = None;
        let model_selection = if slot == "absent" {
            String::new()
        } else {
            let invariant = if slot == "populated" {
                "invariant NonNegative { self.amount >= 0 };"
            } else {
                ""
            };
            let model = format!(
                "language \"ix:native\" edition \"1-draft\";\n\
                     domain \"{MODEL}\";\n\
                     object Money {{ amount: Integer; {invariant} }}\n"
            );
            packages = fsl_model_intake::package_input([model.as_bytes()])
                .expect("the original model unit compiles");
            model_document = Some(
                serde_json::to_vec(packages.get(MODEL).expect("compiled model").tree())
                    .expect("the owner-produced model document serializes"),
            );
            format!("model M = \"{MODEL}\";\n")
        };
        let source = format!(
            "language \"ix:native\" edition \"1-draft\";\n\
                 profile v = \"filament.value.complete/v1\";\n\
                 {model_selection}\
                 function keep using v(x: Integer): Integer pure {{ x }}\n"
        );
        let bounds = Bounds::new(ValueLimits { integer_bits: 4096, decimal_digits: 4096, scale_expansion: 4096, text_input_bytes: 1 << 20, text_scalars: 1 << 20, normalized_scalars: 1 << 20, unit_edges: 1 << 20, value_occurrences: 1 << 20 }, Cancel::new());
        let storage = filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24);
        let exec = fsl_exec(&bounds, &storage);
        let compiled = filament_codegen_core::core::fsl_replay::compile_admitted(
            fsl_replay_spine::spine::compile::CompileRequest::new(
                fsl_replay_spine::spine::compile::CompileUnit {
                    source: fsl_foundation::SourceIdentity::new("test", "original-encoding"),
                    package_name: "original-encoding".to_owned(),
                    path: "original-encoding.native",
                    bytes: source.as_bytes(),
                },
                &packages,
                &DependencyInput::default(),
                StageLimits::default(),
                ReplayLimits::default(),
            ),
            &exec,
        )
        .unwrap_or_else(|error| panic!("the {slot} original source must compile: {error:?}"));
        let mut evidence = CheckedPackageEvidence::new();
        evidence.support_feature("filament.value.complete/v1");
        if let Some(document) = &model_document {
            evidence
                .insert_domain_package_document(MODEL, document.as_slice())
                .expect("retain the original owner-produced model evidence");
        }
        let CheckedPackageV2ReadResult::Admitted(package) = CheckedPackageV2::read(
            compiled.package().bytes(),
            CheckedPackageReadLimits::bounded(),
            &evidence,
        ) else {
            panic!("the {slot} source emission must genuinely admit");
        };
        match (slot, package.type_invariant_form_rows()) {
            ("absent", None) => {}
            ("empty", Some(rows)) => assert!(rows.is_empty()),
            ("populated", Some(rows)) => {
                assert_eq!(rows.len(), 1);
                assert_eq!(rows[0].clause.as_ref(), "NonNegative");
            }
            _ => panic!("the {slot} case did not establish its original carrier state"),
        }
        let core = crate::core::ir::original_encoding::encode_original_package_bytes(&package)
            .expect("the original package encodes");
        let equality = crate::oracle::equality::encode_original_package(&package)
            .expect("the equality wrapper encodes the original package");
        let function = package_bytes(&package).expect("the function wrapper encodes");
        for bytes in [core.as_slice(), equality.as_bytes(), function.as_slice()] {
            assert_eq!(bytes, compiled.package().bytes(), "the {slot} owner bytes");
            assert_eq!(
                bytes,
                compiled.context().package_bytes(),
                "the {slot} context"
            );
        }
        let CheckedPackageV2ReadResult::Admitted(readback) =
            CheckedPackageV2::read(&core, CheckedPackageReadLimits::bounded(), &evidence)
        else {
            panic!("the original {slot} re-encoding must admit");
        };
        assert_eq!(
            readback.graph().to_owned_wire(),
            package.graph().to_owned_wire()
        );
    }

    /// The owner-path identity comparison reads FSLs closure bytes, which carry the packages
    /// `requirement_items`; `package_bytes` must be the one canonical re-encoding that carries them
    /// too (QSL-2940: it once dropped them, so every such package was refused OwnerIdentityMismatch).
    #[test]
    fn package_bytes_carry_requirement_items_and_equal_the_fsl_closure_bytes() {
        let bounds = Bounds::new(ValueLimits { integer_bits: 4096, decimal_digits: 4096, scale_expansion: 4096, text_input_bytes: 1 << 20, text_scalars: 1 << 20, normalized_scalars: 1 << 20, unit_edges: 1 << 20, value_occurrences: 1 << 20 }, Cancel::new());
        let storage = filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 24);
        let exec = fsl_exec(&bounds, &storage);
        let compiled = filament_codegen_core::core::fsl_replay::compile_admitted(
            fsl_replay_spine::spine::compile::CompileRequest::new(
            fsl_replay_spine::spine::compile::CompileUnit {
                source: fsl_foundation::SourceIdentity::new("test", "bytes.native"),
                package_name: "bytes".to_owned(),
                path: "bytes.native",
                bytes: b"language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\nfunction t using v(x: Int[0, 9]): Int[0, 10] pure { x + 1 }\n",
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &fsl_replay_spine::spine::DependencyInput::default(),
            fsl_replay_base::limits::spine_limits::StageLimits::default(),
            fsl_replay_base::bounds::ReplayLimits::default(),
            )
            , &exec
        )
        .expect("the one-operation package compiles");
        let mut evidence = CheckedPackageEvidence::new();
        evidence.support_feature("filament.value.complete/v1");
        let CheckedPackageV2ReadResult::Admitted(package) = CheckedPackageV2::read(
            compiled.package().bytes(),
            CheckedPackageReadLimits::bounded(),
            &evidence,
        ) else {
            panic!("the one-operation package is admitted");
        };
        assert!(
            !package.requirement_items().is_empty(),
            "FSL emits a requirement item for the scalar operation"
        );
        let bytes = package_bytes(&package).expect("the package encodes");
        assert_eq!(bytes, compiled.package().bytes());
        assert_eq!(
            bytes,
            crate::core::ir::original_encoding::encode_original_package_bytes(&package)
                .expect("the original package encodes")
        );
    }

    const SOURCE: &str = concat!(
        "language \"ix:native\" edition \"1-draft\";\n",
        "profile v = \"filament.value.complete/v1\";\n",
        "function f using v(x: Integer): Integer pure { x }\n",
        "function g using v(x: Integer): Integer pure { x }\n",
    );
    const OTHER_SOURCE: &str = concat!(
        "language \"ix:native\" edition \"1-draft\";\n",
        "profile v = \"filament.value.complete/v1\";\n",
        "function f using v(x: Integer): Integer pure { x }\n",
    );
    const LIBRARY_SOURCE: &str = concat!(
        "language \"ix:native\" edition \"1-draft\";\n",
        "profile v = \"filament.value.complete/v1\";\n",
        "function imported using v(x: Integer): Integer pure { x }\n",
        "function outer using v(x: Integer): Integer pure { imported(x) }\n",
    );

    fn identity() -> SourceIdentity {
        SourceIdentity::new("agent-ix", "function-owner")
    }

    fn admitted() -> (CheckedPackageV2, CheckedNodeId, CheckedNodeId) {
        let bounds = test_bounds(Cancel::new());
        let storage = test_storage();
        let exec = fsl_exec(&bounds, &storage);
        let compiled = acquire_checked_closure(
            CompileUnit {
                source: identity(),
                package_name: "function-owner".to_owned(),
                path: "function-owner.native",
                bytes: SOURCE.as_bytes(),
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &DependencyInput::default(),
            StageLimits::default(),
            ReplayLimits::default(),
            &exec,
        )
        .expect("genuine checked source");
        let mut evidence = CheckedPackageEvidence::new();
        evidence.support_feature("filament.value.complete/v1");
        let read = CheckedPackageV2::read(
            compiled.package().package().bytes(),
            CheckedPackageReadLimits::bounded(),
            &evidence,
        );
        let CheckedPackageV2ReadResult::Admitted(package) = read else {
            panic!("the same FSL emission must be admitted by Contract IR: {read:?}");
        };
        let function = |name: &str| {
            package
                .resolved_graph()
                .nodes
                .iter()
                .find(|node| {
                    node.declaration
                        .as_ref()
                        .is_some_and(|decl| decl.qualified_name == [Box::<str>::from(name)])
                })
                .expect("named source function")
                .node_id
                .clone()
        };
        let f = function("f");
        let g = function("g");
        (*package, f, g)
    }

    fn separately_admitted_unit() -> CheckedPackageV2 {
        let bounds = test_bounds(Cancel::new());
        let storage = test_storage();
        let exec = fsl_exec(&bounds, &storage);
        let compiled = acquire_checked_closure(
            CompileUnit {
                source: identity(),
                package_name: "function-owner".to_owned(),
                path: "function-owner.native",
                bytes: OTHER_SOURCE.as_bytes(),
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &DependencyInput::default(),
            StageLimits::default(),
            ReplayLimits::default(),
            &exec,
        )
        .expect("second genuine checked source");
        let mut evidence = CheckedPackageEvidence::new();
        evidence.support_feature("filament.value.complete/v1");
        let CheckedPackageV2ReadResult::Admitted(package) = CheckedPackageV2::read(
            compiled.package().package().bytes(),
            CheckedPackageReadLimits::bounded(),
            &evidence,
        ) else {
            panic!("the second FSL emission must be admitted by Contract IR");
        };
        *package
    }

    fn imported() -> (
        CheckedPackageV2,
        Arc<CheckedPackageV2>,
        CheckedNodeId,
        DependencyInput,
        String,
    ) {
        let library_source = SourceIdentity::new("agent-ix", "function-library");
        let bounds = test_bounds(Cancel::new());
        let storage = test_storage();
        let exec = fsl_exec(&bounds, &storage);
        let library_compiled = acquire_checked_closure(
            CompileUnit {
                source: library_source.clone(),
                package_name: "test/function-library".to_owned(),
                path: "function-library.native",
                bytes: LIBRARY_SOURCE.as_bytes(),
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &DependencyInput::default(),
            StageLimits::default(),
            ReplayLimits::default(),
            &exec,
        )
        .expect("genuine library source");
        let mut library_evidence = CheckedPackageEvidence::new();
        library_evidence.support_feature("filament.value.complete/v1");
        let library_read = CheckedPackageV2::read(
            library_compiled.package().package().bytes(),
            CheckedPackageReadLimits::bounded(),
            &library_evidence,
        );
        let CheckedPackageV2ReadResult::Admitted(library) = library_read else {
            panic!("Contract IR must admit the library: {library_read:?}");
        };
        let library = Arc::new(*library);
        let function = library
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.declaration.as_ref().is_some_and(|declaration| {
                    declaration.qualified_name == [Box::<str>::from("imported")]
                })
            })
            .expect("library function declaration")
            .node_id
            .clone();
        let unit_source = concat!(
            "language \"ix:native\" edition \"1-draft\";\n",
            "profile v = \"filament.value.complete/v1\";\n",
            "import \"test/function-library\" as lib;\n",
            "function caller using v(x: Integer): Integer pure { lib::imported(x) }\n",
        );
        let dependencies = DependencyInput::new([fsl_replay_spine::spine::SuppliedLibrary {
            identity: "test/function-library".to_owned(),
            source: library_source,
            path: "function-library.native".to_owned(),
            bytes: LIBRARY_SOURCE.as_bytes().to_vec(),
        }])
        .expect("one authentic supplied library");
        let unit_bounds = test_bounds(Cancel::new());
        let unit_storage = test_storage();
        let unit_exec = fsl_exec(&unit_bounds, &unit_storage);
        let unit_compiled = acquire_checked_closure(
            CompileUnit {
                source: identity(),
                package_name: "function-importer".to_owned(),
                path: "function-importer.native",
                bytes: unit_source.as_bytes(),
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &dependencies,
            StageLimits::default(),
            ReplayLimits::default(),
            &unit_exec,
        )
        .expect("unit imports the supplied library");
        let mut unit_evidence = CheckedPackageEvidence::new();
        unit_evidence.support_feature("filament.value.complete/v1");
        unit_evidence
            .insert_dependency_package("test/function-library", Arc::clone(&library))
            .expect("retain the admitted declaring package");
        let CheckedPackageV2ReadResult::Admitted(unit) = CheckedPackageV2::read(
            unit_compiled.package().package().bytes(),
            CheckedPackageReadLimits::bounded(),
            &unit_evidence,
        ) else {
            panic!("Contract IR must admit the importing unit");
        };
        (
            *unit,
            library,
            function,
            dependencies,
            unit_source.to_owned(),
        )
    }

    fn test_bounds(cancel: Cancel) -> Bounds {
        Bounds::new(
            ValueLimits {
                integer_bits: u64::MAX,
                decimal_digits: u64::MAX,
                scale_expansion: u64::MAX,
                text_input_bytes: u64::MAX,
                text_scalars: u64::MAX,
                normalized_scalars: u64::MAX,
                unit_edges: u64::MAX,
                value_occurrences: u64::MAX,
            },
            cancel,
        )
    }

    fn test_storage() -> filament_exact::StorageBudget {
        filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1 << 20)
    }

    fn test_origins() -> filament_eval::origins::CheckedOriginMaps<'static> {
        filament_eval::origins::CheckedOriginMaps {
            units: &[],
            expression: None,
        }
    }

    struct EchoFactory;
    impl BodyFactory for EchoFactory {
        fn begin(&self) -> Box<dyn Body> {
            Box::new(EchoBody)
        }
    }
    struct EchoBody;
    impl Body for EchoBody {
        fn resume(
            &mut self,
            input: Resume,
            _context: &mut filament_eval::LiveContext,
            _exec: &mut filament_eval::Exec<'_>,
        ) -> Result<Transition, filament_eval::BodyFailure> {
            match input {
                Resume::Start(mut arguments) if arguments.len() == 1 => {
                    Ok(Transition::Done(Evaluation::completed(arguments.remove(0))))
                }
                _ => Err(InternalFault::new("generated_function", "unexpected_resume").into()),
            }
        }
    }

    struct SitedCallFactory {
        callee: NodeKey,
        site: Location,
    }

    impl BodyFactory for SitedCallFactory {
        fn begin(&self) -> Box<dyn Body> {
            Box::new(SitedCallBody {
                callee: self.callee.clone(),
                site: self.site.clone(),
            })
        }
    }

    struct SitedCallBody {
        callee: NodeKey,
        site: Location,
    }

    impl Body for SitedCallBody {
        fn resume(
            &mut self,
            input: Resume,
            _context: &mut filament_eval::LiveContext,
            _exec: &mut filament_eval::Exec<'_>,
        ) -> Result<Transition, filament_eval::BodyFailure> {
            match input {
                Resume::Start(arguments) => Ok(Transition::Call(ChildRequest {
                    callee: self.callee.clone(),
                    arguments,
                    site: self.site.clone(),
                })),
                Resume::Child(result) => Ok(Transition::Done(*result)),
                Resume::Again => {
                    Err(InternalFault::new("generated_function", "unexpected_resume").into())
                }
            }
        }
    }

    #[trace("TC-031", "FR-021-AC-35", "FR-021-AC-36")]
    #[test]
    fn checked_owner_path_applies_a_genuine_source_callable() {
        let (package, f, _) = admitted();
        let dependencies = DependencyInput::default();
        let bounds = test_bounds(Cancel::new());
        let origins = test_origins();
        let mut exec =
            filament_eval::Exec::new(&bounds, &origins, filament_eval::StorageLimits::default());
        let value = Value::Integer(Integer::from(4_u64));
        let result = apply_checked_function(
            CheckedFunctionSource {
                source: identity(),
                path: "function-owner.native",
                bytes: SOURCE.as_bytes(),
                packages: &[],
                dependencies: &dependencies,
                limits: StageLimits::default(),
                replay_limits: ReplayLimits::default(),
                body_resources: CheckedFunctionResources::default(),
            },
            &package,
            &package,
            &f,
            vec![value],
            ObjectClosure::default(),
            &mut exec,
            #[expect(
                clippy::result_large_err,
                reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
            )]
            |_, _, _| Ok(EchoFactory),
        )
        .expect("same source and admitted identities")
        .expect("leaf terminal result");
        assert!(matches!(
            result.outcome,
            FamilyOutcome::Evaluated(Outcome::Completed(Value::Integer(ref number)))
                if *number == Integer::from(4_u64)
        ));
    }

    #[trace(
        "TC-031",
        "FR-021-AC-35",
        "FR-021-AC-36",
        "bounded-execution-cancellation"
    )]
    #[test]
    fn checked_owner_path_applies_nested_callable_and_propagates_cancel() {
        let (unit, library, function, dependencies, source_bytes) = imported();
        assert_ne!(unit.name(), library.name());
        assert!(unit
            .lock()
            .dependency_selections
            .iter()
            .any(|selection| selection.identity.as_ref() == library.name()));
        let bounds = test_bounds(Cancel::new());
        let origins = test_origins();
        let mut exec =
            filament_eval::Exec::new(&bounds, &origins, filament_eval::StorageLimits::default());
        let result = apply_checked_function(
            CheckedFunctionSource {
                source: identity(),
                path: "function-importer.native",
                bytes: source_bytes.as_bytes(),
                packages: &[],
                dependencies: &dependencies,
                limits: StageLimits::default(),
                replay_limits: ReplayLimits::default(),
                body_resources: CheckedFunctionResources::default(),
            },
            &unit,
            &library,
            &function,
            vec![Value::Integer(Integer::from(6_u64))],
            ObjectClosure::default(),
            &mut exec,
            #[expect(
                clippy::result_large_err,
                reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
            )]
            |handle, selection, resources| {
                assert_eq!(
                    selection.owner_package_name(),
                    &owner_name(&library).expect("IR library identity")
                );
                assert_eq!(
                    selection.key(),
                    &checked_function_key(
                        &library,
                        &function,
                        &resources.bounds,
                        &resources.storage,
                    )
                    .expect("IR declaration identity")
                );
                assert_eq!(
                    handle.handle().package_name(),
                    &owner_name(&unit).expect("IR unit identity")
                );
                Ok(EchoFactory)
            },
        )
        .expect("FSL selected the locked imported declaration")
        .expect("the leaf completed the imported callable");
        assert!(matches!(
            result.outcome,
            FamilyOutcome::Evaluated(Outcome::Completed(Value::Integer(ref number)))
                if *number == Integer::from(6_u64)
        ));
    }

    #[trace("TC-031", "FR-021-AC-17", "FR-021-AC-36")]
    #[test]
    fn nested_call_site_comes_from_the_selected_checked_body() {
        let (unit, library, imported_function, dependencies, source_bytes) = imported();
        let bounds = test_bounds(Cancel::new());
        let storage = test_storage();
        let exec = fsl_exec(&bounds, &storage);
        let acquired = acquire_checked_closure(
            CompileUnit {
                source: identity(),
                package_name: "function-importer".to_owned(),
                path: "function-importer.native",
                bytes: source_bytes.as_bytes(),
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &dependencies,
            StageLimits::default(),
            ReplayLimits::default(),
            &exec,
        )
        .expect("FSL retains the imported closure");
        let handle = &acquired;
        let bounds = test_bounds(Cancel::new());
        let storage = test_storage();
        let caller = unit
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.declaration.as_ref().is_some_and(|declaration| {
                    declaration.qualified_name == [Box::<str>::from("caller")]
                })
            })
            .expect("admitted caller")
            .node_id
            .clone();
        let call = unit
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.node_tag.as_ref() == "expression" && node.semantic_form.as_ref() == "call"
            })
            .expect("checked nested call")
            .node_id
            .clone();
        let occurrence = unit
            .source_map()
            .iter()
            .find(|entry| entry.node_id == call && entry.role == CheckedOccurrenceRole::Expression)
            .expect("exact expression occurrence in the IR-admitted source map");
        let caller_selection =
            select_checked_callable(&unit, &unit, &caller, handle, &bounds, &storage)
                .expect("FSL selects the own caller");
        let site =
            selected_nested_call_site(&unit, &call, handle, &caller_selection, &bounds, &storage)
                .expect("FSL issues this caller's nested site");
        assert_eq!(site.owner_package_name(), &owner_name(&unit).unwrap());
        let issued = handle
            .handle()
            .nested_call_site(
                &caller_selection,
                NestedCallOccurrence::new(
                    checked_function_key(&unit, &call, &bounds, &storage)
                        .expect("admitted call identity"),
                    occurrence.ordinal,
                ),
                &bounds,
                &storage,
            )
            .expect("FSL issues the IR-selected occurrence");
        assert_eq!(site.location(), issued.location());
        assert!(matches!(
            &site.location().origin,
            filament_semantic_value::location::ExpressionOwner::Body { function, .. } if function == "caller"
        ));

        let wrong_ordinal = handle.handle().nested_call_site(
            &caller_selection,
            NestedCallOccurrence::new(
                checked_function_key(&unit, &call, &bounds, &storage)
                    .expect("admitted call identity"),
                occurrence.ordinal + 100,
            ),
            &bounds,
            &storage,
        );
        assert!(matches!(
            wrong_ordinal,
            Err(NestedCallSiteRefusal::UnknownOccurrence)
        ));

        let imported_selection = select_checked_callable(
            &unit,
            &library,
            &imported_function,
            handle,
            &bounds,
            &storage,
        )
        .expect("FSL selects the imported declaration");
        assert!(matches!(
            selected_nested_call_site(&unit, &call, handle, &imported_selection, &bounds, &storage,),
            Err(CheckedFunctionError::OwnerIdentityMismatch)
        ));

        let outer = library
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.declaration.as_ref().is_some_and(|declaration| {
                    declaration.qualified_name == [Box::<str>::from("outer")]
                })
            })
            .expect("admitted imported caller")
            .node_id
            .clone();
        let imported_call = library
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.node_tag.as_ref() == "expression" && node.semantic_form.as_ref() == "call"
            })
            .expect("admitted imported caller's call")
            .node_id
            .clone();
        let outer_selection =
            select_checked_callable(&unit, &library, &outer, handle, &bounds, &storage)
                .expect("FSL selects the imported caller");
        let imported_site = selected_nested_call_site(
            &library,
            &imported_call,
            handle,
            &outer_selection,
            &bounds,
            &storage,
        )
        .expect("FSL issues the imported caller's site");
        assert_eq!(
            imported_site.owner_package_name(),
            &owner_name(&library).expect("IR library identity")
        );
        assert!(matches!(
            &imported_site.location().origin,
            filament_semantic_value::location::ExpressionOwner::Body { function, .. } if function == "outer"
        ));
    }

    #[trace("TC-031", "FR-021-AC-17", "FR-021-AC-35", "FR-021-AC-36")]
    #[test]
    fn own_and_imported_callers_charge_their_checked_nested_site() {
        let (unit, library, _, dependencies, source_bytes) = imported();
        for (caller_package, caller_name, callee_name) in [
            (&unit, "caller", "imported"),
            (&library, "outer", "imported"),
        ] {
            let function = |package: &CheckedPackageV2, name: &str| {
                package
                    .resolved_graph()
                    .nodes
                    .iter()
                    .find(|node| {
                        node.declaration.as_ref().is_some_and(|declaration| {
                            declaration.qualified_name == [Box::<str>::from(name)]
                        })
                    })
                    .expect("admitted callable")
                    .node_id
                    .clone()
            };
            let caller = function(caller_package, caller_name);
            let callee = function(&library, callee_name);
            let call = caller_package
                .resolved_graph()
                .nodes
                .iter()
                .find(|node| {
                    node.node_tag.as_ref() == "expression" && node.semantic_form.as_ref() == "call"
                })
                .expect("admitted nested call")
                .node_id
                .clone();
            let source = || CheckedFunctionSource {
                source: identity(),
                path: "function-importer.native",
                bytes: source_bytes.as_bytes(),
                packages: &[],
                dependencies: &dependencies,
                limits: StageLimits::default(),
                replay_limits: ReplayLimits::default(),
                body_resources: CheckedFunctionResources::default(),
            };
            let argument = || vec![Value::Integer(Integer::from(6_u64))];

            let bounds = test_bounds(Cancel::new());
            let origins = test_origins();
            let mut exec = filament_eval::Exec::new(
                &bounds,
                &origins,
                filament_eval::StorageLimits::default(),
            );
            let completed = apply_checked_function(
                source(),
                &unit,
                caller_package,
                &caller,
                argument(),
                ObjectClosure::default(),
                &mut exec,
                #[expect(
                    clippy::result_large_err,
                    reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
                )]
                |handle, caller_selection, resources| {
                    let callee_selection = select_checked_callable(
                        &unit,
                        &library,
                        &callee,
                        handle,
                        &resources.bounds,
                        &resources.storage,
                    )?;
                    let site = selected_nested_call_site(
                        caller_package,
                        &call,
                        handle,
                        caller_selection,
                        &resources.bounds,
                        &resources.storage,
                    )?;
                    Ok(SitedCallFactory {
                        callee: callee_selection.key().clone(),
                        site: site.location().clone(),
                    })
                },
            )
            .expect("FSL selects both callables and the checked child site")
            .expect("the leaf applies the interpreted child");
            assert!(matches!(
                completed.outcome,
                FamilyOutcome::Evaluated(Outcome::Completed(Value::Integer(ref number)))
                    if *number == Integer::from(6_u64)
            ));
            let cancel = Cancel::new();
            cancel.cancel(filament_exact::CancelCause::Requested);
            let cancelled_bounds = test_bounds(cancel);
            let origins = test_origins();
            let mut cancelled_exec = filament_eval::Exec::new(
                &cancelled_bounds,
                &origins,
                filament_eval::StorageLimits::default(),
            );
            let stopped = apply_checked_function(
                source(),
                &unit,
                caller_package,
                &caller,
                argument(),
                ObjectClosure::default(),
                &mut cancelled_exec,
                #[expect(
                    clippy::result_large_err,
                    reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
                )]
                |handle, caller_selection, resources| {
                    let callee_selection = select_checked_callable(
                        &unit,
                        &library,
                        &callee,
                        handle,
                        &resources.bounds,
                        &resources.storage,
                    )?;
                    let site = selected_nested_call_site(
                        caller_package,
                        &call,
                        handle,
                        caller_selection,
                        &resources.bounds,
                        &resources.storage,
                    )?;
                    Ok(SitedCallFactory {
                        callee: callee_selection.key().clone(),
                        site: site.location().clone(),
                    })
                },
            )
            .expect("the same checked child site is admitted before execution")
            .expect("cancellation is an evaluation stop");
            assert!(matches!(
                stopped.outcome,
                FamilyOutcome::Evaluated(Outcome::Stopped(Stop::Cancelled {
                    cause: filament_exact::CancelCause::Requested
                }))
            ));
            assert_eq!(cancelled_exec.stop_record(None).steps, 1);
        }
    }

    #[trace("TC-031", "FR-021-AC-35")]
    #[test]
    fn malformed_source_stops_at_acquisition() {
        let (package, f, _) = admitted();
        let dependencies = DependencyInput::default();
        let bounds = test_bounds(Cancel::new());
        let origins = test_origins();
        let mut exec =
            filament_eval::Exec::new(&bounds, &origins, filament_eval::StorageLimits::default());
        let refusal = apply_checked_function(
            CheckedFunctionSource {
                source: identity(),
                path: "function-owner.native",
                bytes: b"not a FSL unit",
                packages: &[],
                dependencies: &dependencies,
                limits: StageLimits::default(),
                replay_limits: ReplayLimits::default(),
                body_resources: CheckedFunctionResources::default(),
            },
            &package,
            &package,
            &f,
            vec![Value::Integer(Integer::from(4_u64))],
            ObjectClosure::default(),
            &mut exec,
            #[expect(
                clippy::result_large_err,
                reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
            )]
            |_, _, _| Ok(EchoFactory),
        )
        .expect_err("malformed source must issue no checked handle");
        assert!(matches!(refusal, CheckedFunctionError::Acquisition(_)));
    }

    #[trace("TC-031", "FR-021-AC-37")]
    #[test]
    fn genuine_other_unit_identity_stops_before_lookup_or_registration() {
        let (package, f, _) = admitted();
        let other = separately_admitted_unit();
        assert_eq!(package.name(), other.name());
        assert_ne!(
            package_bytes(&package).unwrap(),
            package_bytes(&other).unwrap()
        );
        let dependencies = DependencyInput::default();
        let bounds = test_bounds(Cancel::new());
        let origins = test_origins();
        let mut exec =
            filament_eval::Exec::new(&bounds, &origins, filament_eval::StorageLimits::default());
        let refusal = apply_checked_function(
            CheckedFunctionSource {
                source: identity(),
                path: "function-owner.native",
                bytes: SOURCE.as_bytes(),
                packages: &[],
                dependencies: &dependencies,
                limits: StageLimits::default(),
                replay_limits: ReplayLimits::default(),
                body_resources: CheckedFunctionResources::default(),
            },
            &other,
            &package,
            &f,
            vec![Value::Integer(Integer::from(4_u64))],
            ObjectClosure::default(),
            &mut exec,
            #[expect(
                clippy::result_large_err,
                reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
            )]
            |_, _, _| Ok(EchoFactory),
        )
        .expect_err("another admitted unit cannot authorize this source");
        assert!(matches!(
            refusal,
            CheckedFunctionError::OwnerIdentityMismatch
        ));
    }

    #[trace("TC-031", "FR-021-AC-35", "FR-021-AC-37")]
    #[test]
    fn unrelated_declaring_package_cannot_authorize_a_callable() {
        let (unit, f, _) = admitted();
        let unrelated = separately_admitted_unit();
        assert_eq!(unit.name(), unrelated.name());
        assert_ne!(
            package_bytes(&unit).unwrap(),
            package_bytes(&unrelated).unwrap()
        );
        let bounds = test_bounds(Cancel::new());
        let storage = test_storage();
        let exec = fsl_exec(&bounds, &storage);
        let acquisition = acquire_checked_closure(
            CompileUnit {
                source: identity(),
                package_name: "function-owner".to_owned(),
                path: "function-owner.native",
                bytes: SOURCE.as_bytes(),
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &DependencyInput::default(),
            StageLimits::default(),
            ReplayLimits::default(),
            &exec,
        )
        .expect("genuine checked source");
        let bounds = test_bounds(Cancel::new());
        let storage = test_storage();
        assert!(matches!(
            select_checked_callable(&unit, &unrelated, &f, &acquisition, &bounds, &storage),
            Err(CheckedFunctionError::OwnerIdentityMismatch)
        ));
    }

    #[trace("TC-031", "FR-021-AC-37")]
    #[test]
    fn post_lookup_guard_refuses_a_genuine_second_selection() {
        let (package, f, g) = admitted();
        let bounds = test_bounds(Cancel::new());
        let storage = test_storage();
        let exec = fsl_exec(&bounds, &storage);
        let acquisition = acquire_checked_closure(
            CompileUnit {
                source: identity(),
                package_name: "function-owner".to_owned(),
                path: "function-owner.native",
                bytes: SOURCE.as_bytes(),
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &DependencyInput::default(),
            StageLimits::default(),
            ReplayLimits::default(),
            &exec,
        )
        .expect("same source");
        let bounds = test_bounds(Cancel::new());
        let storage = test_storage();
        let owner = owner_name(&package).expect("IR package id");
        let second = acquisition
            .handle()
            .lookup_callable(
                &owner,
                &checked_function_key(&package, &g, &bounds, &storage).expect("IR node id"),
                &bounds,
                &storage,
            )
            .expect("genuine second callable");
        assert!(matches!(
            validate_selected_callable(
                &owner,
                &checked_function_key(&package, &f, &bounds, &storage).expect("IR node id"),
                &second,
            ),
            Err(CheckedFunctionError::OwnerIdentityMismatch)
        ));
    }
}
