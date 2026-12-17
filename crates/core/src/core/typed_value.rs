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
    /// A user-owned signed integer interpreted as a Decimal under this exact view.
    Decimal {
        /// Inclusive coefficient minimum.
        minimum: i128,
        /// Inclusive coefficient maximum.
        maximum: i128,
        /// Decimal scale from the owner-issued view.
        scale: u32,
        /// Rounding mode from the owner-issued Decimal view.
        rounding: DecimalRoundingMode,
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
    /// A signed `i64` coefficient with an authenticated Decimal scale and rounding mode.
    Decimal {
        /// Inclusive coefficient minimum after confirming it fits `i64`.
        minimum: i64,
        /// Inclusive coefficient maximum after confirming it fits `i64`.
        maximum: i64,
        /// Exact scale from the owner-issued view and checked member type.
        scale: u32,
        /// Exact rounding mode from the owner-issued Decimal view.
        rounding: DecimalRoundingMode,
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
    /// Coefficient bounds and Decimal interpretation authenticated at this slot.
    Decimal {
        /// Inclusive coefficient minimum.
        minimum: i64,
        /// Inclusive coefficient maximum.
        maximum: i64,
        /// Decimal scale.
        scale: u32,
        /// Decimal rounding mode.
        rounding: DecimalRoundingMode,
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
    /// The Decimal view could not be admitted against a fixed-scale integer carrier.
    Decimal(DecimalValueViewRefusal),
}

/// Why a Decimal view does not describe the checked fixed-scale signed-integer member.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum DecimalValueViewRefusal {
    /// The checked range varies the scale.
    ScaleNotFixed {
        /// Checked minimum scale.
        minimum: i128,
        /// Checked maximum scale.
        maximum: i128,
    },
    /// The owner view scale differs from the checked member scale.
    ScaleMismatch {
        /// Scale in the owner view.
        view: u32,
        /// Scale in the checked member type.
        checked: i128,
    },
    /// The coefficient range does not match the checked member's range.
    CoefficientRangeMismatch {
        /// Owner view minimum.
        view_minimum: i128,
        /// Owner view maximum.
        view_maximum: i128,
        /// Checked member minimum.
        checked_minimum: i128,
        /// Checked member maximum.
        checked_maximum: i128,
    },
    /// The declared coefficient range cannot be drawn in the signed `i64` user carrier.
    CoefficientRangeNotI64 {
        /// Inclusive checked minimum.
        minimum: i128,
        /// Inclusive checked maximum.
        maximum: i128,
    },
    /// The owner view rounding mode differs from the complete checked Decimal type.
    RoundingModeMismatch {
        /// Rounding mode in the owner view.
        view: DecimalRoundingMode,
        /// Rounding mode in the checked Decimal type.
        checked: DecimalRoundingMode,
    },
}

/// Rounding modes accepted by the owner Decimal view and retained in typed-value identity.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DecimalRoundingMode {
    /// Refuse any discarded nonzero digit.
    Exact,
    /// Round toward zero.
    TowardZero,
    /// Round toward positive infinity.
    TowardPositive,
    /// Round toward negative infinity.
    TowardNegative,
    /// Nearest; ties choose the even coefficient.
    NearestEven,
    /// Nearest; ties choose the greater absolute coefficient.
    NearestAway,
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
                    TypedValueKind::Boolean
                    | TypedValueKind::Integer { .. }
                    | TypedValueKind::Decimal { .. } => 1,
                }
        })
        .sum()
}

/// Check all views against the package and occurrence before selecting any slot.
#[implements("FR-015-AC-181")]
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
#[implements("FR-015-AC-181")]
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
        (
            TypedValueKind::Decimal {
                minimum,
                maximum,
                scale,
                rounding,
            },
            CheckedMemberType::DecimalRange {
                coefficient_min,
                coefficient_max,
                scale_min,
                scale_max,
            },
        ) => admit_decimal_view(
            *minimum,
            *maximum,
            *scale,
            *rounding,
            *coefficient_min,
            *coefficient_max,
            *scale_min,
            *scale_max,
        )?,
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

fn admit_decimal_view(
    view_minimum: i128,
    view_maximum: i128,
    view_scale: u32,
    rounding: DecimalRoundingMode,
    coefficient_min: i128,
    coefficient_max: i128,
    scale_min: i128,
    scale_max: i128,
) -> Result<AdmittedTypedValueKind, TypedValueViewRefusal> {
    if scale_min != scale_max {
        return Err(TypedValueViewRefusal::Decimal(
            DecimalValueViewRefusal::ScaleNotFixed {
                minimum: scale_min,
                maximum: scale_max,
            },
        ));
    }
    if scale_min != i128::from(view_scale) {
        return Err(TypedValueViewRefusal::Decimal(
            DecimalValueViewRefusal::ScaleMismatch {
                view: view_scale,
                checked: scale_min,
            },
        ));
    }
    if (view_minimum, view_maximum) != (coefficient_min, coefficient_max) {
        return Err(TypedValueViewRefusal::Decimal(
            DecimalValueViewRefusal::CoefficientRangeMismatch {
                view_minimum,
                view_maximum,
                checked_minimum: coefficient_min,
                checked_maximum: coefficient_max,
            },
        ));
    }
    let (Ok(minimum), Ok(maximum)) = (
        i64::try_from(coefficient_min),
        i64::try_from(coefficient_max),
    ) else {
        return Err(TypedValueViewRefusal::Decimal(
            DecimalValueViewRefusal::CoefficientRangeNotI64 {
                minimum: coefficient_min,
                maximum: coefficient_max,
            },
        ));
    };
    Ok(AdmittedTypedValueKind::Decimal {
        minimum,
        maximum,
        scale: view_scale,
        rounding,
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
                AdmittedTypedValueKind::Decimal {
                    minimum,
                    maximum,
                    scale,
                    rounding,
                } => TypedValueKindIdentity::Decimal {
                    minimum: *minimum,
                    maximum: *maximum,
                    scale: *scale,
                    rounding: *rounding,
                },
                AdmittedTypedValueKind::Enum(domain) => {
                    TypedValueKindIdentity::Enum(domain.identity())
                }
            },
        }
    }
}

#[cfg(test)]
mod decimal_tests {
    use super::*;
    use ix_trace_rs::trace;

    #[trace("FR-015-AC-181", "FR-051-AC-3", "TC-065")]
    #[test]
    fn decimal_view_admits_exact_fixed_scale_and_user_coefficient_range() {
        assert_eq!(
            admit_decimal_view(
                -100_000_000_000_000,
                100_000_000_000_000,
                2,
                DecimalRoundingMode::NearestEven,
                -100_000_000_000_000,
                100_000_000_000_000,
                2,
                2,
            ),
            Ok(AdmittedTypedValueKind::Decimal {
                minimum: -100_000_000_000_000,
                maximum: 100_000_000_000_000,
                scale: 2,
                rounding: DecimalRoundingMode::NearestEven,
            })
        );
    }

    #[trace("FR-015-AC-181", "TC-065")]
    #[test]
    fn decimal_view_refuses_scale_and_coefficient_range_mismatches() {
        assert_eq!(
            admit_decimal_view(-100, 100, 2, DecimalRoundingMode::Exact, -100, 100, 0, 2,),
            Err(TypedValueViewRefusal::Decimal(
                DecimalValueViewRefusal::ScaleNotFixed {
                    minimum: 0,
                    maximum: 2,
                }
            ))
        );
        assert_eq!(
            admit_decimal_view(-100, 100, 1, DecimalRoundingMode::Exact, -100, 100, 2, 2,),
            Err(TypedValueViewRefusal::Decimal(
                DecimalValueViewRefusal::ScaleMismatch {
                    view: 1,
                    checked: 2,
                }
            ))
        );
        assert_eq!(
            admit_decimal_view(-99, 100, 2, DecimalRoundingMode::Exact, -100, 100, 2, 2,),
            Err(TypedValueViewRefusal::Decimal(
                DecimalValueViewRefusal::CoefficientRangeMismatch {
                    view_minimum: -99,
                    view_maximum: 100,
                    checked_minimum: -100,
                    checked_maximum: 100,
                }
            ))
        );
    }

    #[trace("FR-051-AC-5", "TC-065")]
    #[test]
    fn decimal_view_refuses_coefficients_outside_the_i64_carrier() {
        assert_eq!(
            admit_decimal_view(
                -100_000_000_000_000_000_000,
                100,
                2,
                DecimalRoundingMode::Exact,
                -100_000_000_000_000_000_000,
                100,
                2,
                2,
            ),
            Err(TypedValueViewRefusal::Decimal(
                DecimalValueViewRefusal::CoefficientRangeNotI64 {
                    minimum: -100_000_000_000_000_000_000,
                    maximum: 100,
                }
            ))
        );
    }

    #[trace("FR-015-AC-181")]
    #[test]
    fn decimal_identity_retains_rounding_mode() {
        let identity = TypedValueKindIdentity::Decimal {
            minimum: -100,
            maximum: 100,
            scale: 2,
            rounding: DecimalRoundingMode::NearestAway,
        };
        assert_eq!(
            serde_json::to_value(identity).unwrap(),
            serde_json::json!({
                "kind": "decimal",
                "minimum": -100,
                "maximum": 100,
                "scale": 2,
                "rounding": "nearest-away",
            })
        );
    }
}
