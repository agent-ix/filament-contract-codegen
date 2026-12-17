//! The FSL link and crate directory that select a Kani subject.

use std::path::{Path, PathBuf};

use filament_codegen_rule_function::{
    resolve_in_crate, resolve_in_crate_for_preservation, IntegerRange, RangeFacts, ResolveCode,
    ResolveError, ResolvedFunction, ResolvedPreservationFunction,
};
use filament_contract_model::{CheckedModelOperation, CheckedNodeId, CheckedPackageV2, CheckedTerm};
use fsl_package::{BoundItem, PreservationEntryValues, ProofJob, ProviderBoundItem};
use fsl_semantics::check::{AbstractionKey, CheckedBinding};

use crate::core::requirement::RequirementOccurrence;

/// Why a prepared proof job cannot supply the ordinary operation link used by this route.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ProofJobLinkError {
    /// The selected postcondition has no ordinary bound item.
    MissingBinding,
    /// The available binding is a preservation group, not a single clause link.
    UnsupportedBindingForm,
    /// The postcondition has a bound item but no captured user-source owner.
    MissingUserSource,
}

/// Borrow the checked job's ordinary binding and its captured source directory.
pub(super) fn proof_job_link<'a>(
    job: &'a ProofJob<'a>,
    user: Option<&'a filament_codegen_user_source::UserSourceSnapshot>,
    required: bool,
) -> Result<Option<RuleFunctionLink<'a>>, ProofJobLinkError> {
    match (job.binding(), user) {
        (Some(ProviderBoundItem::Bound(bound)), Some(user)) => Ok(Some(
            RuleFunctionLink::Bound {
                bound,
                user_crate: user.directory(),
            },
        )),
        (Some(ProviderBoundItem::Bound(_)), None) if required => {
            Err(ProofJobLinkError::MissingUserSource)
        }
        (Some(ProviderBoundItem::Bound(_)), None) => Ok(None),
        (Some(ProviderBoundItem::InvariantOperations(_)), _) => {
            Err(ProofJobLinkError::UnsupportedBindingForm)
        }
        (None, _) if required => Err(ProofJobLinkError::MissingBinding),
        (None, _) => Ok(None),
    }
}

/// Borrow the selected invariant's operation links in their producer-ordered preservation group.
pub(super) fn proof_job_preservation_links<'a>(
    job: &'a ProofJob<'a>,
) -> Result<&'a [PreservationEntryValues], ProofJobLinkError> {
    match job.binding() {
        Some(ProviderBoundItem::InvariantOperations(entries)) => Ok(entries),
        Some(ProviderBoundItem::Bound(_)) => Err(ProofJobLinkError::UnsupportedBindingForm),
        None => Err(ProofJobLinkError::MissingBinding),
    }
}

/// Rust implementation input for a Kani obligation that calls user code.
#[derive(Clone, Copy)]
pub enum RuleFunctionLink<'a> {
    /// The ordinary FSL binding export for one selected item.
    Bound {
        /// The FSL binding export.
        bound: &'a BoundItem,
        /// Directory of the user crate that contains the bound implementation.
        user_crate: &'a Path,
    },
    /// The FSL typed invariant preservation entry, borrowed without a duplicate BoundItem.
    Preservation {
        /// The original typed preservation facts.
        entry: &'a PreservationEntryValues,
        /// Directory of the user crate that contains the bound implementation.
        user_crate: &'a Path,
    },
}

impl std::fmt::Debug for RuleFunctionLink<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Bound { bound, .. } => formatter
                .debug_tuple("Bound")
                .field(&bound.item)
                .finish(),
            Self::Preservation { entry, .. } => formatter
                .debug_tuple("Preservation")
                .field(&entry.identity())
                .finish(),
        }
    }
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
        RuleFunctionLink::Bound {
            bound: &self.bound,
            user_crate: &self.user_crate,
        }
    }
}

impl<'a> RuleFunctionLink<'a> {
    pub(super) fn bound_item(self) -> Option<&'a BoundItem> {
        match self {
            Self::Bound { bound, .. } => Some(bound),
            Self::Preservation { .. } => None,
        }
    }

    pub(super) fn resolve(self, facts: &RangeFacts) -> Result<ResolvedFunction, ResolveError> {
        match self {
            Self::Bound { bound, user_crate } => resolve_in_crate(bound, user_crate, facts),
            Self::Preservation { entry, .. } => Err(link_error(
                ResolveCode::WrongSelection,
                entry.identity(),
            )),
        }
    }

    pub(super) fn resolve_for_clause(
        self,
        package: &CheckedPackageV2,
        clause: &CheckedNodeId,
        facts: &RangeFacts,
    ) -> Result<ResolvedFunction, ResolveError> {
        // Check structural membership in the selected IR package. The caller pairs
        // the full FSL occurrence, including its source role and ordinal.
        let Self::Bound { bound, .. } = self else {
            return Err(link_error(ResolveCode::WrongSelection, format!("{clause:?}")));
        };
        if package
            .structural_key(clause)
            .and_then(|node| fsl_package::wire_id::structural_key(node).ok())
            .as_ref()
            != Some(bound.item.node())
        {
            return Err(link_error(
                ResolveCode::WrongSelection,
                bound.item.to_string(),
            ));
        }
        self.resolve(facts)
    }

    pub(super) fn resolve_for_occurrence(
        self,
        package: &CheckedPackageV2,
        occurrence: &RequirementOccurrence,
        facts: &RangeFacts,
    ) -> Result<ResolvedFunction, ResolveError> {
        let Self::Bound { bound, .. } = self else {
            return Err(link_error(
                ResolveCode::WrongSelection,
                format!("{:?}", occurrence.node_id),
            ));
        };
        let origin = bound.item.origin();
        if origin.ordinal() != occurrence.ordinal
            || origin.role().as_str() != occurrence.role.as_wire()
        {
            return Err(link_error(
                ResolveCode::WrongSelection,
                bound.item.to_string(),
            ));
        }
        self.resolve_for_clause(package, &occurrence.node_id, facts)
    }

    pub(super) fn user_crate(self) -> Option<&'a Path> {
        match self {
            Self::Bound { user_crate, .. } | Self::Preservation { user_crate, .. } => {
                Some(user_crate)
            }
        }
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
    ) -> Result<ResolvedPreservationFunction, ResolveError> {
        if let Self::Preservation { entry, user_crate } = self {
            let frame = &entry.binding;
            if entry.operation_node != *operation_node
                || frame.context != *context
                || entry.receiver.type_id != *context
                || entry.declaring.type_id != *operation.declaring_node_id()
                || frame.operation.as_ref() != operation.name()
                || operation.context() != context
            {
                return Err(link_error(ResolveCode::WrongSelection, operation.name()));
            }
            let expected_frame = package
                .structural_key(operation_node)
                .and_then(|node| fsl_package::wire_id::structural_key(node).ok())
                .ok_or_else(|| link_error(ResolveCode::WrongSelection, operation.name()))?;
            let actual_frame = package
                .structural_key(&entry.operation_node)
                .and_then(|node| fsl_package::wire_id::structural_key(node).ok())
                .ok_or_else(|| link_error(ResolveCode::WrongSelection, operation.name()))?;
            if expected_frame != actual_frame {
                return Err(link_error(ResolveCode::WrongSelection, operation.name()));
            }
            if !matches!(package.term(operation_node), Some(CheckedTerm::Frame { .. })) {
                return Err(link_error(ResolveCode::WrongSelection, operation.name()));
            }
            package
                .structural_key(&entry.anchor)
                .and_then(|node| fsl_package::wire_id::structural_key(node).ok())
                .ok_or_else(|| link_error(ResolveCode::WrongSelection, operation.name()))?;
            let term = package
                .term(&entry.anchor)
                .ok_or_else(|| link_error(ResolveCode::WrongSelection, operation.name()))?;
            let CheckedTerm::OperationAnchorBody(body) = term else {
                return Err(link_error(ResolveCode::WrongSelection, operation.name()));
            };
            let [context_term, operation_term, frame_term] =
                crate::core::ir::checked_term::bound_members(
                    &body.members,
                    ["context", "operation", "frame"],
                )
                .ok_or_else(|| link_error(ResolveCode::WrongSelection, operation.name()))?;
            let anchor_context = crate::core::ir::checked_term::reference(context_term)
                .ok_or_else(|| link_error(ResolveCode::WrongSelection, operation.name()))?;
            let anchor_frame = crate::core::ir::checked_term::reference(frame_term)
                .ok_or_else(|| link_error(ResolveCode::WrongSelection, operation.name()))?;
            let anchor_operation = crate::core::ir::checked_term::literal(
                operation_term,
                filament_contract_model::LiteralKind::Text,
            )
            .ok_or_else(|| link_error(ResolveCode::WrongSelection, operation.name()))?;
            if anchor_context != context
                || anchor_frame != operation_node
                || anchor_operation != operation.name()
            {
                return Err(link_error(ResolveCode::WrongSelection, operation.name()));
            }
            let declaring_node = package
                .structural_key(&entry.declaring.type_id)
                .and_then(|node| fsl_package::wire_id::structural_key(node).ok())
                .ok_or_else(|| link_error(ResolveCode::WrongSelection, operation.name()))?;
            let receiver_node = package
                .structural_key(&entry.receiver.type_id)
                .and_then(|node| fsl_package::wire_id::structural_key(node).ok())
                .ok_or_else(|| link_error(ResolveCode::WrongSelection, operation.name()))?;
            let resolved = filament_codegen_rule_function::resolve_in_crate_for_preservation_view(
                frame,
                &entry.receiver,
                declaring_node,
                receiver_node,
                user_crate,
                facts,
            )?;
            if resolved.function.model_operation != operation.name() {
                return Err(link_error(ResolveCode::WrongSelection, operation.name()));
            }
            check_declaring_object(package, &entry.declaring.type_id, &resolved.function)
                .map_err(|_| link_error(ResolveCode::WrongSelection, operation.name()))?;
            check_receiver_object(package, context, &resolved.function)
                .map_err(|_| link_error(ResolveCode::WrongSelection, operation.name()))?;
            return Ok(resolved);
        }
        let Self::Bound { bound, user_crate } = self else {
            unreachable!()
        };
        let (key, frame) = bound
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
        let resolved = resolve_in_crate_for_preservation(bound, user_crate, facts)?;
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
        match self {
            Self::Bound { bound, .. } => {
                bound.item.node().package() == package.name()
                    || package
                        .structural_key(operation_node)
                        .and_then(|node| fsl_package::wire_id::structural_key(node).ok())
                        .as_ref()
                        == Some(bound.item.node())
            }
            Self::Preservation { entry, .. } => {
                entry.operation_node == *operation_node
                    && package.term(&entry.operation_node).is_some()
            }
        }
    }

    pub(super) fn operation_context_matches(
        self,
        package: &CheckedPackageV2,
        context: &CheckedNodeId,
    ) -> bool {
        if let Self::Preservation { entry, .. } = self {
            return entry.binding.context == *context && entry.receiver.type_id == *context;
        }
        let Self::Bound { bound, .. } = self else { unreachable!() };
        let actual = bound.bindings.iter().find_map(|(key, binding)| {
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
        if let Self::Preservation { entry, .. } = self {
            return entry.operation_node == *operation_node;
        }
        let Self::Bound { bound, .. } = self else { unreachable!() };
        let frames = bound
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

    pub(super) fn operation_anchor(
        self,
        package: &CheckedPackageV2,
    ) -> Option<filament_exact::NodeKey> {
        match self {
            Self::Preservation { entry, .. } => package
                .structural_key(&entry.anchor)
                .and_then(|node| fsl_package::wire_id::structural_key(node).ok()),
            Self::Bound { bound, .. } => bound
                .bindings
                .iter()
                .find_map(|(key, binding)| match (key, binding) {
                    (AbstractionKey::Frame(_), CheckedBinding::Frame(frame)) => {
                        frame.frame_nodes().map(|nodes| nodes.anchor())
                    }
                    _ => None,
                }),
        }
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
    if let RuleFunctionLink::Preservation { entry, .. } = link {
        return Some(entry.binding.operation.to_string());
    }
    let RuleFunctionLink::Bound { bound, .. } = link else { unreachable!() };
    let mut frames = bound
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
