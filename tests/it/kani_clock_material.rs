// SPDX-License-Identifier: AGPL-3.0-or-later
//! Original model clock identity through the shared proof material and snapshot replay.

use std::collections::BTreeMap;

use filament_checked::{key::DeclarationKey, model::domain_package::DomainPackageRef};
use filament_codegen_core::core::{
    physical_layout::{Domain, LayoutError, Word},
    proof_material::{
        prepare, Invocation, KaniMaterial, MaterialError, MemberOrigin, Occurrence,
        PopulationReplayError, PopulationSiteWords, ProofRefusal, RuleKind, SourceReadTypes,
        SourceSelection,
    },
};
use filament_contract_model::{
    CheckedOccurrenceRole, NativeJoinLocus, NativeJoinLocusSource, RequirementRecord,
};
use filament_exact::{FieldValue, Needed, PhysicalStop, Stop, StorageClass, Value};
use fsl_package_read::{
    input_preparation::InputPreparation, source_model_availability::UnavailableSourceModels,
};
use fsl_proof_ir::{
    shape::{ScalarLaw, Shape},
    term::Bounds as ProofBounds,
};
use fsl_semantics::check::StateModelAssembly;
use fsl_semantics::model::{
    accounting::ModelNormalizationLimits,
    clock_reference::identity::PlaceIdentity,
    key::PopulationKey,
    observation::{ModelSelections, ObservationLimits},
    state::StateModel,
};
use ix_trace_rs::trace;
use serde_json::json;

use super::kani_population_material::{
    identity, initial_snapshot, model, with_imported_model, OriginalTypes, DOMAIN, NODE,
    POPULATION, POPULATION_BOUND, PRECONDITION,
};

fn clock_model() -> serde_json::Value {
    let mut document = model();
    document["types"][1]["relationships"] = json!([]);
    let reference = format!("ix://{DOMAIN}/ClockRef");
    document["types"].as_array_mut().unwrap().push(json!({
        "identity": &reference, "displayName": "ClockRef", "kind": "reference",
        "target": "ix://filament/native/Clock", "roles": [], "constraints": [],
        "extensions": [], "unknownPolicy": "reject", "origin": { "generated": {
            "generatorIdentity": &reference, "generatorVersion": "1.0.0", "inputIdentities": [&reference]
        }}
    }));
    let fields = document["types"][1]["fields"].as_array_mut().unwrap();
    let template = fields[0].clone();
    for (name, target) in [
        ("timer", "ix://filament/native/Clock"),
        ("clock_ref", reference.as_str()),
    ] {
        let identity = format!("{NODE}/{name}");
        let mut field = template.clone();
        field["identity"] = json!(&identity);
        field["name"] = json!(name);
        field["typeRef"] = json!(target);
        field["origin"]["generated"]["generatorIdentity"] = json!(&identity);
        field["origin"]["generated"]["inputIdentities"] = json!([&identity]);
        fields.push(field);
    }
    document
}

#[test]
#[trace("FR-060-AC-2", "FR-060-AC-3", "FR-060-AC-4")]
fn checked_clock_reference_retains_the_declared_place_universe_and_slot() {
    replay_checked_clock_reference(ReplayWorkspace::Admit);
}

#[test]
#[trace("FR-060-AC-3", "FR-060-AC-4")]
fn checked_clock_reference_replay_honors_the_original_workspace_limit() {
    replay_checked_clock_reference(ReplayWorkspace::Refuse);
}

enum ReplayWorkspace {
    Admit,
    Refuse,
}

fn replay_checked_clock_reference(workspace: ReplayWorkspace) {
    let workspace_bytes = match workspace {
        ReplayWorkspace::Admit => 128 * 1024 * 1024,
        ReplayWorkspace::Refuse => 64 * 1024 * 1024,
    };
    let source = format!(
        "dimension Time; unit ms : Time = rational(1, 1); time M dense unit ms;\n\
         {POPULATION_BOUND}\n\
         {PRECONDITION}"
    );
    with_imported_model(
        clock_model(),
        "profile t = \"filament.temporal.complete/v1\";",
        &source,
        workspace_bytes,
        |bare, packages, emitted, bounds, storage| {
            let selection = [DomainPackageRef {
                identity: DOMAIN.to_owned(),
            }];
            let selected = ModelSelections::new(&selection, &[]);
            let mut world = bare.world(bounds, storage).unwrap();
            let mut model = StateModel::new_retaining(
                selected,
                world.types().checked_copy(bounds, storage).unwrap(),
                packages,
                ModelNormalizationLimits::default(),
                bounds,
                storage,
            )
            .unwrap();
            let operations = model
                .operation_table(&BTreeMap::new(), bounds, storage)
                .unwrap();
            let keys = emitted.context().wire_graph();
            let (_, mut availability) = UnavailableSourceModels::read_bounded(
                bare,
                true,
                false,
                bounds,
                storage,
                Some(keys),
            )
            .unwrap();
            let locus = NativeJoinLocus {
                source: NativeJoinLocusSource::Package,
                form: "clock-proof-input",
            };
            let mut intake = InputPreparation::new(bounds, storage, locus);
            availability.prepare_timed_models(&mut intake).unwrap();
            let (_, sources, _) = availability
                .direct_dense_tables(&model, &operations, keys, &mut intake)
                .unwrap();
            let units = emitted
                .context()
                .units()
                .filter_map(|unit| {
                    let [name] = unit.qualified_name() else {
                        return None;
                    };
                    Some((name.as_str().to_owned(), unit.id()))
                })
                .collect();
            world
                .read_dense_model_data_bounded(&mut model, &sources, &units, bounds, storage)
                .unwrap();
            let prepared = bare
                .prepare_protocol_model(
                    &world,
                    selected,
                    packages,
                    ModelNormalizationLimits::default(),
                    bounds,
                    storage,
                )
                .unwrap();
            let table = prepared.clock_declarations();
            let (template, _) = table
                .entries()
                .next()
                .expect("the real admitted clock declaration");
            let population = table
                .source_declarations()
                .scope(&DeclarationKey {
                    package: DOMAIN.to_owned(),
                    node: POPULATION.to_owned(),
                })
                .expect("the original clock population scope");
            let place = PlaceIdentity {
                population,
                template: template.clone(),
                owner: "a".to_owned(),
                indices: Vec::new(),
            }
            .encode(filament_canonical::Limits::new(4096))
            .unwrap();
            let state = prepared
                .model()
                .admit_initial(
                    &initial_snapshot(Some(&place)),
                    &identity(),
                    ObservationLimits::default(),
                    bounds,
                    storage,
                )
                .unwrap()
                .0;
            let admitted = bare
                .admit_prepared_protocol_state(
                    &prepared,
                    &selection[0],
                    &state,
                    identity(),
                    bounds,
                    storage,
                )
                .unwrap();
            let original = admitted
                .authority()
                .expect("prepared model owns the clock observation");
            let observation = bare.proof_observation(&prepared, original).unwrap();

            let package = bare.package();
            let requirement = package.requirement_items().iter().find(|row| {
            row.occurrence.role == CheckedOccurrenceRole::Claim && matches!(
                &row.record, Some(RequirementRecord::OperationContract(contract)) if !contract.populations.is_empty())
        }).unwrap();
            let occurrence =
                Occurrence::from_checked(package, &requirement.claim, &requirement.occurrence)
                    .unwrap();
            let declarations = OriginalTypes(bare.identities().unwrap());
            let scope = ProofBounds::admit(Box::new([]), Box::new([]), 0, None).unwrap();
            let invocation = Invocation::<(), ()>::InputsOnly;
            let types = SourceReadTypes::project(
                SourceSelection {
                    original: occurrence,
                    origin: MemberOrigin::Requirement(requirement),
                    rule: RuleKind::Precondition,
                    scope: &scope,
                    invocation: &invocation,
                },
                &declarations,
                bounds,
                storage,
            )
            .unwrap();
            let source = types.member().unwrap();
            let observed = observation.member(&source, bounds, storage).unwrap();
            let prepared = prepare(&observed, bounds, storage).unwrap();
            let material =
                KaniMaterial::admit_observed(&prepared, observed.population_scope()).unwrap();
            let program = material.program();
            let (site, layout, key) = material
                .plan()
                .manifest()
                .find_map(|(representation, layout)| {
                    let Shape::Population { key, .. } = program.shape(representation.shape())?
                    else {
                        return None;
                    };
                    layout.draw.as_ref()?;
                    Some((representation.site(), layout, *key))
                })
                .unwrap();
            let mut words = vec![Word::I64(0); layout.physical.slots().lanes().len()];
            material
                .plan()
                .observe(program, site, &Value::Population(key.clone()), &mut words)
                .unwrap();
            let replay = material.plan().replay_population(
                program,
                bare,
                &[PopulationSiteWords {
                    site,
                    words: &words,
                }],
            );
            if matches!(workspace, ReplayWorkspace::Refuse) {
                assert!(matches!(
                    replay,
                    Err(PopulationReplayError::Material(MaterialError::Proof(
                        ProofRefusal::Stopped(Stop::Physical(PhysicalStop::WorkspaceLimit {
                            class: StorageClass::Workspace,
                            bound,
                            requested: Needed::Exact(requested),
                        })),
                    ))) if bound == workspace_bytes && requested > bound
                ));
                return;
            }
            let replay = replay.unwrap();
            let replay = replay
                .authority()
                .expect("the original FSL owner re-admits the clock place");
            let population = PopulationKey::decode(POPULATION.to_owned());
            let environment = replay.environment();
            let object = &environment.population_members(&population).unwrap()[0];
            assert!(
                matches!(environment.objects().object(object).unwrap().get("clock_ref"),
            Some(FieldValue::Present(Value::ClockReference(clock))) if clock.text() == place && clock.universe() == object.universe())
            );

            let physical = &layout.physical;
            let rank = physical
                .nodes()
                .iter()
                .find(|node| {
                    matches!(
                        program.shape(node.shape),
                        Some(Shape::Scalar(ScalarLaw::ClockReference))
                    )
                })
                .unwrap()
                .words
                .start;
            assert_eq!(
                physical.slots().lanes()[rank].domain,
                Domain::Unsigned {
                    minimum: 0,
                    maximum: 0
                }
            );
            words[rank] = Word::I64(1);
            assert!(
                matches!(material.plan().replay_population(program, bare, &[PopulationSiteWords { site, words: &words }]),
            Err(PopulationReplayError::Material(MaterialError::SiteLayout { cause: LayoutError::Domain { position }, .. }))
                if position == rank)
            );
        },
    );
}
