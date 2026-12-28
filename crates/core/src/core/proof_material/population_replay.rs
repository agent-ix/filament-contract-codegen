// SPDX-License-Identifier: AGPL-3.0-or-later
//! Re-admit physical population evidence through the original FSL model owner.

use filament_exact::{Bounds, Stop, StopRecord, StorageBudget, StorageLease, Value};
use fsl_package_read::evaluation_view::AdmittedProtocolObservation;
use fsl_package_read::{
    BarePackage, EnvironmentRelationship, EnvironmentRelationshipEnd,
    EnvironmentRelationshipInstance, NativeFieldReference, NativeSnapshotCandidate,
    NativeSnapshotField, NativeSnapshotObject, NativeSnapshotPopulation, ProofFieldLookupFailure,
    ProofPopulationField, ProofPopulationScope, ProofSnapshotAdmission,
};
use ix_trace_rs::implements;

use super::decode::{decode_population, ReifiedObject, ReifiedPopulation};
use super::population::ReifiedRelationship;
use super::{
    capacity_stop, funded_capacity, Diagnostic, DiagnosticCode, KaniMaterial, MaterialError,
    MemberSource, Program, SiteId,
};
use crate::core::physical_layout::Word;

/// A physical observation of one original population site, in manifest order.
pub struct PopulationSiteWords<'a> {
    /// The original population occurrence in this prepared program.
    pub site: SiteId,
    /// The complete physical vector for that occurrence.
    pub words: &'a [Word],
}

/// A replay failure that preserves the original model owner's typed errors.
#[derive(Debug)]
pub enum PopulationReplayError<'a> {
    /// An original site, physical domain or transport refused the observation.
    Material(MaterialError<'a>),
    /// The original checked model could not lend the selected attribute declaration.
    Field(ProofFieldLookupFailure),
    /// The proof's evaluation or storage owner stopped model admission.
    Intake(StopRecord),
}

impl<'a> From<MaterialError<'a>> for PopulationReplayError<'a> {
    fn from(error: MaterialError<'a>) -> Self {
        Self::Material(error)
    }
}

impl From<Stop> for PopulationReplayError<'_> {
    fn from(stop: Stop) -> Self {
        Self::Material(stop.into())
    }
}

impl<'program, 'a, Job, Snapshot, Abi> KaniMaterial<'program, 'a, Job, Snapshot, Abi>
where
    Job: MemberSource<'a, Snapshot, Abi>,
{
    /// Re-admit every population draw in manifest order and check its exact round trip.
    #[implements("FR-060-AC-6")]
    pub fn replay_population(
        &self,
        program: &Program<'a>,
        bare: &BarePackage<'_>,
        placements: &[PopulationSiteWords<'_>],
    ) -> Result<
        ProofSnapshotAdmission<AdmittedProtocolObservation<'static>>,
        PopulationReplayError<'a>,
    > {
        self.bounds.poll()?;
        let foreign = || {
            MaterialError::from(Diagnostic::at(
                DiagnosticCode::ForeignOwner,
                program.original(),
            ))
        };
        let scope = self
            .population
            .filter(|scope| program.id() == self.program.id() && scope.owns_program(program))
            .ok_or_else(foreign)?;
        let missing = || {
            MaterialError::from(Diagnostic::at(
                DiagnosticCode::MissingMember,
                program.original(),
            ))
        };
        let (bounds, storage) = scope.execution();
        let (mut populations, _lease) = funded_capacity(placements.len(), storage)?;
        let mut remaining = placements.iter();
        for (representation, layout) in self.manifest() {
            bounds.poll()?;
            if layout.draw.is_none() || !layout.physical.contains_population() {
                continue;
            }
            let placement = remaining.next().ok_or_else(missing)?;
            let site = representation.site();
            if placement.site != site {
                return Err(MaterialError::NoncanonicalSite(placement.site).into());
            }
            populations.push(decode_population(
                program,
                &layout.physical,
                site,
                placement.words,
                scope,
                (bounds, storage),
            )?);
        }
        if let Some(extra) = remaining.next() {
            return Err(MaterialError::NoncanonicalSite(extra.site).into());
        }
        if populations.is_empty() {
            return Err(missing().into());
        }
        let outcome = readmit(program, bare, scope, &populations)?;
        if let ProofSnapshotAdmission::Admitted(candidate) = &outcome {
            let snapshot = scope
                .observation()
                .candidate_rows(candidate)
                .ok_or_else(foreign)?;
            for (placement, population) in placements.iter().zip(populations) {
                bounds.poll()?;
                let value = Value::Population(population.identity.clone());
                let (mut packed, _lease) = funded_capacity(placement.words.len(), storage)?;
                packed.resize(placement.words.len(), Word::I64(0));
                self.observe_snapshot(program, placement.site, &value, &snapshot, &mut packed)?;
                for (accepted, supplied) in packed.iter().zip(placement.words) {
                    bounds.poll()?;
                    if accepted != supplied {
                        return Err(MaterialError::NoncanonicalSite(placement.site).into());
                    }
                }
            }
        }
        Ok(outcome)
    }
}

fn readmit<'a>(
    program: &Program<'a>,
    bare: &BarePackage<'_>,
    scope: ProofPopulationScope<'a>,
    populations: &[ReifiedPopulation<'a>],
) -> Result<ProofSnapshotAdmission<AdmittedProtocolObservation<'static>>, PopulationReplayError<'a>>
{
    let (bounds, storage) = scope.execution();
    let (objects, _object_owners) = distinct_objects(populations, bounds, storage)?;
    let (mut field_keys, _field_keys_lease) = funded_capacity(objects.len(), storage)?;
    for (population, object) in &objects {
        let (mut keys, lease) = funded_capacity(object.fields.len(), storage)?;
        for field in &object.fields {
            bounds.poll()?;
            let lookup = scope
                .field_declaration(
                    program,
                    population.shape,
                    object.reference.object_type(),
                    field.field,
                )
                .map_err(PopulationReplayError::Field)?;
            keys.push(lookup.ok_or(MaterialError::NoncanonicalSite(population.site))?);
        }
        field_keys.push((keys, lease));
    }
    let (field_rows, _field_rows_lease) = native_fields(&objects, &field_keys, bounds, storage)?;
    let (mut native_objects, _native_objects_lease) = funded_capacity(objects.len(), storage)?;
    for ((_, object), (fields, _)) in objects.iter().zip(&field_rows) {
        bounds.poll()?;
        native_objects.push(NativeSnapshotObject {
            reference: &object.reference,
            attributes: fields,
        });
    }

    let (holders, _holder_lease) = distinct_holders(populations, bounds, storage)?;
    let (references, _reference_lease) =
        native_references(&holders, &objects, &field_keys, bounds, storage)?;
    let (mut membership, _membership_lease) = funded_capacity(holders.len(), storage)?;
    for population in &holders {
        bounds.poll()?;
        let (mut members, lease) = funded_capacity(population.objects.len(), storage)?;
        for object in &population.objects {
            bounds.poll()?;
            members.push(&object.reference);
        }
        membership.push((members, lease));
    }
    let (mut native_populations, _native_populations_lease) =
        funded_capacity(holders.len(), storage)?;
    for (population, (members, _)) in holders.iter().zip(&membership) {
        bounds.poll()?;
        native_populations.push(NativeSnapshotPopulation {
            population: population.identity,
            complete: population.complete,
            members,
        });
    }

    let (relationships, _relationship_owners) =
        distinct_relationships(populations, bounds, storage)?;
    let (mut instance_rows, _instance_rows_lease) = funded_capacity(relationships.len(), storage)?;
    for relationship in &relationships {
        let source = relationship.links.rows();
        let (mut rows, lease) = funded_capacity(source.len(), storage)?;
        for [source, target] in source {
            bounds.poll()?;
            rows.push(EnvironmentRelationshipInstance {
                ends: [source, target]
                    .map(|(population, key, _)| EnvironmentRelationshipEnd { population, key }),
                positions: [source.2, target.2],
            });
        }
        instance_rows.push((rows, lease));
    }
    let (mut native_relationships, _native_relationships_lease) =
        funded_capacity(relationships.len(), storage)?;
    for (relationship, (instances, _)) in relationships.iter().zip(&instance_rows) {
        bounds.poll()?;
        native_relationships.push(EnvironmentRelationship {
            relationship: relationship.declaration.node,
            complete: relationship.complete,
            instances,
        });
    }
    bare.admit_native_proof_snapshot_with_references(
        scope,
        program,
        NativeSnapshotCandidate {
            objects: &native_objects,
            populations: &native_populations,
            relationships: &native_relationships,
        },
        &references,
    )
    .map_err(PopulationReplayError::Intake)
}

type OriginalObject<'rows, 'a> = (&'rows ReifiedPopulation<'a>, &'rows ReifiedObject<'a>);
type LeasedRows<T> = (Vec<T>, StorageLease);

fn distinct_holders<'rows, 'a>(
    populations: &'rows [ReifiedPopulation<'a>],
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<LeasedRows<&'rows ReifiedPopulation<'a>>, MaterialError<'a>> {
    let (mut rows, lease) = funded_capacity::<&ReifiedPopulation<'a>>(populations.len(), storage)?;
    for population in populations {
        bounds.poll()?;
        match rows.binary_search_by(|previous| previous.identity.cmp(population.identity)) {
            Ok(index) => check_holder_aliases(rows[index], population, bounds)?,
            Err(index) => rows.insert(index, population),
        }
    }
    Ok((rows, lease))
}

fn check_holder_aliases<'a>(
    first: &ReifiedPopulation<'a>,
    second: &ReifiedPopulation<'a>,
    bounds: &Bounds,
) -> Result<(), MaterialError<'a>> {
    let invalid = || MaterialError::NoncanonicalSite(second.site);
    if first.objects.len() != second.objects.len() {
        return Err(invalid());
    }
    for (left, right) in first.objects.iter().zip(&second.objects) {
        bounds.poll()?;
        if left.reference != right.reference || left.fields.len() != right.fields.len() {
            return Err(invalid());
        }
        for (left, right) in left.fields.iter().zip(&right.fields) {
            bounds.poll()?;
            if left.references.len() != right.references.len() {
                return Err(invalid());
            }
            for (left, right) in left.references.iter().zip(&right.references) {
                bounds.poll()?;
                if !left.agrees(right) {
                    return Err(invalid());
                }
            }
        }
    }
    Ok(())
}

fn native_references<'rows, 'a>(
    holders: &[&'rows ReifiedPopulation<'a>],
    objects: &[OriginalObject<'rows, 'a>],
    field_keys: &'rows [LeasedRows<ProofPopulationField>],
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<LeasedRows<NativeFieldReference<'rows>>, MaterialError<'a>> {
    let mut count = 0usize;
    for holder in holders {
        for object in &holder.objects {
            for attribute in &object.fields {
                bounds.poll()?;
                count = count
                    .checked_add(attribute.references.len())
                    .ok_or_else(capacity_stop)?;
            }
        }
    }
    let (mut references, lease) = funded_capacity(count, storage)?;
    for holder in holders {
        for object in &holder.objects {
            bounds.poll()?;
            let row = objects
                .binary_search_by(|(_, selected)| selected.reference.cmp(&object.reference))
                .map_err(|_| MaterialError::NoncanonicalSite(holder.site))?;
            let (fields, _) = &field_keys[row];
            if fields.len() != object.fields.len() {
                return Err(MaterialError::NoncanonicalSite(holder.site));
            }
            for (field, attribute) in fields.iter().zip(&object.fields) {
                for origin in &attribute.references {
                    bounds.poll()?;
                    references.push(NativeFieldReference {
                        holder_population: holder.identity,
                        owner: &object.reference,
                        field: field.declaration(),
                        path: &origin.path,
                        map_key: origin.map_key,
                        population: origin.population,
                    });
                }
            }
        }
    }
    Ok((references, lease))
}

fn distinct_objects<'rows, 'a>(
    populations: &'rows [ReifiedPopulation<'a>],
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<LeasedRows<OriginalObject<'rows, 'a>>, Stop> {
    let count = populations.iter().try_fold(0usize, |count, population| {
        bounds.poll()?;
        count
            .checked_add(population.objects.len())
            .ok_or_else(capacity_stop)
    })?;
    let (mut rows, lease) = funded_capacity::<OriginalObject<'rows, 'a>>(count, storage)?;
    for population in populations {
        for object in &population.objects {
            bounds.poll()?;
            if let Err(position) =
                rows.binary_search_by(|(_, previous)| previous.reference.cmp(&object.reference))
            {
                rows.insert(position, (population, object));
            }
        }
    }
    Ok((rows, lease))
}

fn native_fields<'rows>(
    objects: &[OriginalObject<'rows, '_>],
    field_keys: &'rows [LeasedRows<ProofPopulationField>],
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<LeasedRows<LeasedRows<NativeSnapshotField<'rows>>>, Stop> {
    let (mut field_rows, lease) = funded_capacity(objects.len(), storage)?;
    for ((_, object), (keys, _)) in objects.iter().zip(field_keys) {
        let (mut fields, field_lease) = funded_capacity(object.fields.len(), storage)?;
        for (attribute, field) in object.fields.iter().zip(keys) {
            bounds.poll()?;
            fields.push(NativeSnapshotField {
                declaration: field.declaration(),
                value: &attribute.value,
            });
        }
        field_rows.push((fields, field_lease));
    }
    Ok((field_rows, lease))
}

fn distinct_relationships<'rows, 'a>(
    populations: &'rows [ReifiedPopulation<'a>],
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<LeasedRows<&'rows ReifiedRelationship<'a>>, Stop> {
    let count = populations.iter().try_fold(0usize, |count, population| {
        bounds.poll()?;
        count
            .checked_add(population.relationships.len())
            .ok_or_else(capacity_stop)
    })?;
    let key = |relationship: &ReifiedRelationship<'a>| {
        (
            relationship.declaration.package,
            relationship.declaration.node,
        )
    };
    let (mut rows, lease) = funded_capacity::<&ReifiedRelationship<'a>>(count, storage)?;
    for population in populations {
        for relationship in &population.relationships {
            bounds.poll()?;
            if let Err(position) =
                rows.binary_search_by_key(&key(relationship), |previous| key(previous))
            {
                rows.insert(position, relationship);
            }
        }
    }
    Ok((rows, lease))
}
