// SPDX-License-Identifier: AGPL-3.0-or-later
//! Checked Package population evidence through the shared Kani material.

use std::collections::BTreeMap;

use filament_checked::model::domain_package::DomainPackageRef;
use filament_codegen_core::core::{
    physical_layout::{Activity, Domain, LayoutError, Word},
    proof_material::{
        prepare, Invocation, KaniMaterial, MaterialError, MemberOrigin, Occurrence,
        PopulationReplayError, PopulationSiteWords, RuleKind, SourceReadTypes, SourceSelection,
    },
};
use filament_contract_model::{
    CheckedOccurrenceRole, CheckedPackageReadLimits, CheckedPackageV2, CheckedPackageV2ReadResult,
    RequirementRecord, SelectedExactIdentities,
};
use filament_exact::{
    Bounds, Cancel, FieldValue, NodeKey, PopulationId, StorageBudget, StorageClass, Value as Exact,
};
use fsl_foundation::exec::{Exec, StorageOwner};
use fsl_package_read::{
    source_read::{equality_witness, identity_rows},
    BarePackage, BareSupply, EnvironmentRelationship, EnvironmentRelationshipEnd,
    EnvironmentRelationshipInstance, ProofObservation, ProofPopulationSnapshot,
    ProofSnapshotCandidate,
};
use fsl_proof_ir::{
    shape::{Declarations, DomainSite, Nominal, ReferenceDomain, Shape},
    term::{Bounds as ProofBounds, ProofRefusal},
};
use fsl_replay::{
    compile_admitted, AdmittedContext, CompileRequest, CompileUnit, DependencyInput, EmittedUnit,
    ReplayLimits, SourceIdentity, StageLimits,
};
use fsl_semantics::model::{
    accounting::ModelNormalizationLimits,
    key::PopulationKey,
    observation::{
        DocumentRef, EnvironmentObject, EnvironmentPopulation, ModelSelections, ObservationLimits,
        SnapshotValue,
    },
};
use ix_trace_rs::trace;
use serde_json::{json, Value};

pub(super) const DOMAIN: &str = "ir268.test/domain";
pub(super) const NODE: &str = "ix://ir268.test/domain/Node";
pub(super) const POPULATION: &str = "ix://ir268.test/domain/CollectionNodes";
pub(super) const POPULATION_BOUND: &str = "bound Nodes on M::CollectionNodes [2]";
const SOURCE: &str = "ix://ir268.test/spec";
const RELATIONSHIP: &str = "ix://ir268.test/domain/relationship/Node-links-Node";

pub(super) const PRECONDITION: &str = "pre ReadsNodes using v on M::Node::visit {\n\
    forall(candidate in allInstances<M::Node>(M::CollectionNodes) : deref(candidate).score >= 0)\n\
    }";

pub(super) struct OriginalTypes<'a>(pub(super) &'a SelectedExactIdentities);

impl<'a> Declarations<'a> for OriginalTypes<'_> {
    fn exact_identities(&self) -> &SelectedExactIdentities {
        self.0
    }

    fn nominal(&self, _: &NodeKey) -> Option<Nominal<'a>> {
        None
    }

    fn reference(
        &self,
        _: DomainSite<'_, 'a>,
    ) -> Result<Option<ReferenceDomain<'a>>, ProofRefusal<'a>> {
        Ok(None)
    }

    fn population(
        &self,
        _: DomainSite<'_, 'a>,
    ) -> Result<Option<(&'a filament_exact::ValueType, &'a PopulationId)>, ProofRefusal<'a>> {
        Ok(None)
    }
}

#[trace("FR-060-AC-3", "FR-060-AC-4", "FR-060-AC-6")]
#[test]
fn checked_population_replay_preserves_the_changed_field_and_qualified_link() {
    with_proof_observation(
        PRECONDITION,
        |bare, observation, changed, bounds, storage| {
            let package = bare.package();
            let requirement = package.requirement_items().iter().find(|row| {
            row.occurrence.role == CheckedOccurrenceRole::Claim && matches!(
                &row.record, Some(RequirementRecord::OperationContract(contract)) if !contract.populations.is_empty()
            )
        }).expect("the checked package retains the exact population requirement");
            let original =
                Occurrence::from_checked(package, &requirement.claim, &requirement.occurrence)
                    .unwrap();
            let declarations = OriginalTypes(bare.identities().unwrap());
            let bounds_of_member = ProofBounds::admit(Box::new([]), Box::new([]), 0, None).unwrap();
            let invocation = Invocation::<(), ()>::InputsOnly;
            let types = SourceReadTypes::project(
                SourceSelection {
                    origin: MemberOrigin::Requirement(requirement),
                    original,
                    rule: RuleKind::Precondition,
                    scope: &bounds_of_member,
                    invocation: &invocation,
                },
                &declarations,
                bounds,
                storage,
            )
            .unwrap();
            let member = types.member().unwrap();
            let observed = observation.member(&member, bounds, storage).unwrap();
            let prepared = prepare(&observed, bounds, storage).unwrap();
            let material =
                KaniMaterial::admit_observed(&prepared, observed.population_scope()).unwrap();
            let program = material.program();
            let (representation, layout) = material
                .plan()
                .manifest()
                .find(|(representation, layout)| {
                    layout.draw.is_some()
                        && matches!(
                            program.shape(representation.shape()),
                            Some(Shape::Population { .. })
                        )
                })
                .expect("the original checked population is a physical site");
            let site = representation.site();
            let Shape::Population { key, .. } = program.shape(representation.shape()).unwrap()
            else {
                unreachable!()
            };
            let population = Exact::Population((*key).clone());
            let length = layout.physical.slots().lanes().len();
            let mut original_words = vec![Word::I64(0); length];
            material
                .plan()
                .observe(program, site, &population, &mut original_words)
                .unwrap();
            let mut words = vec![Word::I64(0); length];
            material
                .plan()
                .observe_snapshot(program, site, &population, changed, &mut words)
                .unwrap();
            assert_ne!(words, original_words);

            let accepted = material
                .plan()
                .replay_population(
                    program,
                    bare,
                    &[PopulationSiteWords {
                        site,
                        words: &words,
                    }],
                )
                .unwrap();
            let candidate = accepted
                .authority()
                .expect("FSL re-admits the changed physical observation");
            let environment = candidate.environment();
            let members = environment
                .population_members(&PopulationKey::decode(POPULATION.into()))
                .unwrap();
            let original_members = observation
                .original()
                .environment()
                .population_members(&PopulationKey::decode(POPULATION.into()))
                .unwrap();
            let retired = &original_members[1];
            let replacement = &members[1];
            assert_eq!(retired.object().as_str(), "b");
            assert_eq!(replacement.object().as_str(), "c");
            assert_eq!(retired.universe(), replacement.universe());
            assert_eq!(retired.object_type(), replacement.object_type());
            assert!(environment.objects().object(retired).is_none());
            assert!(environment.objects().object(replacement).is_some());
            let object = members
                .iter()
                .find(|member| member.object().as_str() == "a")
                .unwrap();
            assert!(
                matches!(environment.objects().object(object).unwrap().get("score"),
            Some(FieldValue::Present(Exact::Integer(value))) if value.to_u64() == Some(2))
            );
            let declared = filament_checked::key::DeclarationKey {
                package: DOMAIN.into(),
                node: RELATIONSHIP.into(),
            };
            let extent = environment
                .extents()
                .unwrap()
                .document_extent(&declared, bounds)
                .unwrap()
                .unwrap();
            let actual = extent.links().next().unwrap();
            let expected = link("c");
            assert_eq!(actual.authored, expected.ends);
            assert_eq!(
                [actual.positions.source, actual.positions.target],
                expected.positions
            );

            // The original rank table contains one possible population-qualified endpoint.
            let physical = &layout.physical;
            let slots = physical.slots();
            let (_, first_member) = physical.children(0).next().unwrap();
            let root = &physical.nodes()[0];
            let rank = (root.words.start..first_member.words.start)
                .find(|&position| {
                    let lane = slots.lanes()[position];
                    lane.domain
                        == Domain::Unsigned {
                            minimum: 0,
                            maximum: 0,
                        }
                        && matches!(lane.activity, Activity::When { .. })
                        && slots.node_active(lane.activity, &words, bounds).unwrap()
                })
                .expect("the active relationship has a checked endpoint rank");
            words[rank] = Word::I64(1);
            assert!(
                matches!(material.plan().replay_population(program, bare, &[PopulationSiteWords { site, words: &words }]),
            Err(PopulationReplayError::Material(MaterialError::SiteLayout { cause: LayoutError::Domain { position }, .. }))
                if position == rank)
            );
            let foreign_site = program
                .read_site_ids()
                .iter()
                .copied()
                .find(|&id| id != site)
                .unwrap();
            assert!(matches!(
                material.plan().replay_population(program, bare, &[PopulationSiteWords { site: foreign_site, words: &original_words }]),
                Err(PopulationReplayError::Material(MaterialError::NoncanonicalSite(refused))) if refused == foreign_site
            ));
        },
    );
}

pub(super) fn model() -> Value {
    let mut document = super::kani_obligations_symbolic_domains::model_document();
    let node = &mut document["types"][1];
    let mut score = node["fields"][0].clone();
    score["identity"] = json!(format!("{NODE}/score"));
    score["name"] = json!("score");
    score["origin"]["generated"]["inputIdentities"] = json!([format!("{NODE}/score")]);
    score["multiplicity"] = json!({"lower": 1, "upper": 1, "ordered": false, "unique": true});
    node["fields"] = json!([score]);
    node["relationships"] = json!([{
        "identity": RELATIONSHIP, "category": "structural", "composite": false,
        "direction": "source-to-target",
        "origin": {"source": {"sourceIdentity": SOURCE, "path": "spec.fspec", "startLine": 1, "startColumn": 1}},
        "sourceEnd": {"type": NODE, "role": "links",
            "multiplicity": {"lower": 0, "upper": 2, "ordered": true, "unique": true}},
        "targetEnd": {"type": NODE,
            "multiplicity": {"lower": 0, "upper": 2, "ordered": true, "unique": true}}
    }]);
    node["operations"] = json!([{
        "identity": format!("{NODE}/visit"), "name": "visit", "params": [], "pre": [], "post": [],
        "origin": {"source": {"sourceIdentity": SOURCE, "path": "spec.fspec", "startLine": 1, "startColumn": 1}},
        "frame": {"modifies": [], "creates": [], "deletes": []}
    }]);
    document
}

pub(super) fn identity() -> DocumentRef {
    DocumentRef {
        authority: "agent-ix".to_owned(),
        identity: "population-material".to_owned(),
    }
}

pub(super) fn initial_snapshot(place: Option<&str>) -> BTreeMap<DocumentRef, Vec<u8>> {
    let identity = identity();
    let mut document = json!({
        "format": "filament.state.snapshot/v1",
        "identity": {"authority": &identity.authority, "identity": &identity.identity},
        "observation": "current", "model": {"identity": DOMAIN},
        "anchor": {"kind": "initialization", "name": "start"},
        "populations": [{"population": POPULATION, "complete": true,
            "objects": [
                {"key": "a", "type": NODE, "fields": {"score": {"integer": "1"}}},
                {"key": "b", "type": NODE, "fields": {"score": {"integer": "0"}}}
            ]}]
    });
    if let Some(place) = place {
        for object in document["populations"][0]["objects"]
            .as_array_mut()
            .unwrap()
        {
            object["fields"]["clock_ref"] =
                json!({ "reference": { "population": POPULATION, "key": place }});
        }
    }
    BTreeMap::from([(identity, serde_json::to_vec(&document).unwrap())])
}

fn population(score: &str, target: &str) -> EnvironmentPopulation {
    let object = |key: &str, score: &str| EnvironmentObject {
        key: key.into(),
        type_identity: filament_checked::key::DeclarationKey {
            package: DOMAIN.into(),
            node: NODE.into(),
        },
        fields: vec![("score".into(), SnapshotValue::integer(score))],
    };
    EnvironmentPopulation {
        population: PopulationKey::decode(POPULATION.into()),
        complete: true,
        objects: vec![object("a", score), object(target, "0")],
    }
}

fn link(target: &str) -> EnvironmentRelationshipInstance<'_> {
    EnvironmentRelationshipInstance {
        ends: ["a", target].map(|key| EnvironmentRelationshipEnd {
            population: POPULATION,
            key,
        }),
        positions: [Some(7), Some(11)],
    }
}

fn relationship<'a>(
    instances: &'a [EnvironmentRelationshipInstance<'a>],
) -> EnvironmentRelationship<'a> {
    EnvironmentRelationship {
        relationship: RELATIONSHIP,
        complete: true,
        instances,
    }
}

pub(super) fn with_imported_model(
    model: Value,
    profiles: &str,
    declarations: &str,
    workspace_bytes: u64,
    run: impl FnOnce(
        &BarePackage<'_>,
        &fsl_model_intake::ModelPackageInput,
        &EmittedUnit<AdmittedContext>,
        &Bounds,
        &StorageBudget,
    ),
) {
    let bounds = Bounds::new(
        filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
        Cancel::new(),
    );
    let storage = StorageBudget::new(StorageClass::Workspace, workspace_bytes);
    let exec = Exec::route_root(
        &bounds,
        StorageOwner::new(storage.clone(), "test.population_material"),
    );
    let document =
        filament_canonical::to_vec(&model, filament_canonical::Limits::new(1 << 20)).unwrap();
    let packages =
        fsl_model_intake::package_input([document.as_slice()], &bounds, &storage).unwrap();
    let source = format!(
        "language \"ix:native\" edition \"1-draft\";\n\
         profile v = \"filament.model.complete/v1\";\n\
         {profiles}\n\
         model M = \"{DOMAIN}\";\n\
         {declarations}\n"
    );
    let emitted = compile_admitted(
        CompileRequest::new(
            CompileUnit {
                source: SourceIdentity::new("agent-ix", "population-material"),
                package_name: "population-material".into(),
                path: "population-material.native",
                bytes: source.as_bytes(),
            },
            &packages,
            &DependencyInput::default(),
            StageLimits::default(),
            ReplayLimits::default(),
        ),
        &exec,
    )
    .expect("the authored clause and model compile");
    let mut evidence = emitted.evidence().clone();
    evidence
        .insert_domain_package_document(DOMAIN, document.as_slice())
        .expect("the strict reader receives the exact selected model bytes");
    let admitted = match CheckedPackageV2::read(
        emitted.package().bytes(),
        CheckedPackageReadLimits::bounded(),
        &evidence,
    ) {
        CheckedPackageV2ReadResult::Admitted(package) => package,
        other => panic!("the checked V2 package admits: {other:?}"),
    };
    let identities = identity_rows(emitted.emission(), &admitted, &bounds, &storage).unwrap();
    let equality = equality_witness(emitted.emission(), &admitted, &bounds, &storage).unwrap();
    let bare = BarePackage::new(&admitted)
        .with_supply(
            BareSupply {
                identities: &identities,
                equality: Some(&equality),
            },
            &bounds,
            &storage,
        )
        .unwrap();
    run(&bare, &packages, &emitted, &bounds, &storage);
}

fn with_proof_observation(
    clause: &str,
    run: impl FnOnce(
        &BarePackage<'_>,
        ProofObservation<'_>,
        &ProofPopulationSnapshot<'_>,
        &Bounds,
        &StorageBudget,
    ),
) {
    let declarations = format!("{POPULATION_BOUND}\n{clause}");
    with_imported_model(
        model(),
        "",
        &declarations,
        1 << 26,
        |bare, packages, _, bounds, storage| {
            let selections = [DomainPackageRef {
                identity: DOMAIN.into(),
            }];
            let world = bare.world(bounds, storage).unwrap();
            let model = bare
                .prepare_protocol_model(
                    &world,
                    ModelSelections::new(&selections, &[]),
                    packages,
                    ModelNormalizationLimits::default(),
                    &bounds,
                    &storage,
                )
                .unwrap();
            let limits = ObservationLimits {
                document_bytes: 4096,
                objects_per_document: 2,
                values_per_document: 64,
                ..ObservationLimits::default()
            };
            let state = model
                .model()
                .admit_initial(
                    &initial_snapshot(None),
                    &identity(),
                    limits,
                    bounds,
                    storage,
                )
                .unwrap()
                .0;
            let native = bare
                .admit_prepared_protocol_state(
                    &model,
                    &selections[0],
                    &state,
                    identity(),
                    &bounds,
                    &storage,
                )
                .unwrap();
            let native = bare
                .proof_observation(&model, native.authority().unwrap())
                .unwrap();
            let instances = [link("b")];
            let relationships = [relationship(&instances)];
            let first = bare
                .admit_proof_snapshot(
                    native,
                    ProofSnapshotCandidate {
                        populations: &[population("1", "b")],
                        relationships: &relationships,
                    },
                    limits,
                    &bounds,
                    &storage,
                )
                .unwrap();
            let original = bare
                .proof_observation(&model, first.authority().unwrap())
                .unwrap();
            let instances = [link("c")];
            let relationships = [relationship(&instances)];
            let changed = bare
                .admit_proof_snapshot(
                    original,
                    ProofSnapshotCandidate {
                        populations: &[population("2", "c")],
                        relationships: &relationships,
                    },
                    limits,
                    &bounds,
                    &storage,
                )
                .unwrap();
            let changed = original
                .candidate_rows(changed.authority().unwrap())
                .unwrap();
            run(bare, original, &changed, bounds, storage);
        },
    );
}
