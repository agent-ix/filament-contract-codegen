//! Checked rule-family selection at the Kani generation boundary.

use filament_contract_model::CheckedPackageV2;
use serde::Serialize;

use crate::core::requirement::RequirementOccurrence;

/// The checked rule family selected by the driver from the admitted occurrence.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckedRuleKind {
    /// A condition or an operation-contract clause.
    Condition,
    /// The state effects of an operation.
    Frame,
    /// A rule over an admitted record.
    Record,
    /// A rule over an admitted collection.
    Collection,
    /// A graph rule.
    Graph,
    /// A rule asking for an invariant transition proof.
    Invariant,
    /// A checked rule family with no Kani generator.
    Unsupported,
}

/// The admitted occurrence selected for one generation request position.
#[derive(Clone, Copy, Debug)]
pub struct SelectedCheckedRule<'a> {
    /// The checked package that owns the occurrence.
    pub package: &'a CheckedPackageV2,
    /// The exact source occurrence in that package.
    pub occurrence: &'a RequirementOccurrence,
    /// The rule's checked name.
    pub name: &'a str,
    /// The family supplied by the checked-rule selector.
    pub kind: CheckedRuleKind,
}
