//! Attach the actual Rust ABI to a lowered collection postcondition.

use filament_codegen_rule_function::{IntegerRange, RangeFacts, ResolveCode};
use filament_contract_model::{
    CheckedNativeTraversalBudget, CheckedPackageV2, CheckedTerm, LiteralKind,
};
use filament_exact::{Bounds, StorageBudget};
use ix_trace_rs::implements;

use super::{
    CollectionElementIdentity, LoweredCollectionClaim, SymbolicBounds, UnsupportedObligation,
};
use crate::{
    core::ir::checked_term::{bound_members, literal, reference},
    kani::{
        generate::{
            rule_function::{
                check_declaring_object, check_receiver_object, crate_path, fits_width, link_error,
                RuleFunctionLink,
            },
            spec::{CollectionMethod, CollectionRustType},
        },
        identity::V2ClauseObligationClaim,
    },
};

fn refuse(code: ResolveCode, name: &str) -> UnsupportedObligation {
    UnsupportedObligation::RuleFunction {
        source: link_error(code, name),
    }
}

pub(in crate::kani::generate) enum CollectionLinkError {
    Stopped(filament_exact::Stop),
    Refused(UnsupportedObligation),
}

impl From<UnsupportedObligation> for CollectionLinkError {
    fn from(value: UnsupportedObligation) -> Self {
        Self::Refused(value)
    }
}

impl LoweredCollectionClaim {
    #[implements("FR-015-AC-174", "FR-015-AC-178")]
    pub(in crate::kani::generate) fn bind_link(
        &mut self,
        package: &CheckedPackageV2,
        claim: &V2ClauseObligationClaim,
        link: Option<RuleFunctionLink<'_>>,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<(), CollectionLinkError> {
        let Some(operation) = &mut self.operation else {
            return Ok(());
        };
        if !operation.spec.postcondition {
            return Ok(());
        }
        let identity = &operation.spec.identity;
        let anchor_label = super::super::outcome::node_label(&identity.anchor_id, bounds, storage)
            .map_err(CollectionLinkError::Stopped)?;
        let invalid_anchor = || refuse(ResolveCode::WrongSelection, &anchor_label);
        let Some(CheckedTerm::OperationAnchorBody(anchor)) = package.term(&identity.anchor_id)
        else {
            return Err(invalid_anchor().into());
        };
        let [context, name, _] = bound_members(&anchor.members, ["context", "operation", "frame"])
            .ok_or_else(invalid_anchor)?;
        let name = literal(name, LiteralKind::Text).ok_or_else(invalid_anchor)?;
        let context = reference(context).ok_or_else(invalid_anchor)?;
        let operations = match package.model_operations_bounded(context, bounds, storage) {
            Ok(operations) => operations,
            Err(filament_contract_model::CheckedOperationReadBoundedError::Stopped(stop)) => {
                return Err(CollectionLinkError::Stopped(stop));
            }
            Err(filament_contract_model::CheckedOperationReadBoundedError::Refused { .. }) => {
                return Err(invalid_anchor().into());
            }
        };
        let checked_operation = operations
            .operations()
            .iter()
            .find(|operation| operation.name() == name)
            .ok_or_else(invalid_anchor)?;
        let link = link.ok_or_else(|| refuse(ResolveCode::MissingBinding, name))?;
        let budget = &mut CheckedNativeTraversalBudget::new(bounds, storage);
        let invariant_error = |reason| match reason {
            crate::kani::generate::outcome::TypeInvariantRefusal::Budget { source } => {
                CollectionLinkError::Stopped(*source)
            }
            reason => CollectionLinkError::Refused(UnsupportedObligation::TypeInvariant {
                operation: name.to_owned(),
                reason,
            }),
        };
        let invariants = crate::kani::generate::clause::invariant::InvariantFacts::read(
            package, budget, bounds, storage,
        )
        .map_err(invariant_error)?;
        invariants
            .refuse_unrendered_operation(context, checked_operation, budget)
            .map_err(invariant_error)?;
        let facts = RangeFacts {
            fields: identity
                .fields
                .iter()
                .filter_map(|field| match field.bounds {
                    SymbolicBounds::Integer { minimum, maximum } => Some((
                        field.field_name.clone(),
                        IntegerRange {
                            lower: minimum,
                            upper: maximum,
                        },
                    )),
                    _ => None,
                })
                .collect(),
            parameters: identity
                .parameters
                .iter()
                .filter_map(|parameter| match parameter.domain {
                    CollectionElementIdentity::Integer { minimum, maximum } => Some((
                        parameter.name.clone(),
                        IntegerRange {
                            lower: minimum,
                            upper: maximum,
                        },
                    )),
                    _ => None,
                })
                .collect(),
            ..RangeFacts::default()
        };
        let wrap = |source| UnsupportedObligation::RuleFunction { source };
        let resolved = link
            .resolve_for_occurrence(package, &claim.record.occurrence, &facts, bounds, storage)
            .map_err(wrap)?;
        check_declaring_object(
            package,
            checked_operation.declaring_node_id(),
            &resolved,
            bounds,
            storage,
        )
        .map_err(wrap)?;
        check_receiver_object(package, context, &resolved, bounds, storage).map_err(wrap)?;
        if resolved.model_operation != name {
            return Err(refuse(ResolveCode::WrongSelection, &resolved.model_operation).into());
        }
        let receiver = crate_path(&resolved.receiver);
        if resolved.receiver_field_count != identity.fields.len() {
            return Err(refuse(ResolveCode::InvalidReceiver, &receiver).into());
        }
        let fields = identity
            .fields
            .iter()
            .map(|field| {
                let rust = resolved
                    .fields
                    .iter()
                    .find(|rust| rust.model_name == field.field_name)
                    .ok_or_else(|| refuse(ResolveCode::InvalidField, &field.field_name))?;
                let kind = match (&field.bounds, rust.rust_type.as_str(), rust.rust_width) {
                    (_, "filament_exact::Value", _) => CollectionRustType::ExactValue,
                    (SymbolicBounds::Boolean, "bool", _) => CollectionRustType::Boolean,
                    (SymbolicBounds::Integer { .. }, _, Some(width))
                        if rust
                            .model_range
                            .is_some_and(|range| fits_width(range, width)) =>
                    {
                        CollectionRustType::Integer(width)
                    }
                    _ => return Err(refuse(ResolveCode::InvalidDomain, &field.field_name).into()),
                };
                Ok((rust.rust_name.clone(), kind))
            })
            .collect::<Result<Vec<_>, UnsupportedObligation>>()?;
        let mut ordered = resolved.parameters.iter().collect::<Vec<_>>();
        ordered.sort_by_key(|parameter| parameter.rust_position);
        if ordered.len() != identity.parameters.len() {
            return Err(refuse(ResolveCode::InvalidFunction, name).into());
        }
        let parameters = ordered
            .into_iter()
            .map(|rust| {
                let parameter = identity
                    .parameters
                    .iter()
                    .find(|parameter| parameter.name == rust.model_name)
                    .ok_or_else(|| refuse(ResolveCode::InvalidFunction, &rust.model_name))?;
                let valid = match parameter.domain {
                    CollectionElementIdentity::Boolean => rust.rust_type == "bool",
                    CollectionElementIdentity::Integer { .. } => rust
                        .model_range
                        .zip(rust.rust_width)
                        .is_some_and(|(range, width)| fits_width(range, width)),
                };
                if !valid {
                    return Err(refuse(ResolveCode::InvalidDomain, &parameter.name).into());
                }
                Ok((parameter.binding.clone(), rust.rust_width))
            })
            .collect::<Result<Vec<_>, UnsupportedObligation>>()?;
        match (
            identity.result.as_ref().map(|result| &result.domain),
            resolved.return_type.as_deref(),
        ) {
            (None, None) | (Some(CollectionElementIdentity::Boolean), Some("bool")) => {}
            (
                Some(CollectionElementIdentity::Integer { .. }),
                Some("i8" | "i16" | "i32" | "i64" | "i128"),
            ) => {}
            _ => return Err(refuse(ResolveCode::InvalidFunction, name).into()),
        }
        operation.spec.method = Some(CollectionMethod {
            receiver,
            function: crate_path(&resolved.function),
            fields,
            parameters,
        });
        Ok(())
    }
}
