//! The FSL link and crate directory that select a Kani subject.

use std::path::{Path, PathBuf};

#[cfg(test)]
use filament_codegen_rule_function::resolve_expanded;
use filament_codegen_rule_function::{
    resolve_in_crate, resolve_in_crate_for_preservation, IntegerRange, RangeFacts, ResolveCode,
    ResolveError, ResolvedFunction, ResolvedPreservationFunction,
};
use filament_contract_model::{CheckedModelOperation, CheckedNodeId, CheckedPackageV2};
use fsl_package::BoundItem;
use fsl_semantics::check::{AbstractionKey, CheckedBinding};

use crate::core::requirement::RequirementOccurrence;

/// Rust implementation input for a Kani obligation that calls user code.
#[derive(Clone, Copy, Debug)]
pub struct RuleFunctionLink<'a> {
    /// The FSL binding export for the selected rule.
    pub bound: &'a BoundItem,
    /// Directory of the user crate that contains the bound implementation.
    pub user_crate: &'a Path,
}

/// Owned version of a rule function link retained by a routed form.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OwnedRuleFunctionLink {
    /// The FSL binding export for the selected rule.
    pub bound: BoundItem,
    /// Directory of the user crate that contains the bound implementation.
    pub user_crate: PathBuf,
}

impl OwnedRuleFunctionLink {
    /// Borrow the same FSL export and crate directory for generation.
    pub fn as_link(&self) -> RuleFunctionLink<'_> {
        RuleFunctionLink {
            bound: &self.bound,
            user_crate: &self.user_crate,
        }
    }
}

impl RuleFunctionLink<'_> {
    pub(super) fn resolve(
        self,
        facts: &RangeFacts,
        bounds: &filament_exact::Bounds,
        storage: &filament_exact::StorageBudget,
    ) -> Result<ResolvedFunction, ResolveError> {
        resolve_in_crate(self.bound, self.user_crate, facts, bounds, storage)
    }

    pub(super) fn resolve_for_clause(
        self,
        package: &CheckedPackageV2,
        clause: &CheckedNodeId,
        facts: &RangeFacts,
        bounds: &filament_exact::Bounds,
        storage: &filament_exact::StorageBudget,
    ) -> Result<ResolvedFunction, ResolveError> {
        self.check_clause(package, clause, bounds, storage)?;
        self.resolve(facts, bounds, storage)
    }

    fn check_clause(
        self,
        package: &CheckedPackageV2,
        clause: &CheckedNodeId,
        bounds: &filament_exact::Bounds,
        storage: &filament_exact::StorageBudget,
    ) -> Result<(), ResolveError> {
        // Check structural membership in the selected IR package. The caller pairs
        // the full FSL occurrence, including its source role and ordinal.
        if checked_structural_key(
            package,
            clause,
            bounds,
            storage,
            &format!("{:?}", self.bound.item),
        )? != *self.bound.item.node()
        {
            return Err(link_error(
                ResolveCode::WrongSelection,
                format!("{:?}", self.bound.item),
            ));
        }
        Ok(())
    }

    pub(super) fn resolve_for_occurrence(
        self,
        package: &CheckedPackageV2,
        occurrence: &RequirementOccurrence,
        facts: &RangeFacts,
        bounds: &filament_exact::Bounds,
        storage: &filament_exact::StorageBudget,
    ) -> Result<ResolvedFunction, ResolveError> {
        self.check_occurrence(occurrence)?;
        self.resolve_for_clause(package, &occurrence.node_id, facts, bounds, storage)
    }

    fn check_occurrence(self, occurrence: &RequirementOccurrence) -> Result<(), ResolveError> {
        let origin = self.bound.item.origin();
        if origin.ordinal() != occurrence.ordinal
            || origin.role().as_str() != occurrence.role.as_wire()
        {
            return Err(link_error(
                ResolveCode::WrongSelection,
                format!("{:?}", self.bound.item),
            ));
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn resolve_expansion_for_occurrence(
        self,
        package: &CheckedPackageV2,
        occurrence: &RequirementOccurrence,
        expanded: &str,
        facts: &RangeFacts,
        bounds: &filament_exact::Bounds,
        storage: &filament_exact::StorageBudget,
    ) -> Result<ResolvedFunction, ResolveError> {
        self.check_occurrence(occurrence)?;
        self.check_clause(package, &occurrence.node_id, bounds, storage)?;
        resolve_expanded(self.bound, expanded, facts, bounds, storage)
    }

    /// Resolve an operation link against its checked frame node and the invariant's context.
    ///
    /// Invariant links come from operation frame/contract items, so their origin is not the
    /// invariant occurrence. Keep that join separate from `resolve_for_occurrence`.
    pub(super) fn resolve_for_operation(
        self,
        package: &CheckedPackageV2,
        operation_node: &CheckedNodeId,
        operation: &CheckedModelOperation<'_>,
        context: &CheckedNodeId,
        facts: &RangeFacts,
        bounds: &filament_exact::Bounds,
        storage: &filament_exact::StorageBudget,
    ) -> Result<ResolvedPreservationFunction, ResolveError> {
        let (key, frame) = self
            .bound
            .bindings
            .iter()
            .find_map(|(key, binding)| match (key, binding) {
                (AbstractionKey::Frame(key), CheckedBinding::Frame(frame)) => Some((key, frame)),
                _ => None,
            })
            .ok_or_else(|| link_error(ResolveCode::MissingBinding, "operation frame"))?;
        if !self.operation_package_matches(package, operation_node, bounds, storage)? {
            return Err(link_error(
                ResolveCode::WrongSelection,
                key.operation.as_str(),
            ));
        }
        let frame_node = frame
            .frame_nodes()
            .map(|nodes| nodes.frame())
            .ok_or_else(|| link_error(ResolveCode::WrongSelection, key.operation.as_str()))?;
        let expected = checked_structural_key(
            package,
            operation_node,
            bounds,
            storage,
            key.operation.as_str(),
        )?;
        if frame_node != expected {
            return Err(link_error(
                ResolveCode::WrongSelection,
                key.operation.as_str(),
            ));
        }
        let resolved =
            resolve_in_crate_for_preservation(self.bound, self.user_crate, facts, bounds, storage)?;
        if resolved.function.model_operation != operation.name()
            || operation.context() != context
            || key.operation.as_str() != operation.name()
        {
            return Err(link_error(ResolveCode::WrongSelection, operation.name()));
        }
        check_declaring_object(package, context, &resolved.function, bounds, storage)?;
        check_receiver_object(package, context, &resolved.function, bounds, storage)?;
        Ok(resolved)
    }

    pub(super) fn operation_package_matches(
        self,
        package: &CheckedPackageV2,
        operation_node: &CheckedNodeId,
        bounds: &filament_exact::Bounds,
        storage: &filament_exact::StorageBudget,
    ) -> Result<bool, ResolveError> {
        Ok(self.bound.item.node().package() == package.name()
            || checked_structural_key(
                package,
                operation_node,
                bounds,
                storage,
                &format!("{:?}", self.bound.item),
            )? == *self.bound.item.node())
    }

    pub(super) fn operation_context_matches(
        self,
        package: &CheckedPackageV2,
        context: &CheckedNodeId,
        bounds: &filament_exact::Bounds,
        storage: &filament_exact::StorageBudget,
    ) -> Result<bool, ResolveError> {
        let declaration = self
            .bound
            .bindings
            .iter()
            .find_map(|(key, binding)| {
                let (AbstractionKey::Frame(key), CheckedBinding::Frame(_)) = (key, binding) else {
                    return None;
                };
                Some(&key.declaring)
            })
            .ok_or_else(|| link_error(ResolveCode::MissingBinding, "operation frame"))?;
        let actual = fsl_semantics::model::key::object_type_node_key(declaration, bounds, storage)
            .map_err(|stop| ResolveError {
                code: ResolveCode::Stopped,
                element: declaration.node.as_str().to_owned(),
                stop: Some(stop),
            })?;
        Ok(actual
            == checked_structural_key(package, context, bounds, storage, "operation context")?)
    }

    pub(super) fn operation_frame_matches(
        self,
        package: &CheckedPackageV2,
        operation_node: &CheckedNodeId,
        bounds: &filament_exact::Bounds,
        storage: &filament_exact::StorageBudget,
    ) -> Result<bool, ResolveError> {
        let frames = self
            .bound
            .bindings
            .iter()
            .filter_map(|(key, binding)| match (key, binding) {
                (AbstractionKey::Frame(_), CheckedBinding::Frame(frame)) => {
                    Some(frame.frame_nodes().map(|nodes| nodes.frame()))
                }
                _ => None,
            });
        let frames = frames.collect::<Vec<_>>();
        let [Some(frame_node)] = frames.as_slice() else {
            return Ok(false);
        };
        Ok(
            checked_structural_key(package, operation_node, bounds, storage, "operation frame")?
                == *frame_node,
        )
    }

    pub(super) fn operation_anchor(self) -> Option<filament_exact::NodeKey> {
        self.bound
            .bindings
            .iter()
            .find_map(|(key, binding)| match (key, binding) {
                (AbstractionKey::Frame(_), CheckedBinding::Frame(frame)) => {
                    frame.frame_nodes().map(|nodes| nodes.anchor())
                }
                _ => None,
            })
    }
}

fn checked_structural_key(
    package: &CheckedPackageV2,
    node: &CheckedNodeId,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
    element: &str,
) -> Result<filament_exact::NodeKey, ResolveError> {
    let identity = package
        .structural_key(node)
        .ok_or_else(|| link_error(ResolveCode::WrongSelection, element))?;
    fsl_package::wire_id::structural_key(identity, bounds, storage)
        .map_err(|error| wire_id_error(error, element))
}

pub(super) fn crate_path(parts: &[String]) -> String {
    format!(
        "::{}::{}",
        crate::kani::abi::USER_CRATE_ALIAS,
        parts.join("::")
    )
}

pub(super) fn fits_width(range: IntegerRange, width: u32) -> bool {
    if width >= 64 {
        return true;
    }
    let half = 1_i64 << (width - 1);
    -half <= range.lower && range.upper < half
}

pub(super) fn link_error(code: ResolveCode, element: impl Into<String>) -> ResolveError {
    ResolveError {
        code,
        element: element.into(),
        stop: None,
    }
}

fn wire_id_error(error: fsl_package::wire_id::WireIdError, element: &str) -> ResolveError {
    match error {
        fsl_package::wire_id::WireIdError::Stopped(stop) => ResolveError {
            code: ResolveCode::Stopped,
            element: element.to_owned(),
            stop: Some(stop),
        },
        _ => link_error(ResolveCode::WrongSelection, element),
    }
}

pub(super) fn operation_name(link: RuleFunctionLink<'_>) -> Option<String> {
    let mut frames = link
        .bound
        .bindings
        .iter()
        .filter_map(|(key, binding)| match (key, binding) {
            (AbstractionKey::Frame(key), CheckedBinding::Frame(_)) => {
                Some(key.operation.as_str().to_owned())
            }
            _ => None,
        });
    let name = frames.next()?;
    frames.next().is_none().then_some(name)
}

pub(super) fn check_declaring_object(
    package: &CheckedPackageV2,
    declaring: &CheckedNodeId,
    function: &ResolvedFunction,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<(), ResolveError> {
    check_object_key(
        package,
        declaring,
        &function.declaring_object,
        &function.model_operation,
        bounds,
        storage,
    )
}

pub(super) fn check_receiver_object(
    package: &CheckedPackageV2,
    context: &CheckedNodeId,
    function: &ResolvedFunction,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<(), ResolveError> {
    check_object_key(
        package,
        context,
        &function.receiver_object,
        &crate_path(&function.receiver),
        bounds,
        storage,
    )
}

fn check_object_key(
    package: &CheckedPackageV2,
    object: &CheckedNodeId,
    expected: &filament_exact::NodeKey,
    name: &str,
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<(), ResolveError> {
    let Some(id) = package.structural_key(object) else {
        return Err(link_error(ResolveCode::WrongSelection, name));
    };
    let key = fsl_package::wire_id::structural_key(id, bounds, storage)
        .map_err(|error| wire_id_error(error, name))?;
    if &key == expected {
        Ok(())
    } else {
        Err(link_error(ResolveCode::WrongSelection, name))
    }
}
