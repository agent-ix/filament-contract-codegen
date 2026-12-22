//! The generation-result and claim vocabulary every oracle generator returns.
//!
//! Each generator keeps its own item, claim and refusal types, because those
//! are family-specific. The shapes they share live here once: the
//! generated-or-refused disposition of one claim, the claim map of one
//! generation, a whole-generation failure, and the upstream work an item can
//! be blocked on. A new generator returns these with its own type parameters
//! and does not edit this module.

use filament_contract_model::ContractSourceV1;
use serde::Serialize;

/// Upstream work an item, or a whole generation, is blocked on.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum UpstreamBlocker {
    /// Model, relation and reference-reaching semantics, including
    /// `reference` composite operands.
    #[serde(rename = "agent-ix/filament-spec-language#120")]
    FilamentSpecLanguage120,
    /// State, temporal and protocol semantics.
    #[serde(rename = "agent-ix/filament-spec-language#121")]
    FilamentSpecLanguage121,
    /// Function application: Contract Runtime publishes no
    /// function-application operator surface to call.
    #[serde(rename = "agent-ix/filament-contract-runtime#34")]
    FilamentContractRuntime34,
    /// The generator classified the item from its body and the request's own
    /// descriptor and did not confirm the node's catalogued operation, so it
    /// reports the descriptor-derived identity instead. The cases are listed
    /// on [`OperationProvenance::CallerDeclared`](crate::oracle::scalar::OperationProvenance::CallerDeclared).
    #[serde(rename = "operation identity not consumed by codegen's generators")]
    OperationIdentityNotConsumed,
}

/// One claim's outcome: an emitted oracle, or a typed refusal and nothing
/// emitted.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "disposition", rename_all = "snake_case")]
pub enum ClaimDisposition<G, R> {
    /// The oracle was emitted.
    Generated(Box<G>),
    /// Nothing was emitted.
    Refused {
        /// The typed reason.
        refusal: R,
    },
}

/// The per-item claim map of one generation, serialized as its
/// `claim-map.json`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ClaimMap<C> {
    /// Source package identity and exact admitted lock.
    pub source: ContractSourceV1,
    /// Upstream gaps every entry is subject to.
    pub blocked: Vec<UpstreamBlocker>,
    /// Entries, in the order the producing generator documents on its
    /// `*Oracles::claim_map`.
    pub items: Vec<C>,
}

/// Whole-generation failure; per-item problems are refusals, not errors.
/// Each generator documents which of these it can return:
/// `LocationMapSerialization` comes from generators that emit a location or
/// coverage-probe source map. `UnknownRuntimeVariant` comes from the
/// generators that match one of Contract Runtime's `#[non_exhaustive]` enums:
/// the exact-scalar generator (`check_parameters` and its shape, identity and
/// rendering sites, roughly two dozen in all) and the composite-equality
/// generator: unlike an ordinary per-item refusal, RT returning a variant this generator's own
/// closed match was not written to expect means the generator's
/// understanding of that type has gone stale, which puts every item's
/// result in doubt, not just the one that surfaced it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OracleGenerationError {
    /// The caller-owned bounds stopped Contract IR lowering.
    Stopped(filament_exact::Stop),
    /// The supplied owner context belongs to a different original checked package.
    ContextPackageMismatch {
        /// Original checked-package name retained by Contract IR.
        expected: Box<str>,
        /// Actual owner-issued context's package name.
        actual: String,
    },
    /// The supplied context's exact checked-package bytes differ from the original source.
    ContextPackageContentMismatch,
    /// A context was supplied without the original admitted checked package for comparison.
    MissingOriginalCheckedPackage,
    /// The lowered contract package names a different original checked package or source lock.
    ContractSourceMismatch,
    /// The original checked package could not be canonically re-encoded for an exact comparison.
    CheckedPackageEncoding,
    /// Genuine enum lookup succeeded but semantic reconstruction did not.
    EnumReconstruction(filament_semantic_value::semantic_node::InvalidSemanticGraph),
    /// Bounded declaration admission failed before an equality plan could be checked.
    EnvironmentAdmission(filament_semantic_value::declaration::EnvironmentFailure),
    /// The caller's request sequence disagrees with admitted FR-330 accounting.
    PackageRequest(crate::core::contract_package::PackageRequestError),
    /// A plain V1 read cannot authenticate the kind of a requested temporal root.
    UnauthenticatedRequestedRootKind {
        /// Original driver request index, independent of input slice order.
        request_index: usize,
        /// Requested call or declaration-body root, not the first unsupported descendant.
        node_id: filament_contract_model::CheckedNodeId,
    },
    /// A lowered record has no admitted Contract IR package value.
    ContractPackageUnavailable,
    /// Generated source exceeds the effective caller-selected byte ceiling.
    SourceTooLarge {
        /// First source size that exceeds the selected ceiling.
        bytes: usize,
        /// Effective source byte ceiling.
        limit: usize,
        /// Stable name of the setting that selected the ceiling.
        setting: &'static str,
    },
    /// A caller-selected type-resolution limit cannot represent its first denied count.
    InvalidTypeSearchBound,
    /// One generated artifact exceeds its publication byte ceiling.
    ArtifactTooLarge {
        /// Artifact byte count.
        bytes: usize,
        /// Publication ceiling per artifact.
        limit: usize,
    },
    /// The generated crate has more artifacts than publication permits.
    ArtifactCountExceeded {
        /// Artifact count.
        count: usize,
        /// Publication ceiling for artifacts.
        limit: usize,
    },
    /// The complete generated bundle exceeds its publication byte ceiling.
    BundleTooLarge {
        /// Bundle byte count.
        bytes: usize,
        /// Publication ceiling for a bundle.
        limit: usize,
    },
    /// An exact payload read, copied or checked during generation exceeded the generation-time
    /// reader bounds.
    ReaderBoundsExceeded,
    /// The claim map could not be serialized.
    ClaimMapSerialization,
    /// A location or coverage-probe source map could not be serialized.
    LocationMapSerialization,
    /// A previously validated lowering plan violated an internal render invariant.
    InvalidPlanState,
    /// A Contract Runtime `#[non_exhaustive]` enum yielded a variant this
    /// generator's own exhaustive match does not know.
    UnknownRuntimeVariant {
        /// The RT enum's name, e.g. `"IntegerDomain"`.
        enum_name: &'static str,
    },
    /// The Kani-harness inputs could not reconstruct their reader or acquisition owner.
    KaniInputRefused(Box<crate::oracle::function::kani_harness::KaniHarnessInputRefusal>),
    /// The Kani-harness inputs could not be serialized into the emitted crate.
    KaniInputSerialization,
    /// The emitted host decoder cannot read the serialized harness inputs.
    KaniInputDecoding,
    /// The Kani-harness entry's strict read of the retained package bytes refused them.
    KaniReaderRefused(Box<filament_contract_model::CheckedPackageRefusal>),
    /// The Kani-harness entry's strict read of the retained package bytes hit a caller limit.
    KaniReaderIncomplete(Box<filament_contract_model::CheckedPackageIncomplete>),
    /// The Kani-harness entry's strict reader could not read its operation catalog.
    KaniReaderCatalogUnavailable(Box<filament_contract_model::CatalogReadError>),
    /// The Kani-harness entry's strict read of the retained package bytes stopped without a verdict: cancellation, a value limit, a storage bound or an allocation failure.
    KaniReaderStopped(filament_exact::Stop),
    /// Acquisition, selection, nominal-declaration reading or prepared-function
    /// construction refused on the Kani-harness entry's genuine owner path.
    KaniOwnerPathRefused {
        /// The stable category of the owner-path failure.
        code: crate::oracle::function::owner_path::CheckedFunctionErrorCode,
    },
    /// The requested function's body, name or source index is outside what the Kani harness can
    /// drive; no harness is emitted.
    KaniUnsupportedBody {
        /// Which of the three supported-shape checks failed.
        reason: KaniUnsupportedReason,
    },
    /// The requested function's selected body is a nested call, which is outside the
    /// Kani obligation; no harness, data or differential is emitted for it.
    KaniNestedCallBody {
        /// The requested function node.
        function: filament_contract_model::CheckedNodeId,
    },
}

/// Why the Kani harness cannot drive a requested function.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KaniUnsupportedReason {
    /// The body is not a two-operand supported integer scalar operator or equality.
    BodyShape,
    /// Composite equality has no fieldwise equality proof against Exact yet.
    CompositeEqualityProofUnavailable,
    /// The function's qualified name does not have exactly one segment.
    QualifiedName,
    /// The function has no body index in the package's source order.
    SourceIndex,
}

impl OracleGenerationError {
    /// The refusal for a variant of the Contract Runtime enum `enum_name`
    /// that a closed generator match does not know. Every catch-all arm over
    /// an RT `#[non_exhaustive]` enum returns this instead of panicking.
    pub const fn unknown_variant(enum_name: &'static str) -> Self {
        Self::UnknownRuntimeVariant { enum_name }
    }
}
