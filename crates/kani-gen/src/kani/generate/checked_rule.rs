//! Checked rule-family selection at the Kani generation boundary.

use std::sync::Arc;

use filament_contract_model::{
    CheckedNodeId, CheckedPackageV2, CheckedTraversalBudgetError, ContractSourceV1,
};
use fsl_package::{ObligationIdentity, ProofInputError, ProofJob};
use serde::Serialize;

use crate::{
    core::requirement::RequirementOccurrence,
    kani::{
        census::ProofDependencyRequest,
        generate::{
            context::GenerationContext,
            outcome::{KaniObligationError, KaniObligationOutcome, ObligationItem},
            rule_function::RuleFunctionLink,
        },
        abi::KaniUnwind,
        identity::{
            KaniCollectionObligationHarness, KaniGraphObligationHarness,
            KaniV2ClauseObligationHarness, ProofCeilings, StateFrameHarness,
            V2ClauseObligationClaim,
        },
    },
};

/// Failure while selecting or preparing one FSL-owned checked rule.
#[derive(Debug, thiserror::Error)]
pub enum CheckedRuleGenerationError {
    /// FSL could not prepare or identify the selected proof inputs.
    #[error("FSL proof input preparation failed: {0}")]
    Input(#[from] ProofInputError),
    /// The original Codegen work allowance or cancellation stopped preparation.
    #[error("checked rule preparation stopped: {0}")]
    Stopped(#[from] CheckedTraversalBudgetError),
    /// Negotiation refused the complete request before item accounting.
    #[error("checked rule negotiation failed: {error:?}")]
    Negotiation { error: KaniObligationError },
    /// An operation postcondition requires both an admitted binding and its captured owner.
    #[error("postcondition {occurrence:?} requires a bound user implementation")]
    MissingUserBinding { occurrence: RequirementOccurrence },
    /// The operation's bound item is not the ordinary clause binding this first slice supports.
    #[error("operation clause {occurrence:?} has an unsupported bound-item form")]
    UnsupportedBindingForm { occurrence: RequirementOccurrence },
}

impl From<KaniObligationError> for CheckedRuleGenerationError {
    fn from(error: KaniObligationError) -> Self {
        Self::Negotiation { error }
    }
}

/// Generate the one checked rule selected by FSL's borrowed proof job.
///
/// The claim is borrowed from the producer-issued job; no caller-created record is accepted.
/// Pre/postconditions are the initial supported clause forms.
/// Other rule families retain a named checked-rule refusal through ordinary negotiation.
pub fn generate_checked_rule(
    context: &mut GenerationContext<'_>,
    job: &ProofJob<'_>,
    user: Option<&Arc<filament_codegen_user_source::UserSourceSnapshot>>,
    ceilings: ProofCeilings,
    unwind: KaniUnwind,
) -> Result<KaniObligationOutcome, CheckedRuleGenerationError> {
    super::negotiate::generate_checked_rule(context, job, user, ceilings, unwind)
}

/// The checked rule family selected by the driver from the admitted occurrence.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckedRuleKind {
    /// A condition or an operation-contract clause.
    Condition,
    /// A Boolean expression proved over its callable's declared parameter ranges.
    ValueClause,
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

impl<'a> SelectedCheckedRule<'a> {
    /// Supply the bound inputs for this selected rule's family.
    pub fn with_inputs(self, inputs: CheckedRuleInputs<'a>) -> ObligationItem<'a> {
        ObligationItem::BoundCheckedRule { rule: self, inputs }
    }
}

/// The producer-issued obligation for a checked clause and its implementation binding.
#[derive(Clone, Copy, Debug)]
pub struct CheckedClauseInputs<'a> {
    /// The producer's full obligation identity and selected clause record.
    pub claim: &'a V2ClauseObligationClaim<'a>,
    /// The FSL-resolved Rust implementation when the proof calls an operation.
    pub link: Option<RuleFunctionLink<'a>>,
    /// Optional proof-dependency census for this obligation.
    pub dependencies: Option<&'a [ProofDependencyRequest<'a>]>,
}

/// One checked model operation and the FSL-resolved Rust implementation bound to it.
#[derive(Clone, Copy, Debug)]
pub struct CheckedInvariantOperationLink<'a> {
    /// The exact operation frame node in the admitted package.
    pub operation: &'a CheckedNodeId,
    /// The operation's FSL binding and user crate.
    pub link: RuleFunctionLink<'a>,
}

/// The invariant clause and its complete ordered set of bound operation links.
#[derive(Clone, Debug)]
pub struct CheckedInvariantInputs<'a> {
    /// The producer-issued invariant identity and selected clause record.
    pub claim: &'a V2ClauseObligationClaim<'a>,
    /// One link for every bound operation, in checked model operation order.
    pub operations: &'a [CheckedInvariantOperationLink<'a>],
    /// Optional exact state-constraint clause selected for the preservation proof.
    pub constraint: Option<CheckedStateConstraint<'a>>,
    /// Declared proof dependencies for the invariant item.
    pub dependencies: Option<&'a [ProofDependencyRequest<'a>]>,
    /// Independent FSL/Codegen entry comparison, retained as a typed item refusal on mismatch.
    pub mismatch: Option<super::EntryValueMismatch>,
}

/// The exact checked occurrence of a state constraint selected for invariant preservation.
#[derive(Clone, Copy, Debug)]
pub struct CheckedStateConstraint<'a> {
    /// The state-constraint clause node.
    pub node: &'a CheckedNodeId,
    /// The selected source occurrence of that node.
    pub occurrence: &'a filament_contract_model::CheckedOccurrence,
}

/// The bindable inputs for each supported checked-rule family.
#[derive(Clone, Debug)]
pub enum CheckedRuleInputs<'a> {
    /// A state or operation-contract clause.
    Condition(CheckedClauseInputs<'a>),
    /// One clause selected from FSL's checked proof job, with an internal compatibility claim.
    ProofJobCondition {
        /// Borrowed view of the producer identity, selected occurrence and typed entries.
        claim: &'a V2ClauseObligationClaim<'a>,
        /// The FSL-resolved Rust implementation when the postcondition invokes user code.
        link: Option<RuleFunctionLink<'a>>,
        /// Independent FSL/Codegen entry comparison, retained as the selected rule's refusal
        /// when the projections differ.
        mismatch: Option<super::EntryValueMismatch>,
    },
    /// A context invariant and all of its bound operation implementations.
    Invariant(CheckedInvariantInputs<'a>),
    /// The declared source callable and producer identity of a Boolean value clause.
    ValueClause {
        /// The source callable selected for this exact body occurrence.
        declaration: &'a CheckedNodeId,
        /// The producer-issued identity attached to the value-clause proof.
        obligation: &'a ObligationIdentity,
    },
    /// The checked operation's frame effects.
    Frame {
        /// The producer-issued identity of the frame obligation.
        obligation: &'a ObligationIdentity,
        /// The FSL-resolved Rust operation.
        link: RuleFunctionLink<'a>,
    },
    /// A clause that reads admitted record fields from the selected layout.
    Record(CheckedClauseInputs<'a>),
    /// An exact quantifier in the selected rule's body.
    Collection {
        /// The checked quantifier node.
        quantifier: &'a CheckedNodeId,
    },
    /// A collection clause qualified by its operation.
    CollectionOperation(CheckedClauseInputs<'a>),
    /// An exact reachability expression in the selected rule's body.
    Graph {
        /// The argument path locating the expression within the clause.
        argument_path: &'a [usize],
    },
}

/// Checked selection retained at the original position in the generation result.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CheckedRuleRecord {
    /// The admitted package's source identity.
    pub package: ContractSourceV1,
    /// The checked rule's name.
    pub name: String,
    /// The exact selected occurrence.
    pub occurrence: RequirementOccurrence,
    /// The checked family.
    pub kind: CheckedRuleKind,
    #[serde(skip)]
    pub(super) harness: Option<CheckedRuleHarnessIndex>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum CheckedRuleHarnessIndex {
    Clause(usize),
    InvariantClauses { start: usize, end: usize },
    Frame(usize),
    Collection(usize),
    CollectionOperation(usize),
    Graph(usize),
}

/// The original generated harness associated with one checked rule.
#[derive(Clone, Copy, Debug)]
pub enum CheckedRuleHarness<'a> {
    /// A condition or operation-contract clause.
    Condition(&'a KaniV2ClauseObligationHarness),
    /// Every operation preservation harness for one retained invariant item.
    Invariant(&'a [KaniV2ClauseObligationHarness]),
    /// A checked Boolean expression over declared parameters.
    ValueClause(&'a KaniV2ClauseObligationHarness),
    /// An operation's frame effects.
    Frame(&'a StateFrameHarness),
    /// A clause over the checked record fields.
    Record(&'a KaniV2ClauseObligationHarness),
    /// A collection quantified independently of an operation.
    Collection(&'a KaniCollectionObligationHarness),
    /// A collection clause that is qualified by an operation.
    CollectionOperation(&'a KaniV2ClauseObligationHarness),
    /// A graph reachability expression.
    Graph(&'a KaniGraphObligationHarness),
}
