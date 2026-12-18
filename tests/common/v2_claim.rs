//! Source-backed proof-job fixtures for V2 clause tests.
//!
//! These helpers keep the original FSL source and emitted package together. Entry values and
//! proof identities are obtained from FSL's checked producer APIs; tests do not synthesize an
//! obligation record from the Codegen lowerer.

use std::ops::{Deref, DerefMut};

use filament_contract_model::{
    CheckedNodeId, CheckedNodePathSegment, CheckedPackageV2,
};
use filament_exact::{NodeKey, PathSegment};
use fsl_package::{ObligationIdentity, ProofJob, ProviderBoundItem};
use fsl_replay::{ClauseName, DependencyInput, Identifier, OccurrenceKey, SourceIdentity};

/// An FSL-emitted package retained with the exact source inputs that produced it.
///
/// `Deref` preserves read-only package queries used by older tests while the proof helper requires
/// this source-backed owner before it can prepare a `ProofJob`.
pub struct SourceBackedPackage {
    package: CheckedPackageV2,
    package_bytes: Vec<u8>,
    source_authority: String,
    source_identity: String,
    source_path: String,
    unit: Vec<u8>,
    domain: Vec<u8>,
}

impl SourceBackedPackage {
    /// Retain the original source and FSL's emitted bytes beside the admitted package.
    pub fn new(
        package: CheckedPackageV2,
        package_bytes: Vec<u8>,
        source_authority: &str,
        source_identity: &str,
        source_path: &str,
        unit: Vec<u8>,
        domain: Vec<u8>,
    ) -> Self {
        Self {
            package,
            package_bytes,
            source_authority: source_authority.to_owned(),
            source_identity: source_identity.to_owned(),
            source_path: source_path.to_owned(),
            unit,
            domain,
        }
    }

    /// The strict package FSL emitted and Codegen admitted.
    pub fn package(&self) -> &CheckedPackageV2 {
        &self.package
    }

    /// Consume the source metadata when a test only inspects the admitted package.
    pub fn into_package(self) -> CheckedPackageV2 {
        self.package
    }

    /// Prepare the FSL values and identity for the selected source clauses.
    pub fn jobs_for<'a>(
        &'a self,
        clauses: &[CheckedNodeId],
    ) -> Vec<PreparedProofJob<'a>> {
        let parser = fsl_cst::ParserContext::new();
        let parsed = fsl_cst::parse(
            &parser,
            SourceIdentity::new(&self.source_authority, &self.source_identity),
            &self.source_path,
            &self.unit,
            fsl_cst::SyntaxLimits::default(),
        )
        .expect("the retained FSL source parses");
        assert!(parsed.diagnostics().is_empty(), "{:?}", parsed.diagnostics());
        let built = fsl_forms::build_unit(&parsed).expect("the retained FSL source builds");
        let packages = fsl_model_intake::package_input([self.domain.as_slice()])
            .expect("the retained model document admits");
        let models = fsl_semantics::model::intake::admit_unit(
            &built.selections().models,
            &packages,
            fsl_semantics::model::accounting::ModelNormalizationLimits::default(),
        )
        .expect("the retained model selection admits");
        let checked = fsl_semantics::check::PackageDeclarations::assemble(
            parsed.source().reference().clone(),
            self.source_identity.clone(),
            built,
            models,
            Vec::new(),
        )
        .expect("the retained declarations assemble")
        .check(
            filament_semantic_value::checking::CheckMode::Linked,
            filament_semantic_value::checking::CheckingLimits::default(),
            &fsl_eval::value::S6aRewardEvaluator,
        )
        .expect("the retained FSL source checks");
        let source_package = fsl_package::CheckedPackage::link(checked);
        let model_input = fsl_eval::simulation::model::ModelCheckInput::source(&source_package);
        let graph = fsl_package::wire_id::WireGraph::read_package_bytes(&self.package_bytes)
            .expect("the emitted package carries a wire graph");
        let no_dependencies = Vec::new();

        clauses
            .iter()
            .map(|node| {
                let checked_key = self
                    .package
                    .structural_key(node)
                    .expect("the selected checked node has its emitted key");
                let key = checked_node_key(checked_key)
                    .expect("the selected structural key is representable as a source key");
                let source_selected = model_input
                    .state_clauses
                    .iter()
                    .find(|entry| entry.identity == key)
                    .expect("the checked source retains the selected node identity");
                let clause_name = source_selected.name.as_str();
                let located = fsl_replay::call_site(
                    &parser,
                    SourceIdentity::new(&self.source_authority, &self.source_identity),
                    fsl_replay::CallSiteUnit::new(
                        self.source_identity.clone(),
                        &self.source_path,
                        &self.unit,
                    ),
                    &packages,
                    &DependencyInput::default(),
                    &fsl_replay::RequestClocks::default(),
                    &ClauseName(Identifier::new(clause_name).expect("clause name is valid")),
                )
                .expect("the selected clause is located from its source");
                let site_key = &located.site.node;
                assert_eq!(key, *site_key, "the emitted node is the source-selected clause");
                assert_eq!(
                    located.package, self.package_bytes,
                    "the source replay emits the retained package bytes"
                );
                let occurrence = located.site.occurrence.clone();
                let selected = model_input
                    .state_clauses
                    .iter()
                    .find(|entry| {
                        entry.name == clause_name
                            && entry.identity == *occurrence.node()
                            && entry.claim == *occurrence.origin()
                    })
                    .expect("the checked source retains the exact selected clause");
                let subject = if selected.invariant {
                    fsl_replay::contract_check::ContractSubject::Invariant {
                        clause: selected.identity.clone(),
                        context: selected.context.clone(),
                    }
                } else if let Some((declaring, operation)) = &selected.operation {
                    match selected.observation {
                        filament_checked::model::observation::Observation::Pre => {
                            fsl_replay::contract_check::ContractSubject::Precondition {
                                clause: selected.identity.clone(),
                                context: selected.context.clone(),
                            }
                        }
                        filament_checked::model::observation::Observation::Post => {
                            fsl_replay::contract_check::ContractSubject::Postcondition {
                                clause: selected.identity.clone(),
                                context: selected.context.clone(),
                                operation: (declaring.clone(), operation.clone()),
                            }
                        }
                        _ => panic!("unsupported state-clause observation in proof fixture"),
                    }
                } else {
                    panic!("a non-invariant contract clause names its operation")
                };
                let entries = fsl_analyze::provider::contract_entry_values(
                    &occurrence,
                    &subject,
                    &model_input,
                    &self.package,
                    &graph,
                    &no_dependencies,
                    1 << 20,
                )
                .expect("FSL's canonical contract-entry producer returns typed values");
                let obligation = ObligationIdentity::from_claim_occurrence(&occurrence)
                    .expect("FSL derives the obligation identity from its selected occurrence");
                let binding = fsl_package::export_bindings(
                    &source_package,
                    std::slice::from_ref(&occurrence),
                )
                .into_iter()
                .next()
                .and_then(Result::ok);
                PreparedProofJob {
                    package: &self.package,
                    occurrence,
                    obligation,
                    entries,
                    binding,
                }
            })
            .collect()
    }
}

fn checked_node_key(id: &CheckedNodeId) -> Option<NodeKey> {
    let path = id
        .path
        .iter()
        .map(|segment| match segment {
            CheckedNodePathSegment::Name(name) => Some(PathSegment::Text(name.to_string())),
            CheckedNodePathSegment::Node(child) => {
                Some(PathSegment::Node(checked_node_key(child)?))
            }
            CheckedNodePathSegment::Index(_)
            | CheckedNodePathSegment::Operand(_)
            | CheckedNodePathSegment::Dependency { .. } => None,
        })
        .collect::<Option<Vec<_>>>()?;
    NodeKey::new(id.package.to_string(), path, id.ordinal).ok()
}

impl Deref for SourceBackedPackage {
    type Target = CheckedPackageV2;

    fn deref(&self) -> &Self::Target {
        &self.package
    }
}

impl DerefMut for SourceBackedPackage {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.package
    }
}

/// One FSL-produced claim projection, kept alive while Codegen borrows its proof job.
pub struct PreparedProofJob<'a> {
    package: &'a CheckedPackageV2,
    occurrence: OccurrenceKey,
    obligation: ObligationIdentity,
    entries: fsl_analyze::provider::EntryValues,
    binding: Option<fsl_package::BoundItem>,
}

impl PreparedProofJob<'_> {
    /// Borrow the checked Codegen input without copying FSL facts.
    pub fn job(&self) -> ProofJob<'_> {
        self.job_for_package(self.package)
    }

    /// Rebind this real FSL projection to a different admitted package for cross-owner refusal
    /// controls. Both inputs remain independently produced; no EntryValues are synthesized.
    pub fn job_for_package<'a>(
        &'a self,
        package: &'a CheckedPackageV2,
    ) -> ProofJob<'a> {
        Self::build_job(
            package,
            &self.occurrence,
            &self.obligation,
            &self.entries,
            self.binding.as_ref(),
        )
    }

    /// Compose facts from independent FSL producer results for refusal controls. Every component
    /// remains an authentic producer output; the deliberately crossed ownership is the test input.
    pub fn crossed_job<'a>(
        package: &'a CheckedPackageV2,
        claim: &'a PreparedProofJob<'a>,
        projection: &'a PreparedProofJob<'a>,
    ) -> ProofJob<'a> {
        Self::build_job(
            package,
            &claim.occurrence,
            &claim.obligation,
            &projection.entries,
            projection.binding.as_ref(),
        )
    }

    fn build_job<'a>(
        package: &'a CheckedPackageV2,
        occurrence: &'a OccurrenceKey,
        obligation: &'a ObligationIdentity,
        entries: &'a fsl_analyze::provider::EntryValues,
        bound: Option<&'a fsl_package::BoundItem>,
    ) -> ProofJob<'a> {
        let binding = if !entries.preservation().is_empty() {
            Some(ProviderBoundItem::InvariantOperations(
                entries.preservation(),
            ))
        } else {
            bound.map(ProviderBoundItem::Bound)
        };
        ProofJob::new(
            package,
            occurrence,
            filament_checked::model::capability::Capability::OperationContract,
            obligation,
            entries,
            binding,
            None,
            &[],
            &[],
            &[],
        )
    }

    /// The exact occurrence produced by FSL for this claim.
    pub fn occurrence(&self) -> &OccurrenceKey {
        &self.occurrence
    }

    /// FSL's canonical typed values for this claim.
    pub fn entries(&self) -> &fsl_analyze::provider::EntryValues {
        &self.entries
    }

    /// FSL's canonical obligation identity for this claim.
    pub fn obligation(&self) -> &ObligationIdentity {
        &self.obligation
    }
}

/// The key CG's checked reader yields for a source-backed clause.
pub fn resolved_key(package: &CheckedPackageV2, clause: &CheckedNodeId) -> NodeKey {
    node_key(
        package
            .structural_key(clause)
            .expect("admitted clause node has a structural key"),
    )
}

fn node_key(id: &CheckedNodeId) -> NodeKey {
    let path = id
        .path
        .iter()
        .map(|segment| match segment {
            CheckedNodePathSegment::Name(name) => PathSegment::Text(name.to_string()),
            CheckedNodePathSegment::Node(child) => PathSegment::Node(node_key(child)),
            other => PathSegment::Text(format!("{other:?}")),
        })
        .collect();
    NodeKey::new(id.package.to_string(), path, id.ordinal).expect("admitted structural key")
}

/// Build one Codegen claim view from a source-backed fixture.
pub fn claim_for<'a>(
    package: &'a SourceBackedPackage,
    clause: &CheckedNodeId,
) -> PreparedProofJob<'a> {
    claims_for(package, std::slice::from_ref(clause))
        .remove(0)
}

/// Build FSL-produced jobs for selected clauses in source order.
pub fn claims_for<'a>(
    package: &'a SourceBackedPackage,
    clauses: &[CheckedNodeId],
) -> Vec<PreparedProofJob<'a>> {
    package.jobs_for(clauses)
}

/// Run the single public Codegen proof entry over FSL-produced checked inputs.
pub fn generate(
    package: &SourceBackedPackage,
    clause: &CheckedNodeId,
    ceilings: filament_contract_codegen::ProofCeilings,
    unwind: filament_contract_codegen::kani::abi::KaniUnwind,
) -> filament_contract_codegen::KaniObligationOutcome {
    let prepared = claim_for(package, clause);
    let job = prepared.job();
    filament_contract_codegen::generate_checked_rule(
        crate::generation_context::generation_context!(),
        &job,
        None,
        ceilings,
        unwind,
    )
    .expect("the source-backed proof job negotiates")
}

/// Generate a source-bound rule using a snapshot of the checked Rust owner.
pub fn generate_with_user(
    package: &SourceBackedPackage,
    clause: &CheckedNodeId,
    user: &std::sync::Arc<filament_codegen_user_source::UserSourceSnapshot>,
    ceilings: filament_contract_codegen::ProofCeilings,
    unwind: filament_contract_codegen::kani::abi::KaniUnwind,
) -> filament_contract_codegen::KaniObligationOutcome {
    let prepared = claim_for(package, clause);
    let job = prepared.job();
    filament_contract_codegen::generate_checked_rule(
        crate::generation_context::generation_context!(),
        &job,
        Some(user),
        ceilings,
        unwind,
    )
    .expect("the source-bound proof job negotiates")
}
