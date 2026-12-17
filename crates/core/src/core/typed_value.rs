//! Admission of owner-exported typed values at exact rule ABI slots.

use filament_contract_model::{
    CheckedMemberType, CheckedNodeId, CheckedPackageV2, ContractSourceV1,
};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};

mod enumeration;
use super::requirement::RequirementOccurrence;
pub use enumeration::{
    EnumDomain, EnumDomainIdentity, EnumMemberValueIdentity, EnumValueView, EnumValueViewRefusal,
    EnumVariantMapping,
};

/// The semantic position whose typed value view is being admitted.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum TypedValueSlot {
    /// A directly selected callable parameter.
    Parameter {
        /// The exact operation declaration containing the parameter.
        operation: CheckedNodeId,
        /// Zero-based position in the admitted operation signature.
        position: u32,
        /// The authored model parameter name.
        name: String,
    },
    /// A directly selected object or record field.
    Field {
        /// The exact selected object or record declaration.
        declaration: CheckedNodeId,
        /// The authored model field name.
        name: String,
    },
    /// A callable's produced result.
    Result {
        /// The exact operation declaration producing the result.
        operation: CheckedNodeId,
    },
    /// A direct invariant state field at one side of an existing transition.
    InvariantField {
        /// The exact operation anchor whose existing transition is being preserved.
        operation: CheckedNodeId,
        /// The exact object or record declaration containing the field.
        declaration: CheckedNodeId,
        /// The pre-state or post-state side.
        side: InvariantSide,
        /// The authored model field name.
        name: String,
    },
}

/// Which already-supported side of an invariant transition owns a direct field.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InvariantSide {
    /// The state before the operation.
    Pre,
    /// The state after the operation.
    Post,
}

/// Exact authority for one typed value view supplied by an admitted route.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedValueSelection {
    /// Complete original checked package and source selection.
    pub package: ContractSourceV1,
    /// Exact selected rule occurrence within that package.
    pub occurrence: RequirementOccurrence,
    /// Logical member position, not a draw or rendered identifier.
    pub slot: TypedValueSlot,
}

/// An owner-exported typed view and the exact rule slot that owns it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TypedValueView {
    /// The owner-issued package, occurrence and semantic slot.
    pub selection: TypedValueSelection,
    /// The owner-issued view for that slot.
    pub kind: TypedValueKind,
}

/// The closed set of typed value views admitted by Codegen.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TypedValueKind {
    /// A native Boolean.
    Boolean,
    /// A native bounded integer with inclusive model bounds.
    Integer {
        /// Inclusive minimum.
        minimum: i128,
        /// Inclusive maximum.
        maximum: i128,
    },
    /// A model enum and its exact Rust unit variant correspondence.
    Enum(EnumValueView),
}

/// One admitted typed value tied to its checked rule slot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdmittedTypedValue {
    selection: TypedValueSelection,
    kind: AdmittedTypedValueKind,
}

/// Kind-specific facts after authenticating a typed value view.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AdmittedTypedValueKind {
    /// A native Boolean.
    Boolean,
    /// A native bounded integer with inclusive model bounds.
    Integer {
        /// Inclusive minimum.
        minimum: i128,
        /// Inclusive maximum.
        maximum: i128,
    },
    /// The selected enum declaration and admitted mapping.
    Enum(Box<EnumDomain>),
}

/// Exact package, occurrence, slot and typed facts retained in proof identity.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedValueIdentity {
    /// Exact slot selection of this value.
    pub selection: TypedValueSelectionIdentity,
    /// The value facts admitted at this slot.
    pub kind: TypedValueKindIdentity,
}

/// Kind-specific evidence retained for proof playback.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum TypedValueKindIdentity {
    /// A native Boolean.
    Boolean,
    /// A native bounded integer with inclusive model bounds.
    Integer {
        /// Inclusive minimum.
        minimum: i128,
        /// Inclusive maximum.
        maximum: i128,
    },
    /// The exact enum shape and member correspondence.
    Enum(EnumDomainIdentity),
}

/// Serializable exact occurrence summary used by proof and replay identities.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedValueSelectionIdentity {
    /// The complete source package and lock.
    pub package: ContractSourceV1,
    /// The selected source occurrence node.
    pub occurrence_node: CheckedNodeId,
    /// The selected occurrence role.
    pub occurrence_role: String,
    /// The selected occurrence ordinal.
    pub occurrence_ordinal: u64,
    /// The logical value position.
    pub slot: TypedValueSlot,
}

/// Why a typed owner view could not be joined to the selected rule slot.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "detail")]
pub enum TypedValueViewRefusal {
    /// The view belongs to a different package or occurrence.
    SelectionMismatch,
    /// The logical slot is not selected by the rule.
    SlotMismatch,
    /// Multiple views claim the same logical slot.
    DuplicateSlot,
    /// The selected slot requires a view and the owner has supplied none.
    MissingView,
    /// The view kind or bounds differ from the checked slot's type.
    KindMismatch,
    /// The selected route cannot lower the admitted kind.
    KindNotLowered,
    /// The enum view could not be admitted.
    Enum(EnumValueViewRefusal),
}

/// Chargeable work for authenticating views before using them to plan an ABI.
pub fn selected_views_work(views: &[TypedValueView]) -> u128 {
    views
        .iter()
        .enumerate()
        .map(|(index, view)| {
            let selected = &view.selection;
            let lock = &selected.package.lock;
            1 + index as u128
                + selected.occurrence.node_id.path.len() as u128
                + selected.package.name.len() as u128
                + lock.sources.len() as u128
                + lock.profile_selections.len() as u128
                + lock.definition_selections.len() as u128
                + lock.required_features.len() as u128
                + lock.dependency_selections.len() as u128
                + match &view.kind {
                    TypedValueKind::Enum(view) => view.admission_work(),
                    TypedValueKind::Boolean | TypedValueKind::Integer { .. } => 1,
                }
        })
        .sum()
}

/// Check all views against the package and occurrence before selecting any slot.
#[implements("FR-015-AC-181", "FR-015-AC-189")]
pub fn validate_selected_views(
    views: &[TypedValueView],
    package: &CheckedPackageV2,
    occurrence: &RequirementOccurrence,
) -> Result<(), TypedValueViewRefusal> {
    for (index, view) in views.iter().enumerate() {
        view.selection.validate_owner(package, occurrence)?;
        if views[..index]
            .iter()
            .any(|previous| previous.selection.slot == view.selection.slot)
        {
            return Err(TypedValueViewRefusal::DuplicateSlot);
        }
    }
    Ok(())
}

/// Join one required view to a slot and its independently selected checked domain.
#[implements("FR-015-AC-181", "FR-015-AC-189")]
pub fn admit_typed_value(
    views: &[TypedValueView],
    package: &CheckedPackageV2,
    occurrence: &RequirementOccurrence,
    slot: &TypedValueSlot,
    member: &CheckedMemberType,
) -> Result<AdmittedTypedValue, TypedValueViewRefusal> {
    let mut matches = views.iter().filter(|view| &view.selection.slot == slot);
    let view = matches.next().ok_or(TypedValueViewRefusal::MissingView)?;
    if matches.next().is_some() {
        return Err(TypedValueViewRefusal::DuplicateSlot);
    }
    view.selection.validate_owner(package, occurrence)?;
    if !slot_nodes_are_selected(slot, package) {
        return Err(TypedValueViewRefusal::SlotMismatch);
    }
    let kind = match (&view.kind, member) {
        (TypedValueKind::Boolean, CheckedMemberType::Boolean) => AdmittedTypedValueKind::Boolean,
        (
            TypedValueKind::Integer { minimum, maximum },
            CheckedMemberType::IntRange { lower, upper },
        ) if (minimum, maximum) == (lower, upper) => AdmittedTypedValueKind::Integer {
            minimum: *minimum,
            maximum: *maximum,
        },
        (TypedValueKind::Enum(view), CheckedMemberType::Variant(declaration))
            if &view.declaration == declaration =>
        {
            AdmittedTypedValueKind::Enum(Box::new(
                view.admit(package).map_err(TypedValueViewRefusal::Enum)?,
            ))
        }
        _ => return Err(TypedValueViewRefusal::KindMismatch),
    };
    Ok(AdmittedTypedValue {
        selection: view.selection.clone(),
        kind,
    })
}

impl TypedValueSelection {
    fn validate_owner(
        &self,
        package: &CheckedPackageV2,
        occurrence: &RequirementOccurrence,
    ) -> Result<(), TypedValueViewRefusal> {
        if self.package.name.as_ref() != package.name()
            || &self.package.lock != package.lock()
            || &self.occurrence != occurrence
        {
            return Err(TypedValueViewRefusal::SelectionMismatch);
        }
        Ok(())
    }
}

fn slot_nodes_are_selected(slot: &TypedValueSlot, package: &CheckedPackageV2) -> bool {
    match slot {
        TypedValueSlot::Parameter { operation, .. } | TypedValueSlot::Result { operation } => {
            package.structural_key(operation).is_some()
        }
        TypedValueSlot::Field { declaration, .. } => package.structural_key(declaration).is_some(),
        TypedValueSlot::InvariantField {
            operation,
            declaration,
            ..
        } => {
            package.structural_key(operation).is_some()
                && package.structural_key(declaration).is_some()
        }
    }
}

impl AdmittedTypedValue {
    /// The semantic slot admitted for this value.
    pub fn slot(&self) -> &TypedValueSlot {
        &self.selection.slot
    }

    /// Return the admitted kind for lowering.
    pub fn kind(&self) -> &AdmittedTypedValueKind {
        &self.kind
    }

    /// Retain the exact slot and admitted value facts in proof and replay evidence.
    pub fn identity(&self) -> TypedValueIdentity {
        TypedValueIdentity {
            selection: TypedValueSelectionIdentity {
                package: self.selection.package.clone(),
                occurrence_node: self.selection.occurrence.node_id.clone(),
                occurrence_role: self.selection.occurrence.role.as_wire().to_owned(),
                occurrence_ordinal: self.selection.occurrence.ordinal,
                slot: self.selection.slot.clone(),
            },
            kind: match &self.kind {
                AdmittedTypedValueKind::Boolean => TypedValueKindIdentity::Boolean,
                AdmittedTypedValueKind::Integer { minimum, maximum } => {
                    TypedValueKindIdentity::Integer {
                        minimum: *minimum,
                        maximum: *maximum,
                    }
                }
                AdmittedTypedValueKind::Enum(domain) => {
                    TypedValueKindIdentity::Enum(domain.identity())
                }
            },
        }
    }
}
