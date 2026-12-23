//! Integrated bounded-Kani corpus generation over Contract IR's validated finite ABI.
//!
//! CG owns the finite graph lowerer. This module owns the codegen-side
//! vertical slice: once one lowering is admitted, it renders the corpus roles (oracle, strategy,
//! Kani harness, FSL source and dependency, and proof-dependency graph) from the same profile
//! selection, finite input, and declared proof-dependency census. A non-success outcome returns before any role is
//! emitted.

use std::{collections::BTreeSet, error::Error, fmt, fmt::Write as _};

use filament_canonical::FixedShape;
use filament_contract_ir::kani::{
    DispatchIndex, FiniteInput, FiniteObject, FiniteReference, KaniOutcome, KaniProfile,
    ProfileSelection, ValidatedFiniteInput,
};
use filament_contract_model::std001_code;
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};

use crate::{
    core::identity::HarnessSymbol,
    core::{
        artifact::Artifact,
        canonical::{
            artifact_json, content_digest, owner_input_value, preimage_shape_changed,
            preimage_value, DigestError,
        },
    },
    kani::census::{
        dependency_readiness, normalize_dependencies, ProofDependencyEdge, ProofDependencyKind,
        ProofDependencyRequest, ProofReadiness,
    },
    kani::generate::census_validation::validate_dependencies,
    kani::generate::lower::finite_reference_graphs::{
        prepare_finite_graph_reaches, GraphLowering, GraphRequest,
    },
};

/// Stable schema identity for [`CorpusProofDependencyGraph`].
///
/// This corpus schema carries only the fields that
/// [`generate_bounded_kani_corpus_case`] actually derives, separate from retired bundle output.
pub const CORPUS_PROOF_GRAPH_SCHEMA: &str = "filament.kani-corpus-proof-graph/v1";

/// One semantic family represented in the bounded corpus.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BoundedCorpusFamily {
    /// Identity-preserving positive-length reachability.
    FiniteReferenceGraph,
}

impl BoundedCorpusFamily {
    const fn construct(self) -> &'static str {
        match self {
            Self::FiniteReferenceGraph => "finite-reference-graph",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::FiniteReferenceGraph => "graph",
        }
    }
}

/// One exact semantic request selected for corpus generation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BoundedCorpusRequest {
    /// A finite positive-length reachability query.
    Graph(GraphRequest),
}

impl BoundedCorpusRequest {
    const fn family(&self) -> BoundedCorpusFamily {
        match self {
            Self::Graph(_) => BoundedCorpusFamily::FiniteReferenceGraph,
        }
    }

    fn source_id(&self) -> &str {
        match self {
            Self::Graph(request) => &request.source_id,
        }
    }
}

/// Deterministic generated artifacts for one admitted finite corpus case.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BoundedCorpusArtifacts {
    /// Boolean executable oracle artifact.
    pub oracle: Artifact,
    /// Finite, directly shaped strategy artifact.
    pub strategy: Artifact,
    /// Kani harness artifact with no input-erasing assumptions.
    pub kani_harness: Artifact,
    /// Real FSL source for this exact finite case; replay compiles these bytes through
    /// `filament_codegen_core::core::fsl_replay::call_site` rather than supplying a copied package.
    pub fsl_source: Artifact,
    /// The locked FSL library source imported by `fsl_source` for this case.
    pub fsl_dependency: Artifact,
    /// Deterministic corpus-scoped proof-dependency graph for this case
    /// ([`CORPUS_PROOF_GRAPH_SCHEMA`]).
    pub proof_graph: Artifact,
}

/// Deterministic, corpus-scoped proof-dependency graph for one bounded-Kani corpus case.
///
/// Carries only what [`generate_bounded_kani_corpus_case`] actually derives: the case's own
/// `#[kani::proof]` symbol, its semantic family/construct, its case name (the same name its
/// sibling artifact paths carry), the derived readiness, and the sorted declared
/// dependency census. Its schema identity is [`CORPUS_PROOF_GRAPH_SCHEMA`].
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CorpusProofDependencyGraph {
    /// Required resource ceilings of this concrete-case proof.
    pub ceilings: crate::kani::identity::ProofCeilings,
    /// Stable graph schema identity ([`CORPUS_PROOF_GRAPH_SCHEMA`]).
    pub schema_version: String,
    /// The corpus case's own `#[kani::proof]` symbol; identical to the suffix-bearing function
    /// name in [`BoundedCorpusArtifacts::kani_harness`].
    pub proof_id: String,
    /// Semantic family label (`graph`).
    pub family: String,
    /// Contract IR construct name this case lowers (`finite-reference-graph`).
    pub construct: String,
    /// The corpus case's name, `{family}_{digest}`; the same name its artifact paths carry.
    pub identity: String,
    /// Derived dependency readiness; this generator never executes or classifies a proof.
    pub readiness: ProofReadiness,
    /// Sorted complete declared dependency census.
    pub dependencies: Vec<ProofDependencyEdge>,
}

impl crate::core::canonical::ArtifactJsonRecord for CorpusProofDependencyGraph {}

/// Stable reason a bounded corpus artifact could not be rendered.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CorpusRenderErrorCode {
    /// The proof dependency graph could not be projected or encoded.
    ProofGraphSerialization,
}

/// A typed failure while rendering corpus artifacts.
#[derive(Debug, thiserror::Error)]
#[error("bounded corpus artifact rendering failed ({code:?}): {source}")]
pub struct CorpusRenderError {
    code: CorpusRenderErrorCode,
    #[source]
    source: crate::core::canonical::ArtifactJsonError,
}

impl CorpusRenderError {
    /// Stable category for this rendering failure.
    #[must_use]
    pub const fn code(&self) -> CorpusRenderErrorCode {
        self.code
    }
}

/// A corpus generation refusal and its typed cause, when one exists.
pub struct CorpusGenerationError(CorpusFailure);

enum CorpusFailure {
    Plain(KaniOutcome),
    Sourced(Box<SourcedOutcome<dyn Error + Send + Sync>>),
}

// Keep ordinary refusals inline. With a cause, the outcome shares the
// cause's one allocation. Only the final field is type-erased.
struct SourcedOutcome<E: ?Sized> {
    outcome: KaniOutcome,
    source: E,
}

impl CorpusGenerationError {
    /// The unchanged machine-readable refusal outcome.
    #[must_use]
    #[implements("FR-015-AC-124")]
    pub const fn outcome(&self) -> &KaniOutcome {
        match &self.0 {
            CorpusFailure::Plain(outcome) => outcome,
            CorpusFailure::Sourced(failure) => &failure.outcome,
        }
    }

    #[implements("FR-015-AC-124")]
    fn with_source<E>(outcome: KaniOutcome, source: E) -> Self
    where
        E: Error + Send + Sync + 'static,
    {
        Self(CorpusFailure::Sourced(Box::new(SourcedOutcome {
            outcome,
            source,
        })))
    }
}

impl From<KaniOutcome> for CorpusGenerationError {
    #[implements("FR-015-AC-124")]
    fn from(outcome: KaniOutcome) -> Self {
        Self(CorpusFailure::Plain(outcome))
    }
}

impl Error for CorpusGenerationError {
    #[implements("FR-015-AC-124")]
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match &self.0 {
            CorpusFailure::Plain(_) => None,
            CorpusFailure::Sourced(failure) => Some(&failure.source),
        }
    }
}

impl fmt::Debug for CorpusGenerationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CorpusGenerationError")
            .field("outcome", self.outcome())
            .field("source", &self.source())
            .finish()
    }
}

impl fmt::Display for CorpusGenerationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "bounded corpus generation refused: {:?}", self.outcome())
    }
}

#[implements("FR-015-AC-124")]
fn corpus_render_refusal(
    source: CorpusRenderError,
    request_source_id: &str,
    revision: &str,
) -> CorpusGenerationError {
    CorpusGenerationError::with_source(
        KaniOutcome::refused(
            std001_code!("kani_corpus_serialization_failed"),
            request_source_id,
            revision,
        ),
        source,
    )
}

/// Registry of the corpus case identities emitted into one output tree.
///
/// A case's identity is the SHA-256 of its canonical request content: the
/// request, the finite input it is evaluated over, the profile selection, and the normalized
/// proof-dependency census. Every emitted artifact path is `corpus/{family}_{identity}.*`, so the
/// same content always lands on the same files and two distinct cases never share one, whatever
/// the emission order. Callers generating more than one case into the same output tree share one
/// registry; a case whose identity it already holds is refused as
/// `kani_corpus_identity_collision` rather than emitted again. The identity is recorded only once
/// every fallible step of [`generate_bounded_kani_corpus_case`] has succeeded, so a refused case
/// never claims one.
#[derive(Debug, Default)]
pub struct EmittedCorpusIdentities(BTreeSet<String>);

impl EmittedCorpusIdentities {
    /// Starts an empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records `identity`; `false` when it was already held.
    fn claim(&mut self, identity: &str) -> bool {
        self.0.insert(identity.to_owned())
    }
}

/// The canonical content one corpus case is identified by.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CaseIdentity<'a> {
    ceilings: crate::kani::identity::ProofCeilings,
    construct: &'static str,
    profile: &'a ProfileSelection,
    input: serde_json::Value,
    request: RequestIdentity<'a>,
    dependencies: &'a [ProofDependencyEdge],
}

/// Every field of a [`BoundedCorpusRequest`], including those the rendered oracle does not read.
#[derive(Serialize, FixedShape)]
#[serde(rename_all = "camelCase")]
enum RequestIdentity<'a> {
    Graph {
        source_id: &'a str,
        start_id: &'a str,
        target_id: &'a str,
        field_id: &'a str,
        max_expansions: usize,
    },
}

impl<'a> From<&'a BoundedCorpusRequest> for RequestIdentity<'a> {
    // Each request struct is destructured without `..`, so a field added to one is a compile
    // error here rather than a field silently left out of the identity.
    fn from(request: &'a BoundedCorpusRequest) -> Self {
        match request {
            BoundedCorpusRequest::Graph(request) => {
                let GraphRequest {
                    source_id,
                    start_id,
                    target_id,
                    field_id,
                    max_expansions,
                } = request;
                Self::Graph {
                    source_id,
                    start_id,
                    target_id,
                    field_id,
                    max_expansions: *max_expansions,
                }
            }
        }
    }
}

/// Starts from the owning finite-input serializer. The case-name contract retains three
/// camelCase key names and normalizes the two collections whose offered order does not affect
/// the rendered graph. All values come from the original input serializer or its typed members.
fn normalized_input_value(input: &FiniteInput) -> Result<serde_json::Value, DigestError> {
    let mut value = owner_input_value(input)?;
    let root = value
        .as_object_mut()
        .ok_or_else(|| preimage_shape_changed("finite input is not an object"))?;

    // The case-name preimage predates the owning input wire names for these three fields.
    // Retain its committed camelCase keys while taking each value from the owner serializer.
    for (source, identity) in [
        ("input_bytes", "inputBytes"),
        ("model_id", "modelId"),
        ("source_id", "sourceId"),
    ] {
        if root.contains_key(identity) {
            return Err(preimage_shape_changed(
                "finite input has a conflicting case-identity key",
            ));
        }
        let field = root
            .remove(source)
            .ok_or_else(|| preimage_shape_changed("finite input identity field is absent"))?;
        root.insert(identity.to_owned(), field);
    }

    let objects_slot = root
        .get_mut("objects")
        .filter(|slot| slot.is_array())
        .ok_or_else(|| {
            preimage_shape_changed("finite input objects field is absent or not an array")
        })?;
    let mut objects: Vec<_> = input
        .objects
        .iter()
        .map(|object| {
            let FiniteObject {
                identity,
                type_id,
                snapshot_id,
            } = object;
            (identity.as_str(), type_id.as_str(), snapshot_id.as_str())
        })
        .collect();
    objects.sort_unstable();
    *objects_slot = preimage_value(&objects)?;

    let references_slot = root
        .get_mut("references")
        .filter(|slot| slot.is_array())
        .ok_or_else(|| {
            preimage_shape_changed("finite input references field is absent or not an array")
        })?;
    let mut references: Vec<_> = input
        .references
        .iter()
        .map(|reference| {
            let FiniteReference {
                source_id,
                field_id,
                target_id,
            } = reference;
            (source_id.as_str(), field_id.as_str(), target_id.as_str())
        })
        .collect();
    references.sort_unstable();
    *references_slot = preimage_value(&references)?;
    Ok(value)
}

impl CaseIdentity<'_> {
    /// Lowercase hex SHA-256 over this content's RFC 8785 bytes, without a newline.
    fn digest(&self) -> Result<String, DigestError> {
        let digest = content_digest(&preimage_value(self)?)?;
        Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
    }
}

/// Predicted result of one generated corpus assertion, before a Kani run.
///
/// This is deliberately distinct from Contract IR's run outcome: a caller cannot
/// pass this value to the public terminal mapper as an observed proof.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BoundedCorpusExpectation {
    assertion_holds: bool,
    source_id: String,
    context: String,
}

impl BoundedCorpusExpectation {
    /// Whether the finite oracle predicts the generated assertion will hold.
    #[must_use]
    pub const fn expected_assertion_holds(&self) -> bool {
        self.assertion_holds
    }

    /// Predicted SUCCESS checks for this harness's one assertion, never an observed run count.
    #[must_use]
    pub const fn expected_success_checks(&self) -> usize {
        if self.assertion_holds {
            1
        } else {
            0
        }
    }

    /// Source identity of the finite request that formed the expectation.
    #[must_use]
    pub fn source_id(&self) -> &str {
        &self.source_id
    }

    /// Revision of the selected profile that formed the expectation.
    #[must_use]
    pub fn context(&self) -> &str {
        &self.context
    }
}

/// Complete codegen result for one supported corpus case.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BoundedCorpusCase {
    /// Semantic family selected before lowering.
    pub family: BoundedCorpusFamily,
    /// Finite oracle prediction, distinct from a run-authenticated Kani outcome.
    pub expectation: BoundedCorpusExpectation,
    /// The exact Kani symbol whose playback is joined to this case's FSL source.
    pub harness_symbol: HarnessSymbol,
    /// Generated roles derived from the same profile and finite input selection.
    pub artifacts: BoundedCorpusArtifacts,
}

/// Generates the complete codegen corpus case from one already validated Contract IR input.
///
/// A refusal is the original typed non-Boolean [`KaniOutcome`], constructed through
/// Contract IR's infallible per-kind constructors with the selected source and context.
///
/// Contract IR validates the finite population; CG checks profile/dispatch and lowers semantics first.
/// Consequently a refused, invalid, incomplete, or exhausted case returns its original typed
/// outcome and this function emits no artifact.  Generated Kani source uses a concrete case and
/// intentionally contains no `kani::assume` call.
///
/// `dependencies` is the caller-declared proof-dependency census for this exact case. It is
/// validated by `crate::kani::generate::census_validation::validate_dependencies`,
/// plus a Required-only rule this corpus adds on top: the corpus's generated harnesses are
/// self-contained by construction (literal operands/edges baked in at generation time, no external
/// call, no `// proof-dependency-site:` marker, no `kani::assume`, no `#[kani::stub]`), so any
/// declared `Assumed` or `Stubbed` edge is refused rather than accepted and fabricated a
/// `sourceSite` pointing at a marker/assume/stub this generator never renders (ir#80 review finding
/// F1). A valid census is retained in full as the case's own
/// [`BoundedCorpusArtifacts::proof_graph`] artifact. An empty census is the ordinary case and
/// yields a `Ready` [`ProofReadiness`]; an invalid census -- an empty or duplicate declared
/// identity, an inconsistent kind/state/path combination, or any non-`Required` kind -- returns a
/// typed `InvalidInput` `kani_corpus_dependency_invalid` result before any artifact is emitted.
///
/// The case is named from its canonical content digest ([`EmittedCorpusIdentities`]), so identical
/// requests name identical artifacts and distinct requests never share a path. `emitted` records
/// that identity only after every other fallible step has succeeded; a case whose identity it
/// already holds returns `InvalidInput` `kani_corpus_identity_collision` and emits nothing. A failure
/// to serialize the case's proof-dependency graph returns `Refused`
/// `kani_corpus_serialization_failed`, emits nothing and records no identity.
#[implements("FR-015-AC-124")]
pub fn generate_bounded_kani_corpus_case(
    ceilings: crate::kani::identity::ProofCeilings,
    profile: &KaniProfile,
    dispatch: &DispatchIndex,
    input: &ValidatedFiniteInput,
    request: BoundedCorpusRequest,
    dependencies: &[ProofDependencyRequest<'_>],
    emitted: &mut EmittedCorpusIdentities,
) -> Result<BoundedCorpusCase, CorpusGenerationError> {
    if profile.selection() != &input.input().profile {
        return Err(KaniOutcome::invalid_input(
            std001_code!("kani_profile_input_mismatch"),
            request.source_id(),
            profile.selection().revision.clone(),
        )
        .into());
    }
    let family = request.family();
    let request_source_id = request.source_id().to_owned();
    let revision = profile.selection().revision.clone();
    // The declared census is validated, and its normalized/sorted form is fixed, before any
    // lowering begins: an invalid census is refused before the generator does any semantic work,
    // and the single normalized form computed here is the one the emitted proof-dependency-graph
    // artifact (`render_artifacts`) carries.
    //
    // Validation is two layers. First, the shared rules (`validate_dependencies`)
    // -- non-empty and unique declared identities, and a closed kind/state/path shape per entry.
    // Second, this corpus's own Required-only rule (ir#80 review finding F1): the corpus's
    // generated harnesses are self-contained by construction -- rendering no
    // `// proof-dependency-site:` marker, no `kani::assume`, and no `#[kani::stub]` -- so an
    // `Assumed` or `Stubbed` declared edge would fabricate an `assumption:<id>`/`stub:<id>`
    // `sourceSite` pointing at a marker this generator never emits. Both layers report the
    // identical typed refusal below, since a caller cannot act differently on either failure.
    //
    // `validate_dependencies`'s second argument is the "root proof id" a dependency must not name
    // itself; passing `request_source_id` here would spuriously refuse a legitimate dependency
    // whose declared proof id happens to equal the request's own source id, even though a real
    // self-dependency cannot occur -- this corpus case's own harness symbol is named from its
    // content digest, which is claimed only after this census is accepted. The empty string is passed
    // instead: `validate_dependencies` requires every declared proof id to be non-empty, so `""`
    // can never equal a legitimate one and the self-dependency check can never spuriously fire
    // (ir#80 review finding F5).
    let declared_dependencies_invalid = dependencies
        .iter()
        .any(|dependency| dependency.kind != ProofDependencyKind::Required)
        || validate_dependencies(dependencies, "").is_err();
    if declared_dependencies_invalid {
        // The failing diagnostic's own `path` (which census index) and `message` (which rule) are
        // not carried into this refusal: `KaniOutcome::invalid_input`'s `source_id`/`context` fields
        // already carry `request_source_id`/`revision` -- the request's own identity, not the
        // census's -- and folding diagnostic detail into either would conflate two different
        // things this outcome identifies. A caller that needs the failing census index re-runs
        // `validate_dependencies` directly over the same census for the full
        // diagnostic list (ir#80 review finding F7).
        return Err(KaniOutcome::invalid_input(
            std001_code!("kani_corpus_dependency_invalid"),
            request_source_id,
            revision,
        )
        .into());
    }
    let normalized_dependencies = normalize_dependencies(dependencies);
    // Computed before lowering consumes the request; recorded only after lowering succeeds.
    let input_identity = normalized_input_value(input.input()).map_err(|source| {
        CorpusGenerationError::with_source(
            KaniOutcome::invalid_input(
                std001_code!("kani_corpus_identity_unencodable"),
                request_source_id.clone(),
                revision.clone(),
            ),
            source,
        )
    })?;
    let identity = CaseIdentity {
        ceilings,
        construct: family.construct(),
        profile: profile.selection(),
        input: input_identity,
        request: RequestIdentity::from(&request),
        dependencies: &normalized_dependencies,
    }
    .digest()
    .map_err(|source| {
        CorpusGenerationError::with_source(
            KaniOutcome::invalid_input(
                std001_code!("kani_corpus_identity_unencodable"),
                request_source_id.clone(),
                revision.clone(),
            ),
            source,
        )
    })?;
    let (value, oracle_body, fsl_body) = match request {
        BoundedCorpusRequest::Graph(request) => {
            let lowered = prepare_finite_graph_reaches(profile, dispatch, input, request)?;
            let fsl_body = render_graph_qsl(&lowered, input).ok_or_else(|| {
                KaniOutcome::refused(
                    std001_code!("kani_corpus_serialization_failed"),
                    request_source_id.clone(),
                    revision.clone(),
                )
            })?;
            (
                lowered.reachable,
                render_graph_oracle(&lowered, input),
                fsl_body,
            )
        }
    };
    let expectation = BoundedCorpusExpectation {
        assertion_holds: value,
        source_id: request_source_id.clone(),
        context: profile.selection().revision.clone(),
    };
    // Rendered before the identity is claimed, so a refused rendering records nothing.
    let name = format!("{}_{identity}", family.label());
    let harness_symbol =
        HarnessSymbol::try_from(format!("corpus_case_{name}")).map_err(|source| {
            CorpusGenerationError::with_source(
                KaniOutcome::refused(
                    std001_code!("kani_corpus_serialization_failed"),
                    request_source_id.clone(),
                    revision.clone(),
                ),
                source,
            )
        })?;
    let artifacts = render_artifacts(
        ceilings,
        family,
        &name,
        value,
        &oracle_body,
        &fsl_body,
        &normalized_dependencies,
    )
    .map_err(|source| corpus_render_refusal(source, &request_source_id, &revision))?;
    if !emitted.claim(&identity) {
        return Err(KaniOutcome::invalid_input(
            std001_code!("kani_corpus_identity_collision"),
            request_source_id,
            revision,
        )
        .into());
    }
    Ok(BoundedCorpusCase {
        family,
        expectation,
        harness_symbol,
        artifacts,
    })
}

fn render_graph_qsl(lowered: &GraphLowering, input: &ValidatedFiniteInput) -> Option<String> {
    let mut objects = input
        .input()
        .objects
        .iter()
        .map(|object| object.identity.as_str())
        .collect::<Vec<_>>();
    objects.sort_unstable();
    let indices = objects
        .iter()
        .enumerate()
        .map(|(index, identity)| (*identity, index))
        .collect::<std::collections::BTreeMap<_, _>>();
    let edges = input
        .input()
        .references
        .iter()
        .filter(|edge| edge.field_id == lowered.request.field_id)
        .map(|edge| {
            Some((
                *indices.get(edge.source_id.as_str())?,
                *indices.get(edge.target_id.as_str())?,
            ))
        })
        .collect::<Option<BTreeSet<_>>>()?;
    let vertices = objects.len();
    let adjacency = default_if_empty(
        edges
            .iter()
            .map(|(source, target)| format!("(from_vertex = {source} and to_vertex = {target})"))
            .collect::<Vec<_>>()
            .join(" or "),
        "false",
    );
    let target = *indices.get(lowered.request.target_id.as_str())?;
    let reachability = default_if_empty(
        lowered
            .expanded
            .iter()
            .map(|identity| {
                Some(format!(
                    "edge({}, {target})",
                    indices.get(identity.as_str())?
                ))
            })
            .collect::<Option<Vec<_>>>()?
            .join(" or "),
        "false",
    );
    Some(format!(
        "function edge using v(from_vertex: Int[0, {last}], to_vertex: Int[0, {last}]): Boolean pure {{ {adjacency} }}\n\
         function corpus_case using v(enabled: Boolean): Boolean pure {{ enabled and ({reachability}) }}",
        last = vertices.saturating_sub(1),
    ))
}

fn default_if_empty(expression: String, fallback: &str) -> String {
    if expression.is_empty() {
        fallback.to_owned()
    } else {
        expression
    }
}

fn render_graph_oracle(lowered: &GraphLowering, input: &ValidatedFiniteInput) -> String {
    let mut edges = input
        .input()
        .references
        .iter()
        .filter(|edge| edge.field_id == lowered.request.field_id)
        .collect::<Vec<_>>();
    // Sort the identities before formatting their Rust literals: Debug escaping changes their
    // lexical order (for example, `a\n` sorts before `a0` as an identity, but after it escaped).
    edges.sort_by(|left, right| {
        left.source_id
            .cmp(&right.source_id)
            .then_with(|| left.target_id.cmp(&right.target_id))
    });
    let edges = edges
        .into_iter()
        .map(|edge| format!("({:?}, {:?})", edge.source_id, edge.target_id))
        .collect::<Vec<_>>();
    format!(
        "{{ let edges: &[(&str, &str)] = &[{}]; let mut visited: Vec<&str> = Vec::new(); \
         let mut frontier = vec![{:?}]; while let Some(current) = frontier.pop() {{ \
         if visited.iter().any(|known| *known == current) {{ continue; }} \
         if visited.len() == {} {{ return false; }} visited.push(current); \
         for (source, target) in edges.iter().rev() {{ if *source == current {{ \
         if *target == {:?} {{ return true; }} frontier.push(*target); }} }} }} false }}",
        edges.join(", "),
        lowered.request.start_id,
        lowered.request.max_expansions,
        lowered.request.target_id,
    )
}

/// Renders one corpus case's artifacts, all named from the case's `name`. The only failure is the
/// serialization of the proof-dependency graph, which [`generate_bounded_kani_corpus_case`]
/// refuses as `kani_corpus_serialization_failed`.
///
/// `dependencies` is the already-validated, already-normalized declared census (see
/// [`normalize_dependencies`]).
fn render_artifacts(
    ceilings: crate::kani::identity::ProofCeilings,
    family: BoundedCorpusFamily,
    name: &str,
    value: bool,
    oracle_body: &str,
    fsl_body: &str,
    dependencies: &[ProofDependencyEdge],
) -> Result<BoundedCorpusArtifacts, CorpusRenderError> {
    let label = family.label();
    let value_literal = if value { "true" } else { "false" };
    let mut oracle = String::new();
    let _ = writeln!(oracle, "// Generated bounded-Kani {label} oracle: {name}");
    let _ = writeln!(oracle, "pub fn corpus_oracle() -> bool {{ {oracle_body} }}");
    let mut strategy = String::new();
    let _ = writeln!(strategy, "// Generated finite strategy: {name}");
    let _ = writeln!(strategy, "pub const CORPUS_CASE: bool = {value_literal};");
    // The proof symbol carries the same case name the artifact paths carry, so two cases never
    // declare one `#[kani::proof]` symbol. The identical string is `proof_graph.proof_id` below,
    // so the graph names the exact symbol it describes.
    let proof_id = format!("corpus_case_{name}");
    let mut harness = String::new();
    let _ = writeln!(harness, "// Generated Kani harness: {name}");
    let _ = writeln!(harness, "#[kani::proof]");
    let _ = writeln!(harness, "fn {proof_id}() {{");
    let _ = writeln!(harness, "    assert!(corpus_oracle());");
    let _ = writeln!(
        harness,
        "    kani::cover!(true, \"the harness runs to its end past the oracle assertion\");"
    );
    let _ = writeln!(harness, "}}");
    let oracle = crate::core::provenance::with_rust_header(oracle, [name]);
    let strategy = crate::core::provenance::with_rust_header(strategy, [name]);
    let harness = crate::core::provenance::with_rust_header(harness, [name]);
    let proof_graph_value = CorpusProofDependencyGraph {
        ceilings,
        schema_version: CORPUS_PROOF_GRAPH_SCHEMA.to_owned(),
        proof_id,
        family: label.to_owned(),
        construct: family.construct().to_owned(),
        identity: name.to_owned(),
        readiness: dependency_readiness(dependencies),
        dependencies: dependencies.to_vec(),
    };
    let proof_graph_contents =
        artifact_json(&proof_graph_value).map_err(|source| CorpusRenderError {
            code: CorpusRenderErrorCode::ProofGraphSerialization,
            source,
        })?;
    let fsl_source = String::from(
        "language \"ix:native\" edition \"1-draft\";\n\
         profile v = \"filament.value.complete/v1\";\n\
         import \"ir-453/corpus-dependency\" as d;\n\
         function corpus_case using v(): Boolean pure { d::corpus_case(true) }\n",
    );
    let fsl_functions = if fsl_body.starts_with("function edge ") {
        fsl_body.to_owned()
    } else {
        format!(
            "function corpus_case using v(enabled: Boolean): Boolean pure {{ enabled and ({fsl_body}) }}"
        )
    };
    let fsl_dependency = format!(
        "language \"ix:native\" edition \"1-draft\";\n\
         profile v = \"filament.value.complete/v1\";\n\
         {fsl_functions}\n"
    );
    Ok(BoundedCorpusArtifacts {
        oracle: Artifact::new(format!("corpus/{name}.oracle.rs"), oracle),
        strategy: Artifact::new(format!("corpus/{name}.strategy.rs"), strategy),
        kani_harness: Artifact::new(format!("corpus/{name}.kani.rs"), harness),
        fsl_source: Artifact::new(format!("corpus/{name}.fsl"), fsl_source),
        fsl_dependency: Artifact::new(format!("corpus/{name}.dependency.fsl"), fsl_dependency),
        proof_graph: Artifact::new(
            format!("corpus/{name}.proof-graph.json"),
            proof_graph_contents,
        ),
    })
}

#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub mod test_support {
    use super::{
        generate_bounded_kani_corpus_case, BoundedCorpusRequest, EmittedCorpusIdentities,
        GraphRequest,
    };
    use crate::kani::{census::ProofDependencyRequest, identity::ProofCeilings};
    use filament_contract_ir::kani::{
        CapabilityDisposition, CapabilityEntry, DispatchIndex, FiniteInput, FiniteObject,
        FiniteReference, KaniProfile, ModuleDescriptor, PopulationCompleteness, ProfileSelection,
        ResourceBounds, SemanticFamily,
    };

    pub(super) type Fixture = (
        KaniProfile,
        DispatchIndex,
        filament_contract_ir::kani::ValidatedFiniteInput,
    );

    pub fn false_cases() -> Vec<super::BoundedCorpusCase> {
        cases_for([("source", "b", "a"), ("other-source", "b", "b")])
    }

    pub fn true_false_cases() -> Vec<super::BoundedCorpusCase> {
        cases_for([("source", "a", "b"), ("source", "b", "a")])
    }

    fn cases_for<const N: usize>(cases: [(&str, &str, &str); N]) -> Vec<super::BoundedCorpusCase> {
        let fixture = fixture();
        cases
            .into_iter()
            .map(|(source, start, target)| {
                emit(
                    &fixture,
                    reach(source, start, target, "next", 2),
                    &[],
                    &mut EmittedCorpusIdentities::new(),
                )
                .unwrap()
            })
            .collect()
    }

    fn fixture() -> Fixture {
        fixture_with(|_| {}, |_| {})
    }

    fn fixture_with(
        edit_selection: impl FnOnce(&mut ProfileSelection),
        edit_input: impl FnOnce(&mut FiniteInput),
    ) -> Fixture {
        let mut selection = ProfileSelection {
            profile: "kani-bounded/1".to_owned(),
            revision: "r1".to_owned(),
            abi_revision: "abi".to_owned(),
        };
        edit_selection(&mut selection);
        let profile = KaniProfile::new(
            selection.clone(),
            vec![CapabilityEntry {
                construct: "finite-reference-graph".to_owned(),
                disposition: CapabilityDisposition::Supported {
                    module: "graphs".to_owned(),
                },
            }],
        )
        .unwrap();
        let dispatch = DispatchIndex::new(vec![ModuleDescriptor {
            module_id: "graphs".to_owned(),
            family: SemanticFamily::ObjectsReferencesGraphs,
            abi_revision: "abi".to_owned(),
            constructs: vec!["finite-reference-graph".to_owned()],
        }])
        .unwrap();
        let mut input = FiniteInput {
            model_id: "model".to_owned(),
            source_id: "source".to_owned(),
            profile: selection,
            completeness: PopulationCompleteness::Complete,
            bounds: ResourceBounds {
                max_objects: 2,
                max_references: 1,
                max_input_bytes: 2,
            },
            input_bytes: 1,
            objects: vec![
                FiniteObject {
                    identity: "a".to_owned(),
                    type_id: "node".to_owned(),
                    snapshot_id: "s".to_owned(),
                },
                FiniteObject {
                    identity: "b".to_owned(),
                    type_id: "node".to_owned(),
                    snapshot_id: "s".to_owned(),
                },
            ],
            references: vec![FiniteReference {
                source_id: "a".to_owned(),
                field_id: "next".to_owned(),
                target_id: "b".to_owned(),
            }],
        };
        edit_input(&mut input);
        let input = input.validate().unwrap();
        (profile, dispatch, input)
    }

    fn emit(
        fixture: &Fixture,
        request: BoundedCorpusRequest,
        dependencies: &[ProofDependencyRequest<'_>],
        emitted: &mut EmittedCorpusIdentities,
    ) -> Result<super::BoundedCorpusCase, super::CorpusGenerationError> {
        let (profile, dispatch, input) = fixture;
        generate_bounded_kani_corpus_case(
            ProofCeilings {
                memory_bytes: std::num::NonZeroU64::new(128 * 1024 * 1024).unwrap(),
                wall_clock: std::time::Duration::from_secs(30),
            },
            profile,
            dispatch,
            input,
            request,
            dependencies,
            emitted,
        )
    }

    fn reach(
        source_id: &str,
        start_id: &str,
        target_id: &str,
        field_id: &str,
        max_expansions: usize,
    ) -> BoundedCorpusRequest {
        BoundedCorpusRequest::Graph(GraphRequest {
            source_id: source_id.to_owned(),
            start_id: start_id.to_owned(),
            target_id: target_id.to_owned(),
            field_id: field_id.to_owned(),
            max_expansions,
        })
    }
}

#[cfg(test)]
pub mod tests {
    use filament_contract_ir::kani::{
        CapabilityDisposition, CapabilityEntry, DispatchIndex, FiniteInput, FiniteObject,
        FiniteReference, KaniOutcomeKind, KaniProfile, ModuleDescriptor, PopulationCompleteness,
        ProfileSelection, ResourceBounds, SemanticFamily,
    };
    use filament_contract_model::std001_code;
    use ix_trace_rs::trace;

    use super::test_support::Fixture;
    use super::{
        generate_bounded_kani_corpus_case, BoundedCorpusRequest, CorpusProofDependencyGraph,
        EmittedCorpusIdentities, GraphRequest, ProofReadiness, CORPUS_PROOF_GRAPH_SCHEMA,
    };
    use crate::kani::census::{ProofDependencyKind, ProofDependencyRequest, ProofDependencyState};

    type InputEdit = Box<dyn Fn(&mut FiniteInput)>;

    /// The finite corpus request remains a closed graph-only family after collection retirement.
    #[trace("FR-015-AC-110", "TC-023")]
    #[test]
    fn tc_023_retired_collection_corpus_leaves_only_the_graph_request() {
        let request = reach("source", "a", "b", "next", 2);
        let BoundedCorpusRequest::Graph(graph) = request;
        let case = emit(
            &fixture(),
            BoundedCorpusRequest::Graph(graph),
            &[],
            &mut EmittedCorpusIdentities::new(),
        )
        .expect("the remaining graph family emits");
        assert!(case
            .artifacts
            .kani_harness
            .path
            .starts_with("corpus/graph_"));
    }

    /// Each graph case retains source bytes that FSL compiles into the selected function
    /// used by replay. No case turns its generated verdict into a literal `ReplaySource::Input`.
    #[trace("TC-023")]
    #[test]
    fn tc_023_each_corpus_case_retains_its_fsl_source() {
        let (profile, dispatch, input) = fixture();
        let cases = vec![
            emit(
                &(profile.clone(), dispatch.clone(), input.clone()),
                BoundedCorpusRequest::Graph(GraphRequest {
                    source_id: "source".to_owned(),
                    start_id: "a".to_owned(),
                    target_id: "b".to_owned(),
                    field_id: "next".to_owned(),
                    max_expansions: 2,
                }),
                &[],
                &mut EmittedCorpusIdentities::new(),
            )
            .unwrap(),
            emit(
                &(profile.clone(), dispatch.clone(), input.clone()),
                BoundedCorpusRequest::Graph(GraphRequest {
                    source_id: "source".to_owned(),
                    start_id: "b".to_owned(),
                    target_id: "a".to_owned(),
                    field_id: "next".to_owned(),
                    max_expansions: 2,
                }),
                &[],
                &mut EmittedCorpusIdentities::new(),
            )
            .unwrap(),
        ];
        for case in &cases {
            let graph: CorpusProofDependencyGraph =
                serde_json::from_str(&case.artifacts.proof_graph.contents)
                    .expect("each case emits its proof graph");
            assert!(case
                .artifacts
                .fsl_source
                .contents
                .contains("function corpus_case"));
            assert_eq!(
                case.artifacts.fsl_source.path,
                format!("corpus/{}.fsl", graph.identity)
            );
            assert_eq!(
                case.artifacts.fsl_dependency.path,
                format!("corpus/{}.dependency.fsl", graph.identity)
            );
        }
        assert_ne!(
            cases[0].artifacts.fsl_source.path, cases[1].artifacts.fsl_source.path,
            "each case's FSL entry source carries its own identity"
        );
        assert_ne!(
            cases[0].artifacts.fsl_dependency, cases[1].artifacts.fsl_dependency,
            "each imported dependency carries the case's own semantic source"
        );
    }

    /// Owner serializers supply each value; the input projection
    /// retains three established key names and the two intentionally normalized populations.
    #[trace("TC-023")]
    #[test]
    fn tc_023_canonical_preimage_uses_owner_serializers() {
        let (profile, _, input) = fixture();
        let ceilings = crate::kani::test_support::proof_ceilings::proof_ceilings();
        let normalized = super::normalized_input_value(input.input()).unwrap();
        let owner = serde_json::to_value(input.input()).unwrap();
        for (field, value) in owner.as_object().unwrap() {
            let identity_field = match field.as_str() {
                "input_bytes" => "inputBytes",
                "model_id" => "modelId",
                "source_id" => "sourceId",
                "objects" | "references" => continue,
                other => other,
            };
            assert_eq!(normalized.get(identity_field), Some(value), "{field}");
        }
        assert!(normalized.get("input_bytes").is_none());
        assert!(normalized.get("model_id").is_none());
        assert!(normalized.get("source_id").is_none());
        assert_eq!(
            normalized["objects"],
            serde_json::json!([["a", "node", "s"], ["b", "node", "s"]])
        );
        assert_eq!(
            normalized["references"],
            serde_json::json!([["a", "next", "b"]])
        );
        let edge = crate::kani::census::ProofDependencyEdge {
            proof_id: "dependency".to_owned(),
            kind: ProofDependencyKind::Required,
            state: ProofDependencyState::Passed,
            source_site: None,
        };
        let dependencies = [edge];
        let request = reach("source", "a", "b", "next", 3);
        let identity = super::CaseIdentity {
            ceilings,
            construct: "finite-reference-graph",
            profile: profile.selection(),
            input: normalized,
            request: super::RequestIdentity::from(&request),
            dependencies: &dependencies,
        };
        let preimage = crate::core::canonical::preimage_value(&identity).unwrap();
        assert_eq!(
            preimage["ceilings"],
            serde_json::to_value(ceilings).unwrap()
        );
        assert_eq!(
            preimage["profile"],
            serde_json::to_value(profile.selection()).unwrap()
        );
        assert_eq!(
            preimage["dependencies"],
            serde_json::to_value(&dependencies).unwrap()
        );
    }

    /// The owning input's object maps may exceed the final case-name
    /// ceiling even though their normalized tuples fit. Admission is decided by the final bytes.
    #[trace("TC-023")]
    #[test]
    fn tc_023_compact_case_identity_fits_a_verbose_owner_input() {
        let fixture = fixture_with(
            |_| {},
            |input| {
                input.objects = (0..18_500)
                    .map(|index| FiniteObject {
                        identity: format!("{index:06}"),
                        type_id: "node".to_owned(),
                        snapshot_id: "s".to_owned(),
                    })
                    .collect();
                input.references.clear();
                input.bounds.max_objects = 18_500;
                input.bounds.max_references = 0;
                input.bounds.max_input_bytes = 2_000_000;
                input.input_bytes = 1_055_000;
            },
        );
        let owner = serde_json::to_vec(fixture.2.input()).unwrap();
        assert!(owner.len() > 1 << 20, "the old preflight would refuse");
        let normalized = super::normalized_input_value(fixture.2.input()).unwrap();
        assert!(
            serde_json::to_vec(&normalized).unwrap().len() < 1 << 20,
            "the compact identity input fits the final ceiling"
        );

        let request = reach("source", "000000", "000001", "next", 3);
        let admitted = emit(&fixture, request, &[], &mut EmittedCorpusIdentities::new())
            .expect("the compact identity admits the full graph case");
        assert!(!admitted.expectation.expected_assertion_holds());
        assert!(admitted
            .artifacts
            .kani_harness
            .path
            .starts_with("corpus/graph_"));
    }

    /// The caller supplies the dependency census, so it can offer a
    /// graph larger than one artifact. The counted preflight refuses before building a JSON tree.
    #[trace("TC-023", "FR-015-AC-124")]
    #[test]
    fn tc_023_large_dependency_graph_refuses_canonical_projection() {
        let dependencies = (0..20_000)
            .map(|index| crate::kani::census::ProofDependencyEdge {
                proof_id: format!("dep_{index:05}_{}", "x".repeat(1024)),
                kind: ProofDependencyKind::Required,
                state: ProofDependencyState::Passed,
                source_site: None,
            })
            .collect();
        let graph = CorpusProofDependencyGraph {
            ceilings: crate::kani::test_support::proof_ceilings::proof_ceilings(),
            schema_version: CORPUS_PROOF_GRAPH_SCHEMA.to_owned(),
            proof_id: "corpus_proof".to_owned(),
            family: "graph".to_owned(),
            construct: "finite-reference-graph".to_owned(),
            identity: "graph_case".to_owned(),
            readiness: ProofReadiness::Ready,
            dependencies,
        };
        let error = crate::core::canonical::artifact_json(&graph)
            .expect_err("the projection exceeds one artifact");
        assert!(matches!(
            error,
            crate::core::canonical::ArtifactJsonError::Projection(ref source)
                if source.is_io()
                    && source.to_string().contains("exceeds the artifact ceiling")
        ));
        let rendering = super::render_artifacts(
            graph.ceilings,
            super::BoundedCorpusFamily::FiniteReferenceGraph,
            "graph_case",
            true,
            "true",
            "true",
            &graph.dependencies,
        );
        let refusal =
            rendering.expect_err("real artifact rendering retains its serialization refusal");
        assert!(refusal.to_string().contains("exceeds the artifact ceiling"));
        let generation = super::corpus_render_refusal(refusal, "corpus_proof", "r1");
        assert_eq!(generation.outcome().kind(), KaniOutcomeKind::Refused);
        assert_eq!(generation.outcome().source_id(), "corpus_proof");
        assert_eq!(generation.outcome().context(), "r1");
        assert_eq!(generation.outcome().boolean_claim(), None);
        assert_eq!(
            generation.outcome().code(),
            std001_code!("kani_corpus_serialization_failed")
        );
        let source = std::error::Error::source(&generation)
            .expect("generation refusal retains its typed render cause");
        let render = source
            .downcast_ref::<super::CorpusRenderError>()
            .expect("generation source is the typed render failure");
        assert_eq!(
            render.code(),
            super::CorpusRenderErrorCode::ProofGraphSerialization
        );
        assert!(std::error::Error::source(render).is_some());
    }

    #[trace("FR-028-AC-1")]
    #[test]
    fn either_ceiling_changes_the_canonical_corpus_identity() {
        let (profile, dispatch, input) = fixture();
        let original = crate::kani::identity::ProofCeilings {
            memory_bytes: std::num::NonZeroU64::new(128 * 1024 * 1024).unwrap(),
            wall_clock: std::time::Duration::from_secs(30),
        };
        let generate = |ceilings| {
            generate_bounded_kani_corpus_case(
                ceilings,
                &profile,
                &dispatch,
                &input,
                reach("source", "a", "b", "next", 3),
                &[],
                &mut EmittedCorpusIdentities::new(),
            )
            .unwrap()
        };
        let baseline = generate(original);
        for ceilings in [
            crate::kani::identity::ProofCeilings {
                memory_bytes: std::num::NonZeroU64::new(64 * 1024 * 1024).unwrap(),
                ..original
            },
            crate::kani::identity::ProofCeilings {
                wall_clock: std::time::Duration::from_secs(15),
                ..original
            },
        ] {
            let changed = generate(ceilings);
            assert_ne!(
                baseline.artifacts.kani_harness.path,
                changed.artifacts.kani_harness.path
            );
            let graph: CorpusProofDependencyGraph =
                serde_json::from_str(&changed.artifacts.proof_graph.contents).unwrap();
            assert_eq!(graph.ceilings, ceilings);
        }
    }

    fn fixture() -> Fixture {
        fixture_with(|_| {}, |_| {})
    }

    /// The standard fixture with its profile selection and finite input edited before validation.
    fn fixture_with(
        edit_selection: impl FnOnce(&mut ProfileSelection),
        edit_input: impl FnOnce(&mut FiniteInput),
    ) -> Fixture {
        let mut selection = ProfileSelection {
            profile: "kani-bounded/1".to_owned(),
            revision: "r1".to_owned(),
            abi_revision: "abi".to_owned(),
        };
        edit_selection(&mut selection);
        let profile = KaniProfile::new(
            selection.clone(),
            vec![CapabilityEntry {
                construct: "finite-reference-graph".to_owned(),
                disposition: CapabilityDisposition::Supported {
                    module: "graphs".to_owned(),
                },
            }],
        )
        .unwrap();
        let dispatch = DispatchIndex::new(vec![ModuleDescriptor {
            module_id: "graphs".to_owned(),
            family: SemanticFamily::ObjectsReferencesGraphs,
            abi_revision: "abi".to_owned(),
            constructs: vec!["finite-reference-graph".to_owned()],
        }])
        .unwrap();
        let mut input = FiniteInput {
            model_id: "model".to_owned(),
            source_id: "source".to_owned(),
            profile: selection,
            completeness: PopulationCompleteness::Complete,
            bounds: ResourceBounds {
                max_objects: 2,
                max_references: 1,
                max_input_bytes: 2,
            },
            input_bytes: 1,
            objects: vec![
                FiniteObject {
                    identity: "a".to_owned(),
                    type_id: "node".to_owned(),
                    snapshot_id: "s".to_owned(),
                },
                FiniteObject {
                    identity: "b".to_owned(),
                    type_id: "node".to_owned(),
                    snapshot_id: "s".to_owned(),
                },
            ],
            references: vec![FiniteReference {
                source_id: "a".to_owned(),
                field_id: "next".to_owned(),
                target_id: "b".to_owned(),
            }],
        };
        edit_input(&mut input);
        let input = input.validate().unwrap();
        (profile, dispatch, input)
    }

    #[trace("TC-023")]
    #[test]
    fn tc_023_generates_deterministic_complete_graph_artifacts() {
        let (profile, dispatch, input) = fixture();
        let request = BoundedCorpusRequest::Graph(GraphRequest {
            source_id: "source".to_owned(),
            start_id: "a".to_owned(),
            target_id: "b".to_owned(),
            field_id: "next".to_owned(),
            max_expansions: 2,
        });
        // A fresh counter per call: an identical request yields identical output.
        let first = generate_bounded_kani_corpus_case(
            crate::kani::test_support::proof_ceilings::proof_ceilings(),
            &profile,
            &dispatch,
            &input,
            request.clone(),
            &[],
            &mut EmittedCorpusIdentities::new(),
        )
        .unwrap();
        let second = generate_bounded_kani_corpus_case(
            crate::kani::test_support::proof_ceilings::proof_ceilings(),
            &profile,
            &dispatch,
            &input,
            request,
            &[],
            &mut EmittedCorpusIdentities::new(),
        )
        .unwrap();
        assert_eq!(first, second);
        assert!(first.expectation.expected_assertion_holds());
        assert!(!first
            .artifacts
            .kani_harness
            .contents
            .contains("kani::assume"));
        let graph: CorpusProofDependencyGraph =
            serde_json::from_str(&first.artifacts.proof_graph.contents)
                .expect("the corpus proof-dependency graph must deserialize");
        assert_eq!(graph.schema_version, CORPUS_PROOF_GRAPH_SCHEMA);
        assert!(graph.dependencies.is_empty());
        assert_eq!(graph.readiness, ProofReadiness::Ready);
        assert_eq!(
            graph.proof_id,
            proof_symbol(&first.artifacts.kani_harness.contents),
            "the graph's proof id must equal the harness's own #[kani::proof] symbol"
        );
        syn::parse_file(&format!(
            "{}\n{}",
            first.artifacts.oracle.contents, first.artifacts.kani_harness.contents
        ))
        .expect("the generated oracle and Kani harness must be valid Rust syntax");
    }

    /// A declared `Required` dependency must actually reach the emitted graph, not be silently
    /// dropped (ir#80).
    #[trace("TC-023")]
    #[test]
    fn tc_023_declared_required_dependency_appears_in_the_graph() {
        let (profile, dispatch, input) = fixture();
        let dependency = ProofDependencyRequest {
            proof_id: "upstream-lemma",
            kind: ProofDependencyKind::Required,
            state: ProofDependencyState::Passed,
            original_path: None,
            replacement_path: None,
        };
        let with_dependency = generate_bounded_kani_corpus_case(
            crate::kani::test_support::proof_ceilings::proof_ceilings(),
            &profile,
            &dispatch,
            &input,
            reach("with-dependency", "a", "b", "next", 3),
            &[dependency],
            &mut EmittedCorpusIdentities::new(),
        )
        .unwrap();
        let graph: CorpusProofDependencyGraph =
            serde_json::from_str(&with_dependency.artifacts.proof_graph.contents)
                .expect("the corpus proof-dependency graph must deserialize");
        assert_eq!(graph.dependencies.len(), 1);
        assert_eq!(graph.dependencies[0].proof_id, "upstream-lemma");
        assert_eq!(graph.dependencies[0].kind, ProofDependencyKind::Required);
        assert_eq!(graph.dependencies[0].state, ProofDependencyState::Passed);
        assert_eq!(graph.dependencies[0].source_site, None);
        assert_eq!(graph.readiness, ProofReadiness::Ready);
    }

    /// A declared `Required` dependency whose state is not `Passed` makes the case `Incomplete`.
    #[trace("TC-023")]
    #[test]
    fn tc_023_missing_required_dependency_yields_incomplete_readiness() {
        let (profile, dispatch, input) = fixture();
        let dependency = ProofDependencyRequest {
            proof_id: "missing-lemma",
            kind: ProofDependencyKind::Required,
            state: ProofDependencyState::Missing,
            original_path: None,
            replacement_path: None,
        };
        let generated = generate_bounded_kani_corpus_case(
            crate::kani::test_support::proof_ceilings::proof_ceilings(),
            &profile,
            &dispatch,
            &input,
            reach("missing-dependency", "a", "b", "next", 3),
            &[dependency],
            &mut EmittedCorpusIdentities::new(),
        )
        .unwrap();
        let graph: CorpusProofDependencyGraph =
            serde_json::from_str(&generated.artifacts.proof_graph.contents)
                .expect("the corpus proof-dependency graph must deserialize");
        assert_eq!(graph.readiness, ProofReadiness::Incomplete);
    }

    /// A declared census with a duplicate proof identity is refused by the shared dependency
    /// rules, and the refusal claims no identity: the same request with a valid census is accepted.
    #[trace("TC-023")]
    #[test]
    fn tc_023_duplicate_dependency_identity_is_refused_and_claims_no_identity() {
        let (profile, dispatch, input) = fixture();
        let mut emitted = EmittedCorpusIdentities::new();
        let duplicate = ProofDependencyRequest {
            proof_id: "upstream-lemma",
            kind: ProofDependencyKind::Required,
            state: ProofDependencyState::Passed,
            original_path: None,
            replacement_path: None,
        };
        let error = generate_bounded_kani_corpus_case(
            crate::kani::test_support::proof_ceilings::proof_ceilings(),
            &profile,
            &dispatch,
            &input,
            reach("duplicate-census", "a", "b", "next", 3),
            &[duplicate, duplicate],
            &mut emitted,
        )
        .unwrap_err();
        assert_eq!(error.outcome().kind(), KaniOutcomeKind::InvalidInput);
        assert_eq!(
            error.outcome().code(),
            std001_code!("kani_corpus_dependency_invalid")
        );
        assert!(emitted.0.is_empty());
        let retry = generate_bounded_kani_corpus_case(
            crate::kani::test_support::proof_ceilings::proof_ceilings(),
            &profile,
            &dispatch,
            &input,
            reach("duplicate-census", "a", "b", "next", 3),
            &[],
            &mut emitted,
        )
        .unwrap();
        assert_eq!(
            retry.artifacts.oracle.path,
            format!("corpus/{}.oracle.rs", case_name(&retry))
        );
    }

    /// A finite input validated under another profile selection than the profile passed in is
    /// refused as `InvalidInput` `kani_profile_input_mismatch`, naming the request's source and
    /// the profile's own revision, before any artifact is emitted and without claiming an identity.
    #[trace("TC-023", "FR-015-AC-124")]
    #[test]
    fn tc_023_an_input_for_another_profile_selection_is_refused_before_any_artifact() {
        let (profile, dispatch, _) = fixture();
        let (_, _, other_input) =
            fixture_with(|selection| selection.revision = "r2".to_owned(), |_| {});
        let mut emitted = EmittedCorpusIdentities::new();
        let error = generate_bounded_kani_corpus_case(
            crate::kani::test_support::proof_ceilings::proof_ceilings(),
            &profile,
            &dispatch,
            &other_input,
            reach("mismatched-profile", "a", "b", "next", 3),
            &[],
            &mut emitted,
        )
        .unwrap_err();
        assert_eq!(error.outcome().kind(), KaniOutcomeKind::InvalidInput);
        assert_eq!(
            error.outcome().code(),
            std001_code!("kani_profile_input_mismatch")
        );
        assert_eq!(error.outcome().source_id(), "mismatched-profile");
        assert_eq!(error.outcome().context(), "r1");
        assert!(std::error::Error::source(&error).is_none());
        assert!(
            emitted.0.is_empty(),
            "the refused case must claim no identity in the registry"
        );
    }

    /// This corpus's generated harnesses render no `// proof-dependency-site:` marker, no
    /// `kani::assume`, and no `#[kani::stub]`, so a declared `Assumed` dependency must be refused
    /// (ir#80 review finding F1), claiming no identity.
    #[trace("TC-023")]
    #[test]
    fn tc_023_assumed_dependency_kind_is_refused_and_claims_no_identity() {
        let (profile, dispatch, input) = fixture();
        let mut emitted = EmittedCorpusIdentities::new();
        let assumed = ProofDependencyRequest {
            proof_id: "assumed-lemma",
            kind: ProofDependencyKind::Assumed,
            state: ProofDependencyState::Assumed,
            original_path: Some("crate::assumed_predicate"),
            replacement_path: None,
        };
        let error = generate_bounded_kani_corpus_case(
            crate::kani::test_support::proof_ceilings::proof_ceilings(),
            &profile,
            &dispatch,
            &input,
            reach("assumed-census", "a", "b", "next", 3),
            &[assumed],
            &mut emitted,
        )
        .unwrap_err();
        assert_eq!(error.outcome().kind(), KaniOutcomeKind::InvalidInput);
        assert_eq!(
            error.outcome().code(),
            std001_code!("kani_corpus_dependency_invalid")
        );
        assert!(emitted.0.is_empty());
        let retry = generate_bounded_kani_corpus_case(
            crate::kani::test_support::proof_ceilings::proof_ceilings(),
            &profile,
            &dispatch,
            &input,
            reach("assumed-census", "a", "b", "next", 3),
            &[],
            &mut emitted,
        )
        .unwrap();
        assert_eq!(
            retry.artifacts.oracle.path,
            format!("corpus/{}.oracle.rs", case_name(&retry))
        );
    }

    #[trace("TC-023")]
    #[test]
    fn tc_023_unreachable_graph_request_classifies_as_false() {
        let (profile, dispatch, input) = fixture();
        let generated = generate_bounded_kani_corpus_case(
            crate::kani::test_support::proof_ceilings::proof_ceilings(),
            &profile,
            &dispatch,
            &input,
            BoundedCorpusRequest::Graph(GraphRequest {
                source_id: "source".to_owned(),
                start_id: "b".to_owned(),
                target_id: "a".to_owned(),
                field_id: "next".to_owned(),
                max_expansions: 2,
            }),
            &[],
            &mut EmittedCorpusIdentities::new(),
        )
        .unwrap();
        assert!(!generated.expectation.expected_assertion_holds());
        assert_eq!(generated.expectation.expected_success_checks(), 0);
    }

    /// The case name carried by a case's own harness path.
    fn case_name(case: &super::BoundedCorpusCase) -> String {
        case.artifacts
            .kani_harness
            .path
            .strip_prefix("corpus/")
            .and_then(|path| path.strip_suffix(".kani.rs"))
            .expect("harness path is corpus/<name>.kani.rs")
            .to_owned()
    }

    fn emit(
        fixture: &Fixture,
        request: BoundedCorpusRequest,
        dependencies: &[ProofDependencyRequest<'_>],
        emitted: &mut EmittedCorpusIdentities,
    ) -> Result<super::BoundedCorpusCase, super::CorpusGenerationError> {
        let (profile, dispatch, input) = fixture;
        generate_bounded_kani_corpus_case(
            crate::kani::test_support::proof_ceilings::proof_ceilings(),
            profile,
            dispatch,
            input,
            request,
            dependencies,
            emitted,
        )
    }

    /// An over-bound canonical preimage returns the typed input
    /// refusal before lowering or claiming a registry identity; a valid retry still admits.
    #[trace("TC-023", "NFR-005-AC-1", "FR-015-AC-124")]
    #[test]
    fn tc_023_unencodable_case_identity_refuses_without_claiming() {
        let fixture = fixture();
        let mut emitted = EmittedCorpusIdentities::new();
        let source_id = "x".repeat(1 << 20);
        let refusal = emit(
            &fixture,
            reach(&source_id, "a", "b", "next", 3),
            &[],
            &mut emitted,
        )
        .expect_err("oversized preimage must refuse");
        assert_eq!(refusal.outcome().kind(), KaniOutcomeKind::InvalidInput);
        assert_eq!(
            refusal.outcome().code(),
            std001_code!("kani_corpus_identity_unencodable")
        );
        assert!(std::error::Error::source(&refusal)
            .expect("the preimage refusal retains its typed cause")
            .is::<super::DigestError>());
        assert!(emitted.0.is_empty());
        emit(
            &fixture,
            reach("source", "a", "b", "next", 3),
            &[],
            &mut emitted,
        )
        .expect("a later valid case still admits");
        assert_eq!(emitted.0.len(), 1);
    }

    /// A case's name, paths and `#[kani::proof]` symbol come from its request content, so the
    /// same request yields the same ones in any emission order and in any run, and the symbol
    /// carries the name its artifact paths carry.
    #[trace("FR-015-AC-94", "TC-023")]
    #[test]
    fn tc_023_case_identity_is_independent_of_emission_order_and_run() {
        let fixture = fixture();
        let requests = || {
            [
                reach("first", "a", "b", "next", 3),
                reach("second", "a", "b", "next", 3),
                reach("third", "a", "b", "next", 5),
            ]
        };
        let mut forward = EmittedCorpusIdentities::new();
        let in_order: Vec<_> = requests()
            .into_iter()
            .map(|request| emit(&fixture, request, &[], &mut forward).unwrap())
            .collect();
        let mut backward = EmittedCorpusIdentities::new();
        let mut reversed: Vec<_> = requests()
            .into_iter()
            .rev()
            .map(|request| emit(&fixture, request, &[], &mut backward).unwrap())
            .collect();
        reversed.reverse();
        assert_eq!(in_order, reversed);
        for case in &in_order {
            assert_eq!(
                proof_symbol(&case.artifacts.kani_harness.contents),
                format!("corpus_case_{}", case_name(case)),
            );
        }
    }

    /// Requests that differ in any one field -- including a field the rendered oracle never
    /// reads (`max_expansions`), the source id, or the declared census -- get distinct names, paths
    /// and proof symbols, so no case overwrites another.
    #[trace("FR-015-AC-94", "TC-023")]
    #[test]
    fn tc_023_distinct_requests_get_distinct_names_paths_and_proof_symbols() {
        let fixture = fixture();
        let census = [ProofDependencyRequest {
            proof_id: "upstream-lemma",
            kind: ProofDependencyKind::Required,
            state: ProofDependencyState::Passed,
            original_path: None,
            replacement_path: None,
        }];
        let mut emitted = EmittedCorpusIdentities::new();
        let cases = [
            emit(&fixture, reach("a", "a", "b", "next", 3), &[], &mut emitted),
            emit(&fixture, reach("b", "a", "b", "next", 3), &[], &mut emitted),
            emit(&fixture, reach("a", "a", "b", "next", 5), &[], &mut emitted),
            emit(
                &fixture,
                reach("a", "a", "b", "next", 3),
                &census,
                &mut emitted,
            ),
            emit(&fixture, reach("a", "a", "b", "next", 4), &[], &mut emitted),
        ]
        .map(|case| case.expect("each distinct request is accepted"));
        let mut names: Vec<_> = cases.iter().map(case_name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), cases.len());
        let mut symbols: Vec<_> = cases
            .iter()
            .map(|case| proof_symbol(&case.artifacts.kani_harness.contents).to_owned())
            .collect();
        symbols.sort();
        symbols.dedup();
        assert_eq!(symbols.len(), cases.len());
    }

    /// Emitting one request twice through one registry refuses the second deterministically and
    /// leaves the first untouched; a fresh registry accepts it again with the same artifacts.
    #[trace("TC-023")]
    #[test]
    fn tc_023_a_request_emitted_twice_is_refused_as_an_identity_collision() {
        let fixture = fixture();
        let mut emitted = EmittedCorpusIdentities::new();
        let first = emit(
            &fixture,
            reach("same", "a", "b", "next", 3),
            &[],
            &mut emitted,
        )
        .unwrap();
        for _ in 0..2 {
            let refusal = emit(
                &fixture,
                reach("same", "a", "b", "next", 3),
                &[],
                &mut emitted,
            )
            .unwrap_err();
            assert_eq!(refusal.outcome().kind(), KaniOutcomeKind::InvalidInput);
            assert_eq!(
                refusal.outcome().code(),
                std001_code!("kani_corpus_identity_collision")
            );
            assert_eq!(refusal.outcome().context(), "r1");
        }
        let again = emit(
            &fixture,
            reach("same", "a", "b", "next", 3),
            &[],
            &mut EmittedCorpusIdentities::new(),
        )
        .unwrap();
        assert_eq!(first, again);
    }

    fn identity_of(fixture: &Fixture, request: BoundedCorpusRequest) -> String {
        case_name(&emit(fixture, request, &[], &mut EmittedCorpusIdentities::new()).unwrap())
    }

    /// Asserts that the base case and every variant each have a different identity.
    fn assert_each_variation_changes_identity(
        fixture: &Fixture,
        base: BoundedCorpusRequest,
        variants: Vec<(&str, BoundedCorpusRequest)>,
    ) {
        let base_identity = identity_of(fixture, base);
        let mut seen = vec![base_identity];
        for (field, request) in variants {
            let identity = identity_of(fixture, request);
            assert!(
                !seen.contains(&identity),
                "varying `{field}` alone must change the case identity"
            );
            seen.push(identity);
        }
    }

    fn reach(
        source_id: &str,
        start_id: &str,
        target_id: &str,
        field_id: &str,
        max_expansions: usize,
    ) -> BoundedCorpusRequest {
        BoundedCorpusRequest::Graph(GraphRequest {
            source_id: source_id.to_owned(),
            start_id: start_id.to_owned(),
            target_id: target_id.to_owned(),
            field_id: field_id.to_owned(),
            max_expansions,
        })
    }

    #[trace("FR-015-AC-94", "TC-023")]
    #[test]
    fn tc_023_every_graph_request_field_changes_the_identity() {
        assert_each_variation_changes_identity(
            &fixture(),
            reach("s", "a", "b", "next", 2),
            vec![
                ("source_id", reach("t", "a", "b", "next", 2)),
                ("start_id", reach("s", "b", "b", "next", 2)),
                ("target_id", reach("s", "a", "a", "next", 2)),
                ("field_id", reach("s", "a", "b", "other", 2)),
                ("max_expansions", reach("s", "a", "b", "next", 3)),
            ],
        );
    }

    /// Every part of the finite input and the profile selection is part of the identity: the
    /// graph oracle is built from the input's references, and the input also fixes the bounds
    /// the case was admitted under.
    #[trace("FR-015-AC-94", "TC-023")]
    #[test]
    fn tc_023_every_input_and_profile_field_changes_the_identity() {
        let request = || reach("s", "a", "b", "next", 3);
        let base = identity_of(&fixture(), request());
        let edits: Vec<(&str, InputEdit)> = vec![
            ("model_id", Box::new(|i| i.model_id = "other".to_owned())),
            ("source_id", Box::new(|i| i.source_id = "other".to_owned())),
            ("max_objects", Box::new(|i| i.bounds.max_objects = 3)),
            ("max_references", Box::new(|i| i.bounds.max_references = 2)),
            (
                "max_input_bytes",
                Box::new(|i| i.bounds.max_input_bytes = 3),
            ),
            ("input_bytes", Box::new(|i| i.input_bytes = 2)),
            (
                "object type_id",
                Box::new(|i| i.objects[1].type_id = "other".to_owned()),
            ),
            (
                "object snapshot_id",
                Box::new(|i| i.objects[1].snapshot_id = "t".to_owned()),
            ),
            (
                "reference source_id",
                Box::new(|i| i.references[0].source_id = "b".to_owned()),
            ),
            (
                "reference field_id",
                Box::new(|i| i.references[0].field_id = "other".to_owned()),
            ),
            (
                "reference target_id",
                Box::new(|i| i.references[0].target_id = "a".to_owned()),
            ),
            (
                "extra reference",
                Box::new(|i| {
                    i.bounds.max_references = 2;
                    i.references.push(FiniteReference {
                        source_id: "b".to_owned(),
                        field_id: "next".to_owned(),
                        target_id: "a".to_owned(),
                    });
                }),
            ),
        ];
        let mut seen = vec![base];
        for (field, edit) in edits {
            let identity = identity_of(&fixture_with(|_| {}, edit), request());
            assert!(
                !seen.contains(&identity),
                "varying input `{field}` alone must change the case identity"
            );
            seen.push(identity);
        }
        let revised = identity_of(
            &fixture_with(|selection| selection.revision = "r2".to_owned(), |_| {}),
            request(),
        );
        assert!(
            !seen.contains(&revised),
            "the profile selection is part of the identity"
        );

        let with_third_object = |identity: &str| {
            fixture_with(
                |_| {},
                |input| {
                    input.bounds.max_objects = 3;
                    input.objects.push(FiniteObject {
                        identity: identity.to_owned(),
                        type_id: "node".to_owned(),
                        snapshot_id: "s".to_owned(),
                    });
                },
            )
        };
        assert_ne!(
            identity_of(&with_third_object("c"), request()),
            identity_of(&with_third_object("d"), request()),
            "renaming a non-endpoint object alone changes the graph identity"
        );
    }

    /// The same graph offered with its objects and references in another order is the same case
    /// (so a second emission is refused), and a genuinely different graph is a different one.
    #[trace("FR-015-AC-94", "TC-023")]
    #[test]
    fn tc_023_identity_is_canonical_over_the_input_population_order() {
        let node = |identity: &str| FiniteObject {
            identity: identity.to_owned(),
            type_id: "node".to_owned(),
            snapshot_id: "s".to_owned(),
        };
        let edge = |source: &str, target: &str| FiniteReference {
            source_id: source.to_owned(),
            field_id: "next".to_owned(),
            target_id: target.to_owned(),
        };
        let population = |objects: Vec<FiniteObject>, references: Vec<FiniteReference>| {
            fixture_with(
                |_| {},
                move |input| {
                    input.bounds.max_objects = 3;
                    input.bounds.max_references = 2;
                    input.objects = objects;
                    input.references = references;
                },
            )
        };
        let request = || reach("s", "a", "b", "next", 2);
        let forward = population(
            vec![node("a"), node("b"), node("c")],
            vec![edge("a", "b"), edge("b", "c")],
        );
        let permuted = population(
            vec![node("c"), node("a"), node("b")],
            vec![edge("b", "c"), edge("a", "b")],
        );
        let different = population(
            vec![node("a"), node("b"), node("c")],
            vec![edge("a", "b"), edge("c", "b")],
        );
        assert_eq!(
            identity_of(&forward, request()),
            identity_of(&permuted, request())
        );
        assert_ne!(
            identity_of(&forward, request()),
            identity_of(&different, request())
        );
        let mut emitted = EmittedCorpusIdentities::new();
        emit(&forward, request(), &[], &mut emitted).unwrap();
        let refusal = emit(&permuted, request(), &[], &mut emitted).unwrap_err();
        assert_eq!(
            refusal.outcome().code(),
            std001_code!("kani_corpus_identity_collision")
        );
    }

    /// Extracts the `#[kani::proof]` function's name from generated harness source, verbatim.
    fn proof_symbol(contents: &str) -> &str {
        let after_fn = contents
            .split("\nfn ")
            .nth(1)
            .expect("generated harness must declare a proof function");
        after_fn
            .split('(')
            .next()
            .expect("proof function name must be followed by its parameter list")
    }
}
