// SPDX-License-Identifier: AGPL-3.0-or-later
//! Borrow the original FSL source declarations joined to the admitted package.

use std::ops::Range;

use filament_contract_model::{CheckedNodeId, CheckedOccurrenceRole, SelectedExactIdentities};
use filament_exact::{NodeKey, PopulationId};
use fsl_proof_ir::shape::{
    DeclaredArm, DeclaredField, DomainSite, FieldInput, Nominal, Presence, ProductDeclaration,
    ReferenceDomain, SumDeclaration,
};

use super::*;

type Fields<'a> = (Vec<DeclaredField<'a>>, StorageLease);

enum SelectedType<'a> {
    Product(ProductDeclaration<'a>, Fields<'a>),
    Union(Occurrence<'a>, Range<usize>),
}

type NamedType<'a> = (&'a NodeKey, SelectedType<'a>);

/// Storage for checked record fields, tuple positions and union payloads.
pub struct SourceNominalBindings<'a> {
    identities: &'a SelectedExactIdentities,
    bounds: &'a Bounds,
    storage: &'a StorageBudget,
    declarations: Vec<NamedType<'a>>,
    payloads: Vec<Fields<'a>>,
    _leases: [StorageLease; 2],
}

impl<'a> SourceNominalBindings<'a> {
    /// Join the selected source rows to their original declaration occurrences.
    #[implements("FR-060-AC-1", "FR-060-AC-5")]
    pub fn admit(
        original: Occurrence<'a>,
        identities: &'a SelectedExactIdentities,
        bounds: &'a Bounds,
        storage: &'a StorageBudget,
    ) -> Result<Self, MaterialError<'a>> {
        bounds.poll()?;
        let (count, arms) = census(identities, bounds)?;
        let (mut declarations, declaration_lease) = funded_capacity(count, storage)?;
        let (mut payloads, payload_lease) = funded_capacity(arms, storage)?;

        for row in identities.source_record_rows() {
            let owner = declaration(original, &row.structural_node, bounds)?;
            let (mut fields, lease) = funded_capacity(row.members.len(), storage)?;
            for (position, field) in row.members.iter().enumerate() {
                bounds.poll()?;
                fields.push(DeclaredField {
                    identity: FieldInput::Named {
                        declaration: owner,
                        name: &field.admitted_name,
                        position: u32::try_from(position).map_err(|_| capacity_stop())?,
                    },
                    ty: source_field(field.value_type.as_deref()),
                    presence: match field.presence {
                        filament_exact::Presence::Required => Presence::Required,
                        filament_exact::Presence::Optional => Presence::OptionalNullable,
                    },
                });
            }
            retain(
                &mut declarations,
                (
                    &row.record_key,
                    SelectedType::Product(ProductDeclaration::Record(owner), (fields, lease)),
                ),
                owner,
            )?;
        }
        for row in identities.source_tuple_rows() {
            let owner = declaration(original, &row.structural_node, bounds)?;
            let (mut fields, lease) = funded_capacity(row.positions.len(), storage)?;
            for entry in &row.positions {
                bounds.poll()?;
                fields.push(DeclaredField {
                    identity: FieldInput::Position {
                        declaration: owner,
                        position: u32::try_from(entry.ordinal).map_err(|_| capacity_stop())?,
                    },
                    ty: source_field(entry.value_type.as_deref()),
                    presence: Presence::Required,
                });
            }
            retain(
                &mut declarations,
                (
                    &row.type_handle,
                    SelectedType::Product(ProductDeclaration::Tuple(owner), (fields, lease)),
                ),
                owner,
            )?;
        }
        for row in identities.source_union_rows() {
            let owner = declaration(original, &row.structural_node, bounds)?;
            let begin = payloads.len();
            for arm in &row.members {
                bounds.poll()?;
                let (mut fields, lease) = funded_capacity(arm.payload.len(), storage)?;
                for (position, ty) in arm.payload.iter().enumerate() {
                    bounds.poll()?;
                    fields.push(DeclaredField {
                        identity: FieldInput::Position {
                            declaration: owner,
                            position: u32::try_from(position).map_err(|_| capacity_stop())?,
                        },
                        ty,
                        presence: Presence::Required,
                    });
                }
                payloads.push((fields, lease));
            }
            retain(
                &mut declarations,
                (
                    &row.type_handle,
                    SelectedType::Union(owner, begin..payloads.len()),
                ),
                owner,
            )?;
        }
        Ok(Self {
            identities,
            bounds,
            storage,
            declarations,
            payloads,
            _leases: [declaration_lease, payload_lease],
        })
    }

    /// Index the original payload slices in their checked arm order.
    pub fn views(&self) -> Result<SourceNominalViews<'_>, Stop> {
        self.bounds.poll()?;
        let (mut arms, lease) = funded_capacity(self.payloads.len(), self.storage)?;
        for (payload, _) in &self.payloads {
            self.bounds.poll()?;
            arms.push(DeclaredArm { fields: payload });
        }
        Ok(SourceNominalViews {
            bindings: self,
            arms,
            _lease: lease,
        })
    }
}

/// The borrowed FSL arm descriptors for the source nominal declarations.
pub struct SourceNominalViews<'a> {
    bindings: &'a SourceNominalBindings<'a>,
    arms: Vec<DeclaredArm<'a>>,
    _lease: StorageLease,
}

impl SourceNominalViews<'_> {
    /// Supply the exact selected identities and their source declaration loans.
    pub fn declarations(&self) -> SourceNominals<'_> {
        SourceNominals {
            bindings: self.bindings,
            arms: &self.arms,
        }
    }
}

/// The source-side declaration loan for a checked proof member.
pub struct SourceNominals<'a> {
    bindings: &'a SourceNominalBindings<'a>,
    arms: &'a [DeclaredArm<'a>],
}

impl<'a> Declarations<'a> for SourceNominals<'a> {
    fn exact_identities(&self) -> &SelectedExactIdentities {
        self.bindings.identities
    }

    fn nominal(&self, key: &NodeKey) -> Option<Nominal<'a>> {
        let rows = &self.bindings.declarations;
        let position = rows
            .binary_search_by(|(candidate, _)| (*candidate).cmp(key))
            .ok()?;
        Some(match &rows[position].1 {
            SelectedType::Product(declaration, (fields, _)) => {
                Nominal::Product(*declaration, fields)
            }
            SelectedType::Union(declaration, arms) => Nominal::Sum(
                SumDeclaration::Union(*declaration),
                &self.arms[arms.clone()],
            ),
        })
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
    ) -> Result<Option<(&'a ValueType, &'a PopulationId)>, ProofRefusal<'a>> {
        Ok(None)
    }
}

fn census(identities: &SelectedExactIdentities, bounds: &Bounds) -> Result<(usize, usize), Stop> {
    let (mut declarations, mut arms) = (0usize, 0usize);
    let rows = identities
        .source_record_rows()
        .map(|_| 0)
        .chain(identities.source_tuple_rows().map(|_| 0))
        .chain(identities.source_union_rows().map(|row| row.members.len()));
    for count in rows {
        bounds.poll()?;
        declarations = declarations.checked_add(1).ok_or_else(capacity_stop)?;
        arms = arms.checked_add(count).ok_or_else(capacity_stop)?;
    }
    Ok((declarations, arms))
}

fn declaration<'a>(
    original: Occurrence<'a>,
    structural: &CheckedNodeId,
    bounds: &Bounds,
) -> Result<Occurrence<'a>, MaterialError<'a>> {
    let package = original.package();
    let missing = || Diagnostic::at(DiagnosticCode::MissingMember, original);
    for (node, key) in package
        .resolved_graph()
        .nodes
        .iter()
        .zip(package.structural_keys())
    {
        bounds.poll()?;
        if key.as_ref() != structural {
            continue;
        }
        for occurrence in &node.occurrences {
            bounds.poll()?;
            if occurrence.role == CheckedOccurrenceRole::Declaration {
                return Occurrence::from_checked(package, &node.node_id, occurrence)
                    .ok_or_else(|| missing().into());
            }
        }
        break;
    }
    Err(missing().into())
}

fn source_field(exact: Option<&ValueType>) -> &ValueType {
    // An absent data type is an original declaration-only Clock row. FSL
    // still checks whether the row can be used at the selected proof site.
    static CLOCK_REFERENCE: ValueType = ValueType::ClockReference;
    exact.unwrap_or(&CLOCK_REFERENCE)
}

fn retain<'a>(
    rows: &mut Vec<NamedType<'a>>,
    row: NamedType<'a>,
    owner: Occurrence<'a>,
) -> Result<(), MaterialError<'a>> {
    match rows.binary_search_by(|(key, _)| (*key).cmp(row.0)) {
        Ok(_) => Err(Diagnostic::at(DiagnosticCode::InvalidProgram, owner).into()),
        Err(position) => {
            rows.insert(position, row);
            Ok(())
        }
    }
}
