//! The FSL link and crate directory that select a Kani subject.

use std::path::{Path, PathBuf};

use filament_codegen_rule_function::{
    resolve_in_crate, resolve_in_crate_for_preservation, resolve_in_crate_with_enum_abi,
    EnumAbiFacts, IntegerRange, RangeFacts, ResolveCode, ResolveError, ResolvedFunction,
    ResolvedPreservationFunction,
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
    pub(super) fn resolve(self, facts: &RangeFacts) -> Result<ResolvedFunction, ResolveError> {
        resolve_in_crate(self.bound, self.user_crate, facts)
    }

    pub(super) fn resolve_for_clause(
        self,
        package: &CheckedPackageV2,
        clause: &CheckedNodeId,
        facts: &RangeFacts,
    ) -> Result<ResolvedFunction, ResolveError> {
        self.check_clause(package, clause)?;
        self.resolve(facts)
    }

    pub(super) fn resolve_for_clause_with_enums(
        self,
        package: &CheckedPackageV2,
        clause: &CheckedNodeId,
        facts: &RangeFacts,
        enums: &EnumAbiFacts,
    ) -> Result<ResolvedFunction, ResolveError> {
        self.check_clause(package, clause)?;
        resolve_in_crate_with_enum_abi(self.bound, self.user_crate, facts, enums, false)
            .map(|selection| selection.function)
    }

    fn check_clause(
        self,
        package: &CheckedPackageV2,
        clause: &CheckedNodeId,
    ) -> Result<(), ResolveError> {
        // Check structural membership in the selected IR package. The caller pairs
        // the full FSL occurrence, including its source role and ordinal.
        if package
            .structural_key(clause)
            .and_then(|node| fsl_package::wire_id::structural_key(node).ok())
            .as_ref()
            != Some(self.bound.item.node())
        {
            return Err(link_error(
                ResolveCode::WrongSelection,
                self.bound.item.to_string(),
            ));
        }
        Ok(())
    }

    pub(super) fn resolve_for_occurrence(
        self,
        package: &CheckedPackageV2,
        occurrence: &RequirementOccurrence,
        facts: &RangeFacts,
    ) -> Result<ResolvedFunction, ResolveError> {
        self.check_occurrence(occurrence)?;
        self.resolve_for_clause(package, &occurrence.node_id, facts)
    }

    pub(super) fn resolve_for_occurrence_with_enums(
        self,
        package: &CheckedPackageV2,
        occurrence: &RequirementOccurrence,
        facts: &RangeFacts,
        enums: &EnumAbiFacts,
    ) -> Result<ResolvedFunction, ResolveError> {
        if enums == &EnumAbiFacts::default() {
            return self.resolve_for_occurrence(package, occurrence, facts);
        }
        self.check_occurrence(occurrence)?;
        self.resolve_for_clause_with_enums(package, &occurrence.node_id, facts, enums)
    }

    fn check_occurrence(self, occurrence: &RequirementOccurrence) -> Result<(), ResolveError> {
        let origin = self.bound.item.origin();
        if origin.ordinal() != occurrence.ordinal
            || origin.role().as_str() != occurrence.role.as_wire()
        {
            return Err(link_error(
                ResolveCode::WrongSelection,
                self.bound.item.to_string(),
            ));
        }
        Ok(())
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
        enums: &EnumAbiFacts,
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
        if !self.operation_package_matches(package, operation_node) {
            return Err(link_error(
                ResolveCode::WrongSelection,
                key.operation.as_str(),
            ));
        }
        let frame_node = frame
            .frame_nodes()
            .map(|nodes| nodes.frame())
            .ok_or_else(|| link_error(ResolveCode::WrongSelection, key.operation.as_str()))?;
        let expected = package
            .structural_key(operation_node)
            .and_then(|node| fsl_package::wire_id::structural_key(node).ok())
            .ok_or_else(|| link_error(ResolveCode::WrongSelection, key.operation.as_str()))?;
        if frame_node != expected {
            return Err(link_error(
                ResolveCode::WrongSelection,
                key.operation.as_str(),
            ));
        }
        let resolved = if enums == &EnumAbiFacts::default() {
            resolve_in_crate_for_preservation(self.bound, self.user_crate, facts)?
        } else {
            resolve_in_crate_with_enum_abi(self.bound, self.user_crate, facts, enums, true)?
        };
        if resolved.function.model_operation != operation.name()
            || operation.context() != context
            || key.operation.as_str() != operation.name()
        {
            return Err(link_error(ResolveCode::WrongSelection, operation.name()));
        }
        check_declaring_object(package, context, &resolved.function)
            .map_err(|_| link_error(ResolveCode::WrongSelection, key.operation.as_str()))?;
        check_receiver_object(package, context, &resolved.function)
            .map_err(|_| link_error(ResolveCode::WrongSelection, key.operation.as_str()))?;
        Ok(resolved)
    }

    pub(super) fn operation_package_matches(
        self,
        package: &CheckedPackageV2,
        operation_node: &CheckedNodeId,
    ) -> bool {
        self.bound.item.node().package() == package.name()
            || package
                .structural_key(operation_node)
                .and_then(|node| fsl_package::wire_id::structural_key(node).ok())
                .as_ref()
                == Some(self.bound.item.node())
    }

    pub(super) fn operation_context_matches(
        self,
        package: &CheckedPackageV2,
        context: &CheckedNodeId,
    ) -> bool {
        let actual = self.bound.bindings.iter().find_map(|(key, binding)| {
            let (AbstractionKey::Frame(key), CheckedBinding::Frame(_)) = (key, binding) else {
                return None;
            };
            fsl_semantics::model::key::object_type_node_key(&key.declaring).ok()
        });
        let expected = package
            .structural_key(context)
            .and_then(|node| fsl_package::wire_id::structural_key(node).ok());
        actual.is_some() && actual == expected
    }

    pub(super) fn operation_frame_matches(
        self,
        package: &CheckedPackageV2,
        operation_node: &CheckedNodeId,
    ) -> bool {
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
            return false;
        };
        package
            .structural_key(operation_node)
            .and_then(|node| fsl_package::wire_id::structural_key(node).ok())
            .is_some_and(|expected| expected == *frame_node)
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

    pub(super) fn operation_anchor_matches(
        self,
        package: &CheckedPackageV2,
        anchor: &CheckedNodeId,
    ) -> bool {
        self.operation_anchor().is_some_and(|exported| {
            package
                .structural_key(anchor)
                .and_then(|node| fsl_package::wire_id::structural_key(node).ok())
                .is_some_and(|expected| expected == exported)
        })
    }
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
) -> Result<(), ResolveError> {
    check_object_key(
        package,
        declaring,
        &function.declaring_object,
        &function.model_operation,
    )
}

pub(super) fn check_receiver_object(
    package: &CheckedPackageV2,
    context: &CheckedNodeId,
    function: &ResolvedFunction,
) -> Result<(), ResolveError> {
    check_object_key(
        package,
        context,
        &function.receiver_object,
        &crate_path(&function.receiver),
    )
}

fn check_object_key(
    package: &CheckedPackageV2,
    object: &CheckedNodeId,
    expected: &filament_exact::NodeKey,
    name: &str,
) -> Result<(), ResolveError> {
    let key = package
        .structural_key(object)
        .and_then(|id| fsl_package::wire_id::structural_key(id).ok());
    if key.as_ref() == Some(expected) {
        Ok(())
    } else {
        Err(link_error(ResolveCode::WrongSelection, name))
    }
}
