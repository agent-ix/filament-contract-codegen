//! Attach the actual Rust ABI to a lowered collection postcondition.

use filament_codegen_rule_function::{IntegerRange, RangeFacts, ResolveCode};
use filament_contract_model::{
    CheckedNativeTraversalBudget, CheckedPackageV2, CheckedTerm, LiteralKind, NativeJoinBudget,
};
use filament_exact::Cancel;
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

impl LoweredCollectionClaim {
    #[implements("FR-015-AC-174", "FR-015-AC-178")]
    pub(in crate::kani::generate) fn bind_link(
        &mut self,
        package: &CheckedPackageV2,
        claim: &V2ClauseObligationClaim,
        link: Option<RuleFunctionLink<'_>>,
        budget: &mut NativeJoinBudget,
        cancel: &Cancel,
    ) -> Result<(), UnsupportedObligation> {
        let Some(operation) = &mut self.operation else {
            return Ok(());
        };
        if !operation.spec.postcondition {
            return Ok(());
        }
        let identity = &operation.spec.identity;
        let invalid_anchor = || {
            refuse(
                ResolveCode::WrongSelection,
                &super::super::outcome::node_label(&identity.anchor_id).to_string(),
            )
        };
        let Some(CheckedTerm::OperationAnchorBody(anchor)) = package.term(&identity.anchor_id)
        else {
            return Err(invalid_anchor());
        };
        let [context, name, _] = bound_members(&anchor.members, ["context", "operation", "frame"])
            .ok_or_else(invalid_anchor)?;
        let name = literal(name, LiteralKind::Text).ok_or_else(invalid_anchor)?;
        let context = reference(context).ok_or_else(invalid_anchor)?;
        let operations = package
            .model_operations(context, 65_536)
            .map_err(|_| invalid_anchor())?;
        let checked_operation = operations
            .operations()
            .iter()
            .find(|operation| operation.name() == name)
            .ok_or_else(invalid_anchor)?;
        let link = link.ok_or_else(|| refuse(ResolveCode::MissingBinding, name))?;
        let caller_bounds = filament_exact::Bounds::new(*budget.bounds().limits(), cancel.clone());
        let budget = &mut CheckedNativeTraversalBudget::new(&caller_bounds, budget.storage());
        let invariant_refusal = |reason| UnsupportedObligation::TypeInvariant {
            operation: name.to_owned(),
            reason,
        };
        let invariants =
            crate::kani::generate::clause::invariant::InvariantFacts::read(package, budget)
                .map_err(invariant_refusal)?;
        invariants
            .refuse_unrendered_operation(context, checked_operation, budget)
            .map_err(invariant_refusal)?;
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
            .resolve_for_occurrence(package, &claim.record.occurrence, &facts)
            .map_err(wrap)?;
        check_declaring_object(package, checked_operation.declaring_node_id(), &resolved)
            .map_err(wrap)?;
        check_receiver_object(package, context, &resolved).map_err(wrap)?;
        if resolved.model_operation != name {
            return Err(refuse(
                ResolveCode::WrongSelection,
                &resolved.model_operation,
            ));
        }
        let receiver = crate_path(&resolved.receiver);
        if resolved.receiver_field_count != identity.fields.len() {
            return Err(refuse(ResolveCode::InvalidReceiver, &receiver));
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
                    _ => return Err(refuse(ResolveCode::InvalidDomain, &field.field_name)),
                };
                Ok((rust.rust_name.clone(), kind))
            })
            .collect::<Result<Vec<_>, UnsupportedObligation>>()?;
        let mut ordered = resolved.parameters.iter().collect::<Vec<_>>();
        ordered.sort_by_key(|parameter| parameter.rust_position);
        if ordered.len() != identity.parameters.len() {
            return Err(refuse(ResolveCode::InvalidFunction, name));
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
                    return Err(refuse(ResolveCode::InvalidDomain, &parameter.name));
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
            _ => return Err(refuse(ResolveCode::InvalidFunction, name)),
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
