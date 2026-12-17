//! The FSL link and crate directory that select a Kani subject.

use std::path::{Path, PathBuf};

use filament_codegen_rule_function::{
    resolve_in_crate, IntegerRange, RangeFacts, ResolveCode, ResolveError, ResolvedFunction,
};
use filament_contract_model::{CheckedNodeId, CheckedPackageV2};
use fsl_package::BoundItem;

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
        self.resolve(facts)
    }

    pub(super) fn resolve_for_occurrence(
        self,
        package: &CheckedPackageV2,
        occurrence: &RequirementOccurrence,
        facts: &RangeFacts,
    ) -> Result<ResolvedFunction, ResolveError> {
        let origin = self.bound.item.origin();
        if origin.ordinal() != occurrence.ordinal
            || origin.role().as_str() != occurrence.role.as_wire()
        {
            return Err(link_error(
                ResolveCode::WrongSelection,
                self.bound.item.to_string(),
            ));
        }
        self.resolve_for_clause(package, &occurrence.node_id, facts)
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
