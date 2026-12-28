//! FR-022: generation for items the driver has already settled and routed.
//!
//! FR-019 settles a disposition and names a backend kind; FSL `route` picks the backend. This
//! module is the generation arm of that seam. It takes the routed backend and its kind as given
//! and runs the kind's generation arm, dispatched through one exhaustive `match` over
//! [`BackendKind`] with no catch-all. It takes no manifest, candidate set, extent or capability
//! kind, so it cannot settle, select or route again, and it builds no FR-019 disposition.
//!
//! The Kani arm derives package-backed oracles for scalar claims and binds checked value
//! clauses to their source occurrences. It calls [`negotiate_kani_obligations`] once over the
//! routed Kani items in ascending request index. The driver writes the returned `Cargo.toml`
//! with the scalar harness's source as `src/lib.rs`. Checked value-clause harnesses are
//! self-contained. This module maps negotiation positions back to the driver's request index.

use std::{
    collections::{btree_map::Entry, BTreeMap, BTreeSet},
    io::{self, Read, Write},
};

use filament_contract_model::{
    CheckedNodeId, CheckedPackageV2, CheckedTerm, ContractPackageV1, ContractSourceV1,
    SelectedExactIdentities,
};
use filament_exact::{Bounds, Stop, StorageBudget};
use fsl_foundation::eval_storage::LeasedVec;
use fsl_package::proof::{
    ProofJob, ProofSelectionRefusal, ProofSource, ProofTarget, ProtocolTarget,
};
use fsl_package::{BarePackage, ObligationIdentity};
use ix_trace_rs::implements;
use serde::{ser::SerializeStruct, Serialize, Serializer};
use sha2::{Digest, Sha256};

use crate::{
    core::artifact::{Artifact, MAX_ARTIFACTS, MAX_BUNDLE_BYTES},
    core::contract_package::{
        AdmittedItemAccounting, ContractDriverResultSelection, ContractRequestPosition,
        PackageItem, PackageItems, PackageRequestError,
    },
    core::identity::{HarnessPath, HarnessSymbol},
    core::proof_material::RuleKind,
    core::requirement::{
        RequirementOccurrence, RequirementRecordMismatch, RequirementRecords, RoutedRequirement,
    },
    kani::generate::negotiate::{negotiate_kani_native_obligations, negotiate_kani_obligations},
    kani::generate::outcome::{
        InvalidObligationItem, KaniObligationError, KaniObligationOutcome, KaniObligationRequest,
        ObligationDisposition, ObligationItem, ObligationRecord,
    },
    kani::generate::{
        checked_rule::{
            CheckedProgramLoan, CheckedRuleHarness, CheckedRuleInputs, CheckedRuleKind,
            SelectedCheckedRule,
        },
        context::GenerationContext,
    },
    kani::identity::{
        KaniScalarObligationHarness, KaniV2ClauseObligationHarness, V2ClauseObligationIdentity,
    },
    oracle::claim::ClaimMap,
    oracle::scalar::{
        generate_contract_scalar_oracles, ContractScalarError, ExactScalarClaim, ExactScalarOracles,
    },
    routed::{
        capability::BackendKind,
        vocabulary::{serialize_candidate, Candidate, NegotiationDescriptor},
    },
};

/// One item the driver routed to a backend.
///
/// Trace: TC-033
// Implements: FR-022
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoutedGenerationItem {
    /// The item's index in the driver's request.
    pub request_index: usize,
    /// The IR node the item checks.
    pub node_id: CheckedNodeId,
    /// The routed backend, as the FR-331 wire pair.
    backend: Candidate,
    /// The routed backend's kind.
    kind: BackendKind,
    /// The selection authenticated during scalar capability preflight.
    scalar_selection: Option<(ContractSourceV1, ContractDriverResultSelection)>,
    /// The callable and FSL obligation selected for a checked value clause.
    checked_value_clause: Option<(CheckedNodeId, ObligationIdentity)>,
    /// The FSL requirement item's projection at this request index.
    requirement: Option<RoutedRequirement>,
}

/// A routed item cannot be constructed from a contradictory descriptor.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RoutedItemConstructionError {
    /// The routed candidate and descriptor name different backend identities.
    DescriptorBackendMismatch {
        /// The routed candidate.
        backend: Candidate,
        /// The descriptor's backend identity.
        descriptor: String,
    },
    /// A linked descriptor has no CG built-in kind.
    UnknownLinkedBackend {
        /// The unknown linked candidate.
        backend: Candidate,
    },
}

/// A routed item differs from the package reader's original proof selection.
#[derive(Debug, thiserror::Error)]
pub enum RoutedProofRefusal {
    /// The two selections refer to different admitted packages.
    #[error("the proof job belongs to a different admitted package")]
    Package,
    /// The original node, source occurrence or proof role differs.
    #[error("the proof job has a different checked occurrence or goal role")]
    Occurrence,
    /// The checked reader refused the original selection.
    #[error(transparent)]
    Selection(#[from] ProofSelectionRefusal),
}

impl RoutedGenerationItem {
    /// Build a routed item from the descriptor the driver projected for negotiation.
    pub fn from_descriptor(
        request_index: usize,
        node_id: CheckedNodeId,
        backend: Candidate,
        descriptor: &NegotiationDescriptor,
    ) -> Result<Self, RoutedItemConstructionError> {
        if backend.id().as_str() != descriptor.identity() {
            return Err(RoutedItemConstructionError::DescriptorBackendMismatch {
                backend,
                descriptor: descriptor.identity().to_owned(),
            });
        }
        let kind = BackendKind::from_descriptor(descriptor).ok_or_else(|| {
            RoutedItemConstructionError::UnknownLinkedBackend {
                backend: backend.clone(),
            }
        })?;
        Ok(Self {
            request_index,
            node_id,
            backend,
            kind,
            scalar_selection: None,
            checked_value_clause: None,
            requirement: None,
        })
    }

    /// Bind the exact scalar result selection authenticated during settlement.
    #[must_use]
    pub fn with_scalar_selection(
        mut self,
        package: &ContractPackageV1,
        selection: ContractDriverResultSelection,
    ) -> Self {
        self.scalar_selection = Some((package.wire().package.source.clone(), selection));
        self
    }

    /// Bind the checked value clause selected for this item. Supply its source occurrence
    /// through [Self::with_requirement].
    #[must_use]
    pub fn with_checked_value_clause(
        mut self,
        declaration: CheckedNodeId,
        obligation: ObligationIdentity,
    ) -> Self {
        self.checked_value_clause = Some((declaration, obligation));
        self
    }

    /// Bind the FSL requirement item's projection for this request index.
    #[must_use]
    pub fn with_requirement(mut self, requirement: RoutedRequirement) -> Self {
        self.requirement = Some(requirement);
        self
    }

    /// Join this retained backend route to the original reader-owned proof job.
    /// A protocol carrier supplies its actual local target through the reader.
    #[implements("FSpec-FR-840-AC-6", "FSpec-FR-322-AC-66")]
    pub fn check_proof_job<'source>(
        &self,
        package: &'source CheckedPackageV2,
        original: &ProofJob<'source>,
        owner: (&Bounds, &StorageBudget),
    ) -> Result<LeasedVec<ProtocolTarget<'source>>, RoutedProofRefusal> {
        let (bounds, storage) = owner;
        bounds.poll().map_err(ProofSelectionRefusal::Stopped)?;
        let occurrence = original.original();
        if !std::ptr::eq(package, occurrence.package()) {
            return Err(RoutedProofRefusal::Package);
        }
        let Some(requirement) = &self.requirement else {
            return Err(RoutedProofRefusal::Occurrence);
        };
        let function_obligation = match (original.source(), self.checked_value_clause.as_ref()) {
            (ProofSource::Requirement(_), None) => None,
            (ProofSource::Function(original), Some((routed, obligation)))
                if package.structural_key(routed) == package.structural_key(&original.node_id) =>
            {
                Some(obligation)
            }
            _ => return Err(RoutedProofRefusal::Occurrence),
        };
        let key = package.structural_key(occurrence.node());
        if key.is_none()
            || package.structural_key(&self.node_id) != key
            || package.structural_key(&requirement.occurrence.node_id) != key
            || requirement.occurrence.role != occurrence.site().role
            || requirement.occurrence.ordinal != occurrence.site().ordinal
        {
            return Err(RoutedProofRefusal::Occurrence);
        }
        if let Some(obligation) = function_obligation {
            if obligation.model().is_some()
                || obligation.occurrence_role().is_some()
                || u64::from(obligation.ordinal()) != occurrence.site().ordinal
                || BarePackage::new(package)
                    .node_key(occurrence.node(), bounds, storage)
                    .map_err(ProofSelectionRefusal::Stopped)?
                    .as_ref()
                    != Some(obligation.node())
            {
                return Err(RoutedProofRefusal::Occurrence);
            }
        }
        original.target(bounds, storage)?;
        original
            .protocol_targets(bounds, storage)
            .map_err(Into::into)
    }

    /// Retain the reader's proof and selected identities for this exact routed Kani value claim.
    /// The proof must ask whether the named clause holds on its original inputs.
    pub fn loan_proof_job<'a>(
        &'a self,
        package: &'a CheckedPackageV2,
        original: &'a ProofJob<'a>,
        identities: &'a SelectedExactIdentities,
        owner: (&'a Bounds, &'a StorageBudget),
    ) -> Result<(GenerationProof<'a>, LeasedVec<ProtocolTarget<'a>>), RoutedProofRefusal> {
        let targets = self.check_proof_job(package, original, owner)?;
        if self.kind != BackendKind::Kani
            || self.checked_value_clause.is_none()
            || !matches!(
                original.target(owner.0, owner.1)?,
                ProofTarget::Rule {
                    kind: RuleKind::Value,
                    call: None,
                    ..
                }
            )
        {
            return Err(RoutedProofRefusal::Occurrence);
        }
        Ok((
            GenerationProof {
                routed: self,
                loan: CheckedProgramLoan {
                    original,
                    identities,
                    owner,
                },
            },
            targets,
        ))
    }
}

/// The original checked proof retained for one exact routed Generate item.
#[derive(Clone, Copy, Debug)]
pub struct GenerationProof<'a> {
    routed: &'a RoutedGenerationItem,
    loan: CheckedProgramLoan<'a>,
}

/// The Kani generation context. Its fields have FR-015's meanings.
#[derive(Clone, Copy, Debug)]
pub struct KaniGenerationContext<'a> {
    /// Resource ceilings recorded by every generated harness.
    pub ceilings: crate::kani::identity::ProofCeilings,
    /// Loop unwind bound.
    pub unwind: filament_codegen_kani_gen::kani::abi::KaniUnwind,
    /// The checked package's requirement records, keyed by occurrence. An empty map states that
    /// no record exists.
    pub requirement_records: &'a RequirementRecords,
}

/// The existing backend configuration and reader-owned proof selections for generation.
///
/// A kind added without an arm in the generation dispatch and in `has` does not compile.
#[derive(Clone, Copy, Debug, Default)]
pub struct GenerationContexts<'a> {
    /// The Kani context.
    pub kani: Option<KaniGenerationContext<'a>>,
    /// Reader-owned proof selections for this generation request.
    pub proof_jobs: &'a [GenerationProof<'a>],
}

impl GenerationContexts<'_> {
    /// Whether the context for `kind` is supplied.
    const fn has(&self, kind: &BackendKind) -> bool {
        match kind {
            BackendKind::Kani => self.kani.is_some(),
            BackendKind::Process(_) => true,
        }
    }
}

/// A backend kind's output for one routed item.
#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[implements("FR-022-AC-39")]
pub enum KindOutput {
    /// The admitted package refused this position before backend generation.
    PackageRefused,
    /// The Kani arm's record and any emitted scalar harness.
    Kani {
        /// FR-015's record, with every index the driver's request index.
        record: Box<ObligationRecord>,
        /// The scalar harness. Borrow a checked value-clause harness from
        /// [RoutedGeneration::value_clause_harness].
        harness: Option<Box<KaniScalarObligationHarness>>,
    },
    /// Process execution and its terminal record belong to the driver's plugin host.
    Process,
}

/// The output for one routed item.
#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[implements("FR-022-AC-39")]
pub struct RoutedItemOutput {
    /// The driver's request index.
    pub request_index: usize,
    /// The routed backend.
    #[serde(serialize_with = "serialize_candidate")]
    pub backend: Candidate,
    /// Exact admitted record and available source occurrences for this position.
    pub admitted: AdmittedItemAccounting,
    /// The routed kind's output.
    pub output: KindOutput,
}

/// The output of one call.
#[derive(Debug, Default, Eq, PartialEq)]
#[implements("FR-022-AC-39")]
pub struct RoutedGeneration {
    /// One entry per routed item, in ascending request index.
    pub items: Vec<RoutedItemOutput>,
    /// The kinds whose arm rejected its whole group, in built-in order.
    pub rejected: Vec<BackendKind>,
    /// The FR-014 claim map the Kani arm derived for its scalar positions, ascending by node id: the
    /// generated claims of the derivable nodes and a `NoDerivableClaim` claim for each other.
    /// `None` when no scalar positions reached Kani generation.
    pub claim_map: Option<ClaimMap<ExactScalarClaim>>,
    /// The FR-014 oracle crate the Kani arm generated for its group: `Cargo.toml`, `src/lib.rs`
    /// and `claim-map.json`, generated from the group's admitted package roots. Every `Generated`
    /// claim's oracle symbol is defined in its
    /// `src/lib.rs`. `None` when no scalar positions reached Kani generation.
    pub oracle_artifacts: Option<Vec<Artifact>>,
    /// Sealed checked value-clause harnesses by the original driver request index.
    value_clause_harnesses: BTreeMap<usize, KaniV2ClauseObligationHarness>,
    /// The source identity admitted when this generation was built. It scopes persistence reads;
    /// JSON alone cannot create this owner-side context.
    source: Option<ContractSourceV1>,
    /// Digest of the admitted package wire, used only to match a supplied package to this owner.
    package_context: Option<[u8; 32]>,
    /// Private seal of the generated public result fields; never serialized or accepted as
    /// authority by itself.
    origin_digest: Option<[u8; 32]>,
    /// Kani options supplied for this generation, retained to reject cache records from a
    /// different subject or execution bound even when a particular output does not embed them.
    kani_unwind: Option<filament_codegen_kani_gen::kani::abi::KaniUnwind>,
    kani_ceilings: Option<crate::kani::identity::ProofCeilings>,
}

/// Maximum bytes accepted for one persisted routed-generation record.
pub const MAX_PERSISTED_ROUTED_GENERATION_BYTES: usize = MAX_BUNDLE_BYTES;
/// Maximum nested JSON containers accepted in one persisted routed-generation record.
pub const MAX_PERSISTED_ROUTED_GENERATION_DEPTH: usize = 128;
/// Maximum routed items accepted in one persisted routed-generation record.
pub const MAX_PERSISTED_ROUTED_GENERATION_ITEMS: usize = MAX_ARTIFACTS;

/// Why a persisted routed-generation record could not restore its original owner authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[implements("FR-022-AC-39")]
pub enum RoutedGenerationReadError {
    /// No trusted generation result was supplied to restore private generator authority.
    #[error("the original routed-generation authority context is missing")]
    MissingAuthorityContext,
    /// The trusted result was not produced with a matching admitted source package.
    #[error("the routed-generation context does not match the admitted source package")]
    ContextMismatch,
    /// A private harness seal or its retained original generation authority is unavailable.
    #[error("the routed-generation context lacks restorable generator authority")]
    AuthorityUnavailable,
    /// The record differs from the canonical owner-serialized generation result.
    #[error("the persisted record differs from the admitted routed-generation result")]
    RecordMismatch,
    /// The caller changed public result fields after generation.
    #[error("the routed-generation result no longer matches its generation seal")]
    OwnerResultChanged,
    /// The record exceeds its byte ceiling.
    #[error("the persisted routed-generation record exceeds its byte ceiling")]
    RecordTooLarge,
    /// The record exceeds the JSON nesting ceiling.
    #[error("the persisted routed-generation record exceeds its nesting ceiling")]
    DepthExceeded,
    /// The generation result exceeds its item-count ceiling.
    #[error("the routed generation exceeds its item-count ceiling")]
    TooManyItems,
    /// The generation result exceeds its output-byte or artifact-count ceiling.
    #[error("the routed generation exceeds its output ceiling")]
    OutputTooLarge,
    /// The owner could not serialize a generated result as JSON.
    #[error("the routed generation could not be serialized")]
    Encoding,
}

/// A persisted-record source failed before or during owner validation.
#[derive(Debug, thiserror::Error)]
#[implements("FR-022-AC-39")]
pub enum RoutedGenerationSourceError {
    /// The source reported cancellation or an operational read failure.
    #[error("could not read the persisted routed-generation record: {0}")]
    Read(#[source] io::Error),
    /// The bytes were read, but the owner could not restore the generation result.
    #[error(transparent)]
    Record(#[from] RoutedGenerationReadError),
}

impl Serialize for RoutedGeneration {
    #[implements("FR-022-AC-39")]
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut state = serializer.serialize_struct(
            "RoutedGeneration",
            9 + usize::from(!self.value_clause_harnesses.is_empty()),
        )?;
        state.serialize_field("schemaVersion", &"filament.routed-generation/v1")?;
        state.serialize_field("source", &self.source)?;
        state.serialize_field("items", &self.items)?;
        state.serialize_field("rejected", &self.rejected)?;
        state.serialize_field("claimMap", &self.claim_map)?;
        state.serialize_field("oracleArtifacts", &self.oracle_artifacts)?;
        state.serialize_field("kaniSubjectPath", &Option::<String>::None)?;
        state.serialize_field("kaniUnwind", &self.kani_unwind)?;
        state.serialize_field("kaniCeilings", &self.kani_ceilings)?;
        if !self.value_clause_harnesses.is_empty() {
            let harnesses: BTreeMap<_, _> = self
                .value_clause_harnesses
                .iter()
                .map(|(index, harness)| {
                    (
                        *index,
                        ValueClauseHarnessRecord {
                            identity: &harness.identity,
                            rust: &harness.rust,
                            record: &harness.record,
                        },
                    )
                })
                .collect();
            state.serialize_field("valueClauseHarnesses", &harnesses)?;
        }
        state.end()
    }
}

#[derive(Serialize)]
struct ValueClauseHarnessRecord<'a> {
    identity: &'a V2ClauseObligationIdentity,
    rust: &'a Artifact,
    record: &'a Artifact,
}

impl RoutedGeneration {
    /// Borrow the sealed checked value-clause harness emitted for this driver request index.
    #[must_use]
    pub fn value_clause_harness(
        &self,
        request_index: usize,
    ) -> Option<&KaniV2ClauseObligationHarness> {
        self.value_clause_harnesses.get(&request_index)
    }

    /// Encode this generated result using its canonical owner serialization.
    ///
    /// The record contains result data only. The private harness package, replay body and scalar
    /// seals remain in the owner value and are never granted by serialized members.
    ///
    /// # Errors
    /// Returns a typed refusal if the output is over its bounds, its public result changed since
    /// generation, or its private authority is unavailable.
    #[implements("FR-022-AC-39")]
    pub fn to_persisted_json(&self) -> Result<String, RoutedGenerationReadError> {
        self.validate_restore_authority()?;
        let bytes = self.serialize_bounded()?;
        let actual_digest: [u8; 32] = Sha256::digest(&bytes).into();
        match self.origin_digest {
            Some(expected) if expected == actual_digest => {}
            Some(_) => return Err(RoutedGenerationReadError::OwnerResultChanged),
            None => return Err(RoutedGenerationReadError::AuthorityUnavailable),
        }
        String::from_utf8(bytes).map_err(|_| RoutedGenerationReadError::Encoding)
    }

    /// Read a persisted result by matching it to an admitted generation owner.
    ///
    /// The reader intentionally does not deserialize authority-bearing fields. It requires the
    /// original owner context and package, compares the record with the owner's canonical
    /// serialization, then restores by cloning the owner and its `Arc`-backed package authority.
    /// A record or package digest by itself cannot create that authority.
    ///
    /// # Errors
    /// Returns a typed refusal for missing or mismatched authority, malformed/different records,
    /// or quota violations.
    #[implements("FR-022-AC-39")]
    pub fn from_persisted_json(
        record: &str,
        authority: Option<Self>,
        package: &ContractPackageV1,
    ) -> Result<Self, RoutedGenerationReadError> {
        if record.len() > MAX_PERSISTED_ROUTED_GENERATION_BYTES {
            return Err(RoutedGenerationReadError::RecordTooLarge);
        }
        validate_json_depth(record.as_bytes())?;
        let Some(authority) = authority else {
            return Err(RoutedGenerationReadError::MissingAuthorityContext);
        };
        if authority.source.as_ref() != Some(&package.wire().package.source) {
            return Err(RoutedGenerationReadError::ContextMismatch);
        }
        if authority.package_context != package_context_digest(package) {
            return Err(RoutedGenerationReadError::ContextMismatch);
        }
        let expected = authority.to_persisted_json()?;
        if record.as_bytes() != expected.as_bytes() {
            return Err(RoutedGenerationReadError::RecordMismatch);
        }
        authority.restore_authority_owned()
    }

    /// Read a bounded persisted record while retaining the source's original I/O error.
    ///
    /// # Errors
    /// Returns `Read` with the original error kind/source on cancellation or I/O failure, and
    /// `Record` for a malformed, oversized, mismatched, or unauthorized record.
    #[implements("FR-022-AC-39")]
    pub fn read_persisted_json<R: Read>(
        mut reader: R,
        authority: Option<Self>,
        package: &ContractPackageV1,
    ) -> Result<Self, RoutedGenerationSourceError> {
        let mut bytes = Vec::new();
        let mut chunk = [0_u8; 8 * 1024];
        loop {
            let remaining = MAX_PERSISTED_ROUTED_GENERATION_BYTES - bytes.len();
            let requested = chunk.len().min(remaining.saturating_add(1));
            let read = reader
                .read(&mut chunk[..requested])
                .map_err(RoutedGenerationSourceError::Read)?;
            if read == 0 {
                break;
            }
            if read > remaining {
                return Err(RoutedGenerationReadError::RecordTooLarge.into());
            }
            bytes.extend_from_slice(&chunk[..read]);
        }
        let record =
            std::str::from_utf8(&bytes).map_err(|_| RoutedGenerationReadError::Encoding)?;
        Self::from_persisted_json(record, authority, package).map_err(Into::into)
    }

    #[implements("FR-022-AC-39")]
    fn serialize_bounded(&self) -> Result<Vec<u8>, RoutedGenerationReadError> {
        let (artifact_count, output_bytes) = self.output_usage()?;
        if self.items.len() > MAX_PERSISTED_ROUTED_GENERATION_ITEMS {
            return Err(RoutedGenerationReadError::TooManyItems);
        }
        if artifact_count > MAX_ARTIFACTS || output_bytes > MAX_BUNDLE_BYTES {
            return Err(RoutedGenerationReadError::OutputTooLarge);
        }
        let mut writer = BoundedJsonWriter::new();
        match serde_json::to_writer(&mut writer, self) {
            Ok(()) => Ok(writer.bytes),
            Err(_) if writer.exceeded => Err(RoutedGenerationReadError::RecordTooLarge),
            Err(_) => Err(RoutedGenerationReadError::Encoding),
        }
    }

    #[implements("FR-022-AC-39")]
    fn seal_generated_result(&mut self) {
        self.origin_digest = self
            .serialize_bounded()
            .ok()
            .map(|bytes| Sha256::digest(bytes).into());
    }

    #[implements("FR-022-AC-39")]
    fn output_usage(&self) -> Result<(usize, usize), RoutedGenerationReadError> {
        let mut artifacts = 0_usize;
        let mut bytes = 0_usize;
        let mut add_artifact = |artifact: &Artifact| {
            artifacts = artifacts
                .checked_add(1)
                .ok_or(RoutedGenerationReadError::OutputTooLarge)?;
            bytes = bytes
                .checked_add(artifact.path.len())
                .and_then(|total| total.checked_add(artifact.contents.len()))
                .ok_or(RoutedGenerationReadError::OutputTooLarge)?;
            Ok::<(), RoutedGenerationReadError>(())
        };
        for item in &self.items {
            if let KindOutput::Kani {
                harness: Some(harness),
                ..
            } = &item.output
            {
                add_artifact(&harness.rust)?;
                add_artifact(&harness.record)?;
            }
        }
        for harness in self.value_clause_harnesses.values() {
            add_artifact(&harness.rust)?;
            add_artifact(&harness.record)?;
        }
        if let Some(output) = &self.oracle_artifacts {
            for artifact in output {
                add_artifact(artifact)?;
            }
        }
        Ok((artifacts, bytes))
    }

    #[implements("FR-022-AC-39")]
    fn validate_restore_authority(&self) -> Result<(), RoutedGenerationReadError> {
        if self.source.is_none() || self.package_context.is_none() {
            return Err(RoutedGenerationReadError::AuthorityUnavailable);
        }
        for item in &self.items {
            if let KindOutput::Kani {
                harness: Some(harness),
                ..
            } = &item.output
            {
                if harness.restore_persisted_authority().is_none() {
                    return Err(RoutedGenerationReadError::AuthorityUnavailable);
                }
            }
        }
        if self
            .value_clause_harnesses
            .values()
            .any(|harness| !harness.has_valid_provenance())
        {
            return Err(RoutedGenerationReadError::AuthorityUnavailable);
        }
        Ok(())
    }

    #[implements("FR-022-AC-39")]
    fn restore_authority_owned(mut self) -> Result<Self, RoutedGenerationReadError> {
        self.validate_restore_authority()?;
        for item in &mut self.items {
            if let KindOutput::Kani {
                harness: Some(harness),
                ..
            } = &mut item.output
            {
                **harness = harness
                    .restore_persisted_authority()
                    .ok_or(RoutedGenerationReadError::AuthorityUnavailable)?;
            }
        }
        Ok(self)
    }
}

#[implements("FR-022-AC-39")]
fn validate_json_depth(bytes: &[u8]) -> Result<(), RoutedGenerationReadError> {
    let mut depth = 0_usize;
    let mut in_string = false;
    let mut escaped = false;
    for byte in bytes {
        if in_string {
            if escaped {
                escaped = false;
            } else if *byte == b'\\' {
                escaped = true;
            } else if *byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'{' | b'[' => {
                depth = depth
                    .checked_add(1)
                    .ok_or(RoutedGenerationReadError::DepthExceeded)?;
                if depth > MAX_PERSISTED_ROUTED_GENERATION_DEPTH {
                    return Err(RoutedGenerationReadError::DepthExceeded);
                }
            }
            b'}' | b']' => {
                let Some(next) = depth.checked_sub(1) else {
                    return Err(RoutedGenerationReadError::RecordMismatch);
                };
                depth = next;
            }
            _ => {}
        }
    }
    if in_string || depth != 0 {
        return Err(RoutedGenerationReadError::RecordMismatch);
    }
    Ok(())
}

#[implements("FR-022-AC-39")]
fn package_context_digest(package: &ContractPackageV1) -> Option<[u8; 32]> {
    let ceiling = u64::try_from(MAX_BUNDLE_BYTES).ok()?;
    filament_codegen_core::core::canonical::content_digest_with_limits(
        package.wire(),
        filament_canonical::Limits::new(ceiling),
    )
    .ok()
}

/// Bounded writer used before a persisted record can allocate beyond its byte allowance.
#[implements("FR-022-AC-39")]
struct BoundedJsonWriter {
    bytes: Vec<u8>,
    exceeded: bool,
}

impl BoundedJsonWriter {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            exceeded: false,
        }
    }
}

impl Write for BoundedJsonWriter {
    #[implements("FR-022-AC-39")]
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let Some(length) = self.bytes.len().checked_add(bytes.len()) else {
            self.exceeded = true;
            return Err(io::Error::other("routed-generation byte limit"));
        };
        if length > MAX_PERSISTED_ROUTED_GENERATION_BYTES {
            self.exceeded = true;
            return Err(io::Error::other("routed-generation byte limit"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A whole-call refusal; nothing is generated.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RoutedGenerationError {
    /// The caller's request owner stopped bounded scalar preparation.
    Stopped(Stop),
    /// A Kani claim needs an operation view that was not authenticated against its V2 source.
    UnauthenticatedOperationView {
        /// The routed driver's request index.
        request_index: usize,
        /// Exact represented operation node without an admitted view.
        node_id: CheckedNodeId,
    },
    /// A routed item names an accounting-only driver position.
    ExcludedDriverIndex {
        /// Original driver request index.
        request_index: usize,
        /// Exact key of the excluded position.
        node_id: CheckedNodeId,
    },
    /// The routed scalar selection is absent or differs from the admitted driver position.
    ScalarSelectionMismatch {
        /// The offending driver request index.
        request_index: usize,
    },
    /// A routed item's requirement or its keyed record disagrees with the authenticated
    /// selection or with the item's projection.
    RequirementRecord {
        /// The offending driver request index.
        request_index: usize,
        /// The item's occurrence, or `None` when the item carries no requirement.
        occurrence: Option<RequirementOccurrence>,
        /// What disagrees; boxed to keep the whole-call error small.
        mismatch: Box<RequirementRecordMismatch>,
    },
    /// Request positions or keys disagree with admitted FR-330 accounting.
    Package(PackageRequestError),
    /// Direct generation from the admitted package failed as a whole.
    ContractScalar(Box<ContractScalarError>),
    /// The routed kind is not the kind the backend's identity converts to.
    BackendKindDisagrees {
        /// The item's request index.
        request_index: usize,
        /// The routed backend.
        backend: Candidate,
        /// The routed kind.
        routed: BackendKind,
        /// The kind implied by the routed identity, or `None` for an unknown linked identity.
        converted: Option<BackendKind>,
    },
    /// Two routed items share one request index.
    DuplicateRequestIndex {
        /// The shared index.
        request_index: usize,
    },
    /// A routed item's kind has no supplied context.
    MissingKindContext {
        /// The kind.
        kind: BackendKind,
    },
    /// Two harnesses the Kani arm emitted share one proof symbol, so a record's
    /// `Supported { harness_symbol }` cannot name one of them.
    DuplicateHarness {
        /// The `module::harness` path of the second harness with the shared symbol.
        harness: HarnessPath,
    },
    /// FR-015 reported a number of records other than the Kani group's item count, so a record
    /// cannot be paired with its item.
    KaniRecordCountMismatch {
        /// The number of records reported.
        records: usize,
        /// The number of items in the Kani group.
        items: usize,
    },
    /// FR-015 reported a `DuplicateItem` whose `first_index` is not a position in the Kani group,
    /// so it cannot be rewritten to a request index.
    KaniDuplicatePositionOutOfRange {
        /// The position the record named.
        first_index: usize,
        /// The number of items in the Kani group.
        items: usize,
    },
    /// The Kani arm refused its group as a whole.
    Kani(KaniObligationError),
}

/// The harnesses by proof symbol, which is what a record's `Supported` disposition names. Two
/// harnesses with one symbol are a typed refusal: collecting them into the map would keep the last
/// and silently drop the first (AD-004 L-10).
fn index_harnesses(
    harnesses: Vec<KaniScalarObligationHarness>,
) -> Result<BTreeMap<HarnessSymbol, KaniScalarObligationHarness>, RoutedGenerationError> {
    let mut indexed = BTreeMap::new();
    for harness in harnesses {
        match indexed.entry(harness.identity.harness_symbol.clone()) {
            Entry::Occupied(_) => {
                return Err(RoutedGenerationError::DuplicateHarness {
                    harness: harness.identity.harness_path(),
                });
            }
            Entry::Vacant(slot) => {
                slot.insert(harness);
            }
        }
    }
    Ok(indexed)
}

/// What one kind's arm produced.
struct ArmOutput {
    outputs: Vec<ArmItemOutput>,
    rejected: bool,
}

struct KaniArmOutput {
    arm: ArmOutput,
    scalar_oracles: Option<ExactScalarOracles>,
    value_clause_harnesses: BTreeMap<usize, KaniV2ClauseObligationHarness>,
}

/// Backend output before the one admitted accounting envelope is attached.
struct ArmItemOutput {
    request_index: usize,
    backend: Candidate,
    output: KindOutput,
}

/// Runs the generation arm of every routed item's backend kind.
///
/// Refusals are checked in the order kind disagreement, duplicate request index, missing context,
/// then excluded driver index, before anything is generated.
///
/// Trace: TC-033
// Implements: FR-022
#[implements("FR-022-AC-39")]
pub fn generate_routed(
    generation: &mut GenerationContext,
    source: &filament_contract_model::CheckedPackageV2,
    package: &ContractPackageV1,
    positions: &[ContractRequestPosition],
    routed: &[RoutedGenerationItem],
    contexts: &GenerationContexts<'_>,
) -> Result<RoutedGeneration, RoutedGenerationError> {
    generate_routed_with_integer_policy(
        generation, source, package, positions, routed, contexts, false, None,
    )
}

/// Generate routed Kani scalar claims with the owner route's admitted context, so an enum
/// comparison node is generated per FR-049 instead of settling `OperationNotRendered`. Every other
/// family and every record it produces is as [`generate_routed`] (or, with `native`, as
/// [`generate_routed_native`]) produces it.
#[implements("FR-022-AC-39")]
pub fn generate_routed_admitted(
    generation: &mut GenerationContext,
    source: &filament_contract_model::CheckedPackageV2,
    package: &ContractPackageV1,
    positions: &[ContractRequestPosition],
    routed: &[RoutedGenerationItem],
    contexts: &GenerationContexts<'_>,
    admitted: &crate::replay::AdmittedContext,
    native: bool,
) -> Result<RoutedGeneration, RoutedGenerationError> {
    generate_routed_with_integer_policy(
        generation,
        source,
        package,
        positions,
        routed,
        contexts,
        native,
        Some(admitted),
    )
}

/// Generate routed Kani scalar claims with the kernel-admitted native integer
/// policy. Capacity ineligibility retains a typed unsupported disposition.
#[implements("FR-022-AC-39")]
pub fn generate_routed_native(
    generation: &mut GenerationContext,
    source: &filament_contract_model::CheckedPackageV2,
    package: &ContractPackageV1,
    positions: &[ContractRequestPosition],
    routed: &[RoutedGenerationItem],
    contexts: &GenerationContexts<'_>,
) -> Result<RoutedGeneration, RoutedGenerationError> {
    generate_routed_with_integer_policy(
        generation, source, package, positions, routed, contexts, true, None,
    )
}

#[implements("FR-022-AC-39")]
fn generate_routed_with_integer_policy(
    generation: &mut GenerationContext,
    source: &filament_contract_model::CheckedPackageV2,
    package: &ContractPackageV1,
    positions: &[ContractRequestPosition],
    routed: &[RoutedGenerationItem],
    contexts: &GenerationContexts<'_>,
    native: bool,
    admitted_context: Option<&crate::replay::AdmittedContext>,
) -> Result<RoutedGeneration, RoutedGenerationError> {
    let mut ordered = routed.iter().collect::<Vec<_>>();
    ordered.sort_by(|a, b| {
        (a.request_index, &a.backend, a.kind.index()).cmp(&(
            b.request_index,
            &b.backend,
            b.kind.index(),
        ))
    });
    refuse_inconsistent_routing(&ordered, contexts)?;
    let mut lent = BTreeMap::new();
    for proof in contexts.proof_jobs {
        let request_index = proof.routed.request_index;
        let selected = ordered
            .binary_search_by_key(&request_index, |item| item.request_index)
            .ok()
            .map(|position| ordered[position]);
        if !std::ptr::eq(proof.loan.original.original().package(), source)
            || selected.is_none_or(|item| !std::ptr::eq(item, proof.routed))
            || lent.insert(request_index, proof.loan).is_some()
        {
            return Err(RoutedGenerationError::Package(
                PackageRequestError::Position { request_index },
            ));
        }
    }
    let package_items = PackageItems::new(
        source,
        package,
        positions,
        generation.bounds(),
        generation.storage(),
    )
    .map_err(RoutedGenerationError::Package)?;

    for item in &ordered {
        if let Some(node_id) = package_items.excluded_node(item.request_index) {
            return Err(RoutedGenerationError::ExcludedDriverIndex {
                request_index: item.request_index,
                node_id: node_id.clone(),
            });
        }
    }

    for item in &ordered {
        if item.kind == BackendKind::Kani {
            let selected = package_items.result_selection(item.request_index);
            if item.checked_value_clause.is_some() {
                if selected != Some(&ContractDriverResultSelection::NotApplicable)
                    || item.scalar_selection.is_some()
                {
                    return Err(RoutedGenerationError::ScalarSelectionMismatch {
                        request_index: item.request_index,
                    });
                }
                continue;
            }
            if selected
                != item
                    .scalar_selection
                    .as_ref()
                    .map(|(_, selection)| selection)
                || item
                    .scalar_selection
                    .as_ref()
                    .is_some_and(|(source, _)| source != &package.wire().package.source)
                || selected.is_some_and(|selection| {
                    matches!(selection, ContractDriverResultSelection::OwnResult { .. })
                        && !crate::oracle::scalar::valid_selected_scalar_result(
                            package,
                            &package_items,
                            item.request_index,
                            &item.node_id,
                            selection,
                        )
                })
            {
                return Err(RoutedGenerationError::ScalarSelectionMismatch {
                    request_index: item.request_index,
                });
            }
        }
    }

    if let Some(records) = contexts.kani.as_ref().map(|kani| kani.requirement_records) {
        for item in ordered
            .iter()
            .filter(|item| item.kind == BackendKind::Kani && item.checked_value_clause.is_none())
        {
            check_requirement_record(item, records, package, &package_items)?;
        }
    }

    let mut items = Vec::with_capacity(ordered.len());
    let mut admitted_by_index = BTreeMap::new();
    let mut lowered = Vec::with_capacity(ordered.len());
    for item in ordered {
        let admitted = package_items
            .at(item.request_index, &item.node_id)
            .map_err(RoutedGenerationError::Package)?;
        admitted_by_index.insert(item.request_index, admitted.accounting());
        match admitted {
            PackageItem::Lowered {
                closure,
                occurrences,
                ..
            } => {
                if item.kind == BackendKind::Kani {
                    if let Some((_, obligation)) = &item.checked_value_clause {
                        check_value_clause_occurrence(
                            item,
                            obligation,
                            occurrences,
                            &package_items,
                        )?;
                    } else {
                        check_scalar_operation_views(item, package, &closure)?;
                    }
                }
                lowered.push(item);
            }
            PackageItem::Refused { .. } => items.push(ArmItemOutput {
                request_index: item.request_index,
                backend: item.backend.clone(),
                output: KindOutput::PackageRefused,
            }),
        }
    }
    let mut rejected = Vec::new();
    let mut claim_map = None;
    let mut oracle_artifacts = None;
    let mut value_clause_harnesses = BTreeMap::new();
    let kinds = lowered
        .iter()
        .map(|item| item.kind.clone())
        .collect::<BTreeSet<_>>();
    for kind in kinds {
        let group = lowered
            .iter()
            .copied()
            .filter(|item| item.kind == kind)
            .collect::<Vec<_>>();
        if group.is_empty() {
            continue;
        }
        let arm = match &kind {
            BackendKind::Kani => {
                let generated = generate_kani(
                    generation,
                    source,
                    package,
                    positions,
                    &group,
                    (contexts.kani, &lent),
                    native,
                    admitted_context,
                )?;
                if let Some(oracles) = generated.scalar_oracles {
                    claim_map = Some(oracles.claim_map);
                    oracle_artifacts = Some(oracles.artifacts);
                }
                value_clause_harnesses = generated.value_clause_harnesses;
                generated.arm
            }
            BackendKind::Process(_) => ArmOutput {
                outputs: group
                    .iter()
                    .map(|item| ArmItemOutput {
                        request_index: item.request_index,
                        backend: item.backend.clone(),
                        output: KindOutput::Process,
                    })
                    .collect(),
                rejected: false,
            },
        };
        if arm.rejected {
            rejected.push(kind);
        }
        items.extend(arm.outputs);
    }
    items.sort_by_key(|item| item.request_index);
    let items = items
        .into_iter()
        .map(|item| {
            let admitted = admitted_by_index.remove(&item.request_index).ok_or(
                RoutedGenerationError::Package(PackageRequestError::Position {
                    request_index: item.request_index,
                }),
            )?;
            Ok(RoutedItemOutput {
                request_index: item.request_index,
                backend: item.backend,
                admitted,
                output: item.output,
            })
        })
        .collect::<Result<Vec<_>, RoutedGenerationError>>()?;
    let mut generation = RoutedGeneration {
        items,
        rejected,
        claim_map,
        oracle_artifacts,
        value_clause_harnesses,
        source: Some(package.wire().package.source.clone()),
        package_context: package_context_digest(package),
        origin_digest: None,
        kani_unwind: contexts.kani.map(|context| context.unwind),
        kani_ceilings: contexts.kani.map(|context| context.ceilings),
    };
    generation.seal_generated_result();
    Ok(generation)
}

fn check_value_clause_occurrence(
    item: &RoutedGenerationItem,
    obligation: &ObligationIdentity,
    occurrences: &[filament_contract_model::CheckedSourceMapEntry],
    package_items: &PackageItems<'_>,
) -> Result<(), RoutedGenerationError> {
    let occurrence = value_clause_occurrence(item)?;
    if package_items.same_source_node(&item.node_id, &occurrence.node_id)
        && occurrences
            .iter()
            .any(|entry| entry.role == occurrence.role && entry.ordinal == occurrence.ordinal)
        && u64::from(obligation.ordinal()) == occurrence.ordinal
        && obligation.occurrence_role().is_none()
    {
        return Ok(());
    }
    Err(RoutedGenerationError::RequirementRecord {
        request_index: item.request_index,
        occurrence: Some(occurrence.clone()),
        mismatch: Box::new(RequirementRecordMismatch::OccurrenceNotSelected),
    })
}

fn value_clause_occurrence(
    item: &RoutedGenerationItem,
) -> Result<&RequirementOccurrence, RoutedGenerationError> {
    item.requirement
        .as_ref()
        .map(|requirement| &requirement.occurrence)
        .ok_or_else(|| RoutedGenerationError::RequirementRecord {
            request_index: item.request_index,
            occurrence: None,
            mismatch: Box::new(RequirementRecordMismatch::RequirementMissing),
        })
}

fn check_scalar_operation_views(
    item: &RoutedGenerationItem,
    package: &ContractPackageV1,
    closure: &filament_contract_model::ContractReachedClosureV1<'_>,
) -> Result<(), RoutedGenerationError> {
    for reached in &closure.nodes {
        let node_id = &reached.node.node_id;
        let Some(CheckedTerm::Application { operation, .. }) = package.term(node_id) else {
            continue;
        };
        let needs_view = match operation.identity() {
            Some("filament.op.state.clause" | "filament.op.record.project") => true,
            Some(identity) => {
                crate::oracle::scalar::derive::needs_authenticated_operation_view(identity)
            }
            None => false,
        };
        if !needs_view {
            continue;
        }
        operation
            .mode()
            .map_err(|_| RoutedGenerationError::UnauthenticatedOperationView {
                request_index: item.request_index,
                node_id: node_id.clone(),
            })?;
    }
    Ok(())
}

/// Checks one routed Kani item's requirement and its keyed record against the authenticated
/// selection, in the order FR-022 fixes. The selection was already authenticated against the
/// admitted driver position; these checks compare the FSL projection with it.
fn check_requirement_record(
    item: &RoutedGenerationItem,
    records: &RequirementRecords,
    package: &ContractPackageV1,
    package_items: &PackageItems<'_>,
) -> Result<(), RoutedGenerationError> {
    let refuse = |occurrence: Option<&RoutedRequirement>, mismatch| {
        Err(RoutedGenerationError::RequirementRecord {
            request_index: item.request_index,
            occurrence: occurrence.map(|requirement| requirement.occurrence.clone()),
            mismatch: Box::new(mismatch),
        })
    };
    let same_occurrence = |left: &RequirementOccurrence, right: &RequirementOccurrence| {
        left.role == right.role
            && left.ordinal == right.ordinal
            && package_items.same_source_node(&left.node_id, &right.node_id)
    };
    let same_conversion = |left: &Option<RequirementOccurrence>,
                           right: &Option<RequirementOccurrence>| match (
        left, right,
    ) {
        (Some(left), Some(right)) => same_occurrence(left, right),
        (None, None) => true,
        _ => false,
    };
    let requirement = item.requirement.as_ref();
    let Some(
        selection @ ContractDriverResultSelection::OwnResult {
            application,
            conversion,
        },
    ) = package_items.result_selection(item.request_index)
    else {
        let has_records = records
            .occurrences()
            .any(|key| package_items.same_source_node(&key.node_id, &item.node_id));
        return if has_records || requirement.is_some() {
            refuse(
                requirement,
                RequirementRecordMismatch::OccurrenceNotSelected,
            )
        } else {
            Ok(())
        };
    };
    let Some(requirement) = requirement else {
        return refuse(None, RequirementRecordMismatch::RequirementMissing);
    };
    let Some(record) = records.get(&requirement.occurrence) else {
        return refuse(Some(requirement), RequirementRecordMismatch::RecordMissing);
    };
    let selected_application = RequirementOccurrence::from(application);
    if !same_occurrence(&requirement.occurrence, &selected_application) {
        return refuse(
            Some(requirement),
            RequirementRecordMismatch::ApplicationMismatch {
                selected: selected_application,
            },
        );
    }
    let selected_bound = crate::oracle::scalar::selected_result_bound(
        package,
        package_items,
        item.request_index,
        &item.node_id,
        selection,
    )
    .map_err(RoutedGenerationError::Package)?;
    if !package_items.same_source_node(&requirement.result_bound, &record.result_bound)
        || selected_bound
            .as_ref()
            .is_some_and(|bound| !package_items.same_source_node(bound, &record.result_bound))
    {
        return refuse(
            Some(requirement),
            RequirementRecordMismatch::ResultBoundMismatch {
                item: requirement.result_bound.clone(),
                record: record.result_bound.clone(),
                selected: selected_bound,
            },
        );
    }
    let selected_conversion = conversion.as_ref().map(RequirementOccurrence::from);
    if !same_conversion(&requirement.conversion_context, &record.conversion_context)
        || !same_conversion(&record.conversion_context, &selected_conversion)
    {
        return refuse(
            Some(requirement),
            RequirementRecordMismatch::ConversionContextMismatch {
                item: requirement.conversion_context.clone(),
                record: record.conversion_context.clone(),
                selected: selected_conversion,
            },
        );
    }
    let same_path = requirement.path_condition.len() == record.path_condition.len()
        && requirement
            .path_condition
            .iter()
            .zip(&record.path_condition)
            .all(|(left, right)| {
                left.holds == right.holds && same_occurrence(&left.occurrence, &right.occurrence)
            });
    if !same_path {
        return refuse(
            Some(requirement),
            RequirementRecordMismatch::PathConditionMismatch {
                item: requirement.path_condition.clone(),
                record: record.path_condition.clone(),
            },
        );
    }
    if let Some(guard) = requirement.path_condition.iter().find(|guard| {
        !package_items.has_context_root(item.request_index, &guard.occurrence.node_id)
    }) {
        return refuse(
            Some(requirement),
            RequirementRecordMismatch::GuardContextMissing {
                guard: guard.occurrence.clone(),
            },
        );
    }
    Ok(())
}

/// The three whole-call refusals, in their fixed order.
fn refuse_inconsistent_routing(
    ordered: &[&RoutedGenerationItem],
    contexts: &GenerationContexts<'_>,
) -> Result<(), RoutedGenerationError> {
    for item in ordered {
        let converted = match &item.kind {
            BackendKind::Kani => BackendKind::from_identity(item.backend.id().as_str()),
            BackendKind::Process(_) => Some(BackendKind::Process(
                crate::routed::capability::BackendId(item.backend.id().as_str().to_owned()),
            )),
        };
        if converted.as_ref() != Some(&item.kind) {
            return Err(RoutedGenerationError::BackendKindDisagrees {
                request_index: item.request_index,
                backend: item.backend.clone(),
                routed: item.kind.clone(),
                converted,
            });
        }
    }
    if let Some(pair) = ordered
        .windows(2)
        .find(|pair| pair[0].request_index == pair[1].request_index)
    {
        return Err(RoutedGenerationError::DuplicateRequestIndex {
            request_index: pair[0].request_index,
        });
    }
    if let Some(item) = ordered.iter().find(|item| !contexts.has(&item.kind)) {
        return Err(RoutedGenerationError::MissingKindContext {
            kind: item.kind.clone(),
        });
    }
    Ok(())
}

/// Negotiate all routed Kani positions as one ascending request group.
fn generate_kani(
    generation: &mut GenerationContext,
    source: &filament_contract_model::CheckedPackageV2,
    package: &ContractPackageV1,
    positions: &[ContractRequestPosition],
    group: &[&RoutedGenerationItem],
    inputs: (
        Option<KaniGenerationContext<'_>>,
        &BTreeMap<usize, CheckedProgramLoan<'_>>,
    ),
    native: bool,
    admitted_context: Option<&crate::replay::AdmittedContext>,
) -> Result<KaniArmOutput, RoutedGenerationError> {
    let (context, proof_jobs) = inputs;
    let Some(context) = context else {
        return Err(RoutedGenerationError::MissingKindContext {
            kind: BackendKind::Kani,
        });
    };
    let scalar_positions = group
        .iter()
        .filter(|item| item.checked_value_clause.is_none())
        .map(|item| item.request_index)
        .collect::<Vec<_>>();
    let (mut scalar_oracles, claim_indexes) = if scalar_positions.is_empty() {
        (None, Vec::new())
    } else {
        let (oracles, indexes) = generate_contract_scalar_oracles(
            source,
            package,
            positions,
            &scalar_positions,
            generation.bounds(),
            generation.storage(),
        )
        .map_err(|error| RoutedGenerationError::ContractScalar(Box::new(error)))?;
        (Some(oracles), indexes)
    };
    let mut claim_indexes = claim_indexes.into_iter();
    let declarations = value_clause_declaration_names(source, group);
    let items = group
        .iter()
        .map(|item| {
            if let Some((declaration, obligation)) = &item.checked_value_clause {
                let rule = SelectedCheckedRule {
                    package: source,
                    occurrence: value_clause_occurrence(item)?,
                    name: declarations.get(declaration).copied().unwrap_or_default(),
                    kind: CheckedRuleKind::ValueClause,
                };
                return Ok(rule.with_inputs(CheckedRuleInputs::ValueClause {
                    declaration,
                    obligation,
                    proof: proof_jobs.get(&item.request_index).copied(),
                }));
            }
            let (Some((_, result_selection)), Some(oracles), Some(claim_index)) = (
                &item.scalar_selection,
                &scalar_oracles,
                claim_indexes.next(),
            ) else {
                return Err(RoutedGenerationError::ContractScalar(Box::new(
                    ContractScalarError::Request(PackageRequestError::Position {
                        request_index: item.request_index,
                    }),
                )));
            };
            Ok(ObligationItem::ScalarClaim {
                source,
                package,
                claim_map: &oracles.claim_map,
                node_id: &item.node_id,
                claim_index,
                result_selection,
                path_condition: item
                    .requirement
                    .as_ref()
                    .map_or(Default::default(), |requirement| {
                        requirement.path_condition.as_slice()
                    }),
                requirement_occurrence: item
                    .requirement
                    .as_ref()
                    .map(|requirement| &requirement.occurrence),
            })
        })
        .collect::<Result<Vec<_>, RoutedGenerationError>>()?;
    let request = KaniObligationRequest {
        ceilings: context.ceilings,
        items: &items,
        unwind: context.unwind,
    };
    let outcome = if native {
        negotiate_kani_native_obligations(generation, &request)
    } else {
        negotiate_kani_obligations(generation, &request)
    }
    .map_err(RoutedGenerationError::Kani)?;

    // Clause proofs in different modules can share a harness symbol. The checked-rule
    // outcome associates them with the original Kani request position.
    let value_clause_harnesses = group
        .iter()
        .enumerate()
        .filter_map(
            |(position, item)| match outcome.checked_rule_harness(position) {
                Some(CheckedRuleHarness::ValueClause(harness)) => {
                    Some((item.request_index, harness.clone()))
                }
                _ => None,
            },
        )
        .collect();

    // FR-015 reports exactly one record per item, numbered by position in `group` (the loop index
    // in `negotiate_kani_obligations`), and a `DuplicateItem`'s `first_index` is an earlier
    // position. So `records` and `group` pair one to one; a position outside `group` is refused.
    let (records, mut harnesses, rejected) = match outcome {
        KaniObligationOutcome::Emitted {
            mut records,
            mut scalar_harnesses,
            ..
        } => {
            settle_float_items(
                source,
                context,
                group,
                generation.bounds(),
                generation.storage(),
                &mut records,
                &mut scalar_harnesses,
            )?;
            if let Some(admitted) = admitted_context {
                settle_enum_items(
                    source,
                    admitted,
                    context,
                    group,
                    generation.bounds(),
                    generation.storage(),
                    &mut records,
                    &mut scalar_harnesses,
                )?;
            }
            if native {
                let mut selections = BTreeMap::new();
                for (record, item) in records.iter().zip(&items) {
                    let ObligationItem::ScalarClaim { claim_index, .. } = item else {
                        continue;
                    };
                    let ObligationDisposition::Supported { harness_symbol } = &record.disposition
                    else {
                        continue;
                    };
                    let selection = scalar_harnesses
                        .iter()
                        .find(|harness| harness.identity.harness_symbol == *harness_symbol)
                        .and_then(|harness| harness.identity.native_integer_selection.clone());
                    if let Some(selection) = selection {
                        selections.insert(*claim_index, selection);
                    }
                }
                if let Some(oracles) = &mut scalar_oracles {
                    crate::oracle::scalar::render::publish_native_scalar_artifacts(
                        &mut oracles.claim_map,
                        &mut oracles.artifacts,
                        &selections,
                    )
                    .map_err(|error| {
                        RoutedGenerationError::ContractScalar(Box::new(
                            ContractScalarError::Oracle(error),
                        ))
                    })?;
                }
            }
            (records, index_harnesses(scalar_harnesses)?, false)
        }
        KaniObligationOutcome::Rejected { records } => (records, BTreeMap::new(), true),
    };
    if let Some(oracles) = &scalar_oracles {
        for harness in harnesses.values_mut() {
            harness.bind_artifact_package(&oracles.artifacts);
        }
    }
    let outputs = route_records(records, group, &mut harnesses)?;
    Ok(KaniArmOutput {
        arm: ArmOutput { outputs, rejected },
        scalar_oracles,
        value_clause_harnesses,
    })
}

fn value_clause_declaration_names<'a>(
    source: &'a filament_contract_model::CheckedPackageV2,
    group: &[&RoutedGenerationItem],
) -> BTreeMap<&'a CheckedNodeId, &'a str> {
    let declarations = group
        .iter()
        .filter_map(|item| item.checked_value_clause.as_ref().map(|(node, _)| node))
        .collect::<BTreeSet<_>>();
    if declarations.is_empty() {
        return BTreeMap::new();
    }
    source
        .resolved_graph()
        .nodes
        .iter()
        .filter(|node| declarations.contains(&node.node_id))
        .filter_map(|node| {
            let name = node.declaration.as_ref()?.qualified_name.last()?;
            Some((&node.node_id, name.as_ref()))
        })
        .collect()
}

/// Replaces the `OperationNotRendered` record of each float comparison and arithmetic item with its
/// FR-053 disposition: a supported record and harness for a comparison, or a typed refusal naming
/// its capability with no harness. A record of any other disposition or family is left exactly as
/// negotiation produced it.
fn settle_float_items(
    source: &filament_contract_model::CheckedPackageV2,
    context: KaniGenerationContext<'_>,
    group: &[&RoutedGenerationItem],
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
    records: &mut [ObligationRecord],
    harnesses: &mut Vec<KaniScalarObligationHarness>,
) -> Result<(), RoutedGenerationError> {
    use crate::kani::generate::{
        float_scalar::{
            generate_float_scalar_harness, is_float_row_identity, FloatScalarOutcome,
            FloatScalarRequest,
        },
        outcome::UnsupportedObligation,
    };
    let mut ordinal = 0;
    for (record, item) in records.iter_mut().zip(group) {
        if item.checked_value_clause.is_some() {
            continue;
        }
        let ObligationDisposition::Unsupported {
            reason:
                UnsupportedObligation::OperationNotRendered {
                    operation_identity, ..
                },
        } = &record.disposition
        else {
            continue;
        };
        if !is_float_row_identity(operation_identity) {
            continue;
        }
        let outcome = generate_float_scalar_harness(&FloatScalarRequest {
            source,
            bounds,
            storage,
            node_id: &item.node_id,
            ceilings: context.ceilings,
            unwind: context.unwind,
            requirement_occurrence: item.requirement.as_ref().map(|r| &r.occurrence),
            has_path_condition: item
                .requirement
                .as_ref()
                .is_some_and(|r| !r.path_condition.is_empty()),
            ordinal,
        });
        match outcome {
            FloatScalarOutcome::Supported(generated) => {
                ordinal += 1;
                record.disposition = ObligationDisposition::Supported {
                    harness_symbol: generated.harness.identity.harness_symbol.clone(),
                };
                harnesses.push(generated.harness);
            }
            FloatScalarOutcome::Refused(refusal) => {
                record.disposition = refusal.into_disposition();
            }
            FloatScalarOutcome::Stopped(stop) => return Err(RoutedGenerationError::Stopped(stop)),
        }
    }
    Ok(())
}

/// Replaces the `OperationNotRendered` record of each enum comparison item with its FR-049
/// disposition: a supported record and harness, or a typed refusal with no harness. A record of
/// any other disposition or family is left exactly as negotiation produced it.
fn settle_enum_items(
    source: &filament_contract_model::CheckedPackageV2,
    admitted: &crate::replay::AdmittedContext,
    context: KaniGenerationContext<'_>,
    group: &[&RoutedGenerationItem],
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
    records: &mut [ObligationRecord],
    harnesses: &mut Vec<KaniScalarObligationHarness>,
) -> Result<(), RoutedGenerationError> {
    use crate::kani::generate::{
        enum_scalar::{generate_enum_scalar_harness, EnumScalarOutcome, EnumScalarRequest},
        outcome::UnsupportedObligation,
    };
    let mut ordinal = 0;
    for (record, item) in records.iter_mut().zip(group) {
        if item.checked_value_clause.is_some() {
            continue;
        }
        let ObligationDisposition::Unsupported {
            reason:
                UnsupportedObligation::OperationNotRendered {
                    operation_identity, ..
                },
        } = &record.disposition
        else {
            continue;
        };
        if !operation_identity.starts_with("filament.op.enum.") {
            continue;
        }
        let outcome = generate_enum_scalar_harness(&EnumScalarRequest {
            source,
            context: Some(admitted),
            bounds,
            storage,
            node_id: &item.node_id,
            ceilings: context.ceilings,
            unwind: context.unwind,
            requirement_occurrence: item.requirement.as_ref().map(|r| &r.occurrence),
            has_path_condition: item
                .requirement
                .as_ref()
                .is_some_and(|r| !r.path_condition.is_empty()),
            ordinal,
        });
        match outcome {
            EnumScalarOutcome::Supported(generated) => {
                ordinal += 1;
                record.disposition = ObligationDisposition::Supported {
                    harness_symbol: generated.harness.identity.harness_symbol.clone(),
                };
                harnesses.push(generated.harness);
            }
            EnumScalarOutcome::Refused(refusal) => {
                record.disposition = ObligationDisposition::Unsupported {
                    reason: refusal.into_unsupported(),
                };
            }
            EnumScalarOutcome::Stopped(stop) => return Err(RoutedGenerationError::Stopped(stop)),
        }
    }
    Ok(())
}

/// Pairs FR-015's records with `group`, rewrites every record's positions into the driver's
/// request index and joins each `Supported` record with its harness. A count mismatch or a
/// `DuplicateItem` position outside `group` refuses the whole call.
fn route_records(
    records: Vec<ObligationRecord>,
    group: &[&RoutedGenerationItem],
    harnesses: &mut BTreeMap<HarnessSymbol, KaniScalarObligationHarness>,
) -> Result<Vec<ArmItemOutput>, RoutedGenerationError> {
    pair_records(records, group)?
        .into_iter()
        .map(|(mut record, item)| {
            record.request_index = item.request_index;
            rewrite_duplicate_position(&mut record, group)?;
            let harness = match &record.disposition {
                ObligationDisposition::Supported { harness_symbol }
                    if item.checked_value_clause.is_none() =>
                {
                    harnesses.remove(harness_symbol)
                }
                ObligationDisposition::Supported { .. }
                | ObligationDisposition::SupportedInvariant { .. }
                | ObligationDisposition::RequiresBound { .. }
                | ObligationDisposition::Unsupported { .. }
                | ObligationDisposition::InvalidRequest { .. } => None,
            };
            Ok(ArmItemOutput {
                request_index: item.request_index,
                backend: item.backend.clone(),
                output: KindOutput::Kani {
                    record: Box::new(record),
                    harness: harness.map(Box::new),
                },
            })
        })
        .collect()
}

/// Rewrites a `DuplicateItem` record's `first_index`, a position in `group`, into the request
/// index of the item at that position. Any other record is unchanged. A position outside `group`
/// is a typed refusal, so the record is never left naming a position the driver did not send.
fn rewrite_duplicate_position(
    record: &mut ObligationRecord,
    group: &[&RoutedGenerationItem],
) -> Result<(), RoutedGenerationError> {
    if let ObligationDisposition::InvalidRequest {
        reason: InvalidObligationItem::DuplicateItem { first_index },
    } = &mut record.disposition
    {
        let Some(earlier) = group.get(*first_index) else {
            return Err(RoutedGenerationError::KaniDuplicatePositionOutOfRange {
                first_index: *first_index,
                items: group.len(),
            });
        };
        *first_index = earlier.request_index;
    }
    Ok(())
}

/// Pairs each of FR-015's records with the item of `group` at its position. A different count is
/// a typed refusal and nothing is generated, so the pairing never truncates to the shorter side
/// and drops items or records.
fn pair_records<'g>(
    records: Vec<ObligationRecord>,
    group: &'g [&'g RoutedGenerationItem],
) -> Result<Vec<(ObligationRecord, &'g RoutedGenerationItem)>, RoutedGenerationError> {
    if records.len() != group.len() {
        return Err(RoutedGenerationError::KaniRecordCountMismatch {
            records: records.len(),
            items: group.len(),
        });
    }
    Ok(records.into_iter().zip(group.iter().copied()).collect())
}

#[cfg(test)]
mod tests {
    use super::{
        index_harnesses, pair_records, rewrite_duplicate_position, route_records,
        RoutedGenerationError, RoutedGenerationItem,
    };
    use crate::{
        core::artifact::Artifact,
        core::identity::{HarnessSymbol, ModuleSymbol},
        kani::abi::KaniSolver,
        kani::generate::outcome::{
            InvalidObligationItem, ObligationDisposition, ObligationRecord, ObligationSubject,
        },
        kani::identity::{KaniScalarObligationHarness, ScalarObligationIdentity},
        routed::{capability::BackendKind, vocabulary::Candidate},
    };
    use ix_trace_rs::trace;

    fn node_id() -> filament_contract_model::CheckedNodeId {
        serde_json::from_value(serde_json::json!({
            "package": "routed-fixture", "path": ["node"], "ordinal": 0,
        }))
        .expect("a checked node id")
    }

    fn record(request_index: usize) -> ObligationRecord {
        ObligationRecord {
            request_index,
            kind: None,
            subject: ObligationSubject::CheckedNode {
                node_id: node_id(),
                source_map: Vec::new(),
            },
            checked_rule: None,
            disposition: ObligationDisposition::InvalidRequest {
                reason: InvalidObligationItem::UnknownNode,
            },
        }
    }

    fn item(request_index: usize) -> RoutedGenerationItem {
        RoutedGenerationItem {
            request_index,
            node_id: node_id(),
            backend: Candidate::new(fsl_foundation::BackendId::new("kani")),
            kind: BackendKind::Kani,
            scalar_selection: None,
            checked_value_clause: None,
            requirement: None,
        }
    }

    #[trace("FR-022-AC-4", "FR-022-AC-18", "TC-046")]
    #[test]
    fn mismatched_private_kinds_refuse_before_generation() {
        let mut kani = item(1);
        kani.backend = Candidate::new(fsl_foundation::BackendId::new("unregistered"));
        assert_eq!(
            super::refuse_inconsistent_routing(&[&kani], &super::GenerationContexts::default()),
            Err(RoutedGenerationError::BackendKindDisagrees {
                request_index: 1,
                backend: kani.backend.clone(),
                routed: BackendKind::Kani,
                converted: None,
            })
        );
        let mut process = item(2);
        process.backend = Candidate::new(fsl_foundation::BackendId::new("first"));
        process.kind =
            BackendKind::Process(crate::routed::capability::BackendId("second".to_owned()));
        assert_eq!(
            super::refuse_inconsistent_routing(&[&process], &super::GenerationContexts::default()),
            Err(RoutedGenerationError::BackendKindDisagrees {
                request_index: 2,
                backend: process.backend.clone(),
                routed: process.kind.clone(),
                converted: Some(BackendKind::Process(crate::routed::capability::BackendId(
                    "first".to_owned()
                ))),
            })
        );
    }

    #[trace("NFR-005-AC-5", "NFR-005-M-2", "TC-042")]
    #[test]
    fn tc_042_ac5_a_record_count_other_than_the_item_count_is_a_typed_refusal() {
        let items = [item(10), item(11), item(12)];
        let group = items.iter().collect::<Vec<_>>();

        let fewer = pair_records(vec![record(0), record(1)], &group)
            .expect_err("one record fewer than the items is refused");
        assert_eq!(
            fewer,
            RoutedGenerationError::KaniRecordCountMismatch {
                records: 2,
                items: 3
            }
        );
        let more = pair_records((0..4).map(record).collect(), &group)
            .expect_err("one record more than the items is refused");
        assert_eq!(
            more,
            RoutedGenerationError::KaniRecordCountMismatch {
                records: 4,
                items: 3
            }
        );

        let paired = pair_records((0..3).map(record).collect(), &group).expect("equal counts pair");
        assert_eq!(
            paired
                .iter()
                .map(|(record, item)| (record.request_index, item.request_index))
                .collect::<Vec<_>>(),
            vec![(0, 10), (1, 11), (2, 12)]
        );
    }

    fn duplicate_record(first_index: usize) -> ObligationRecord {
        ObligationRecord {
            disposition: ObligationDisposition::InvalidRequest {
                reason: InvalidObligationItem::DuplicateItem { first_index },
            },
            ..record(0)
        }
    }

    #[trace("NFR-005-AC-6", "NFR-005-M-2", "TC-042")]
    #[test]
    fn tc_042_ac6_a_duplicate_position_outside_the_group_is_a_typed_refusal() {
        let items = [item(10), item(11), item(12)];
        let group = items.iter().collect::<Vec<_>>();

        for first_index in [3, 4, usize::MAX] {
            let mut record = duplicate_record(first_index);
            assert_eq!(
                rewrite_duplicate_position(&mut record, &group),
                Err(RoutedGenerationError::KaniDuplicatePositionOutOfRange {
                    first_index,
                    items: 3
                })
            );
        }

        let mut last = duplicate_record(2);
        rewrite_duplicate_position(&mut last, &group).expect("the last valid position rewrites");
        assert_eq!(
            last.disposition,
            ObligationDisposition::InvalidRequest {
                reason: InvalidObligationItem::DuplicateItem { first_index: 12 }
            }
        );

        let mut other = record(0);
        rewrite_duplicate_position(&mut other, &group).expect("another record is unchanged");
        assert_eq!(other, record(0));
    }

    /// The refusal reaches the caller of the Kani arm's
    /// record routing: one record naming a position outside the group refuses the whole call and
    /// yields no output, while in-range duplicates are rewritten to request indices.
    #[trace("NFR-005-AC-6", "TC-042")]
    #[test]
    fn tc_042_ac6_an_out_of_range_duplicate_position_refuses_the_whole_routing() {
        let items = [item(10), item(11), item(12)];
        let group = items.iter().collect::<Vec<_>>();
        let mut harnesses = std::collections::BTreeMap::new();

        let refused = route_records(
            vec![record(0), duplicate_record(7), duplicate_record(0)],
            &group,
            &mut harnesses,
        );
        assert!(matches!(
            refused,
            Err(RoutedGenerationError::KaniDuplicatePositionOutOfRange {
                first_index: 7,
                items: 3
            })
        ));

        let routed = route_records(
            vec![record(0), duplicate_record(0), duplicate_record(1)],
            &group,
            &mut harnesses,
        )
        .expect("in-range positions route");
        let positions = routed
            .iter()
            .map(|output| match &output.output {
                super::KindOutput::Kani { record, .. } => match &record.disposition {
                    ObligationDisposition::InvalidRequest {
                        reason: InvalidObligationItem::DuplicateItem { first_index },
                    } => Some(*first_index),
                    _ => None,
                },
                super::KindOutput::Process => panic!("Kani records have Kani output"),
                super::KindOutput::PackageRefused => {
                    panic!("Kani records have Kani output")
                }
            })
            .collect::<Vec<_>>();
        assert_eq!(positions, vec![None, Some(10), Some(11)]);
    }

    fn harness(module: &str, symbol: &str) -> KaniScalarObligationHarness {
        let node_id = serde_json::from_value(serde_json::json!({
            "package": "routed-fixture", "path": ["node"], "ordinal": 0,
        }))
        .expect("a checked node id");
        KaniScalarObligationHarness::generated(
            ScalarObligationIdentity {
                integer_representation: crate::kani::identity::ScalarIntegerRepresentation::General,
                native_integer_selection: None,
                ceilings: crate::kani::test_support::proof_ceilings::proof_ceilings(),
                node_id,
                operation_identity: "filament.op.integer.add".to_owned(),
                oracle_symbol: "oracle".to_owned(),
                module_symbol: ModuleSymbol::try_from(module).expect("a module symbol"),
                harness_symbol: HarnessSymbol::try_from(symbol).expect("a harness symbol"),
                arguments: Vec::new(),
                inferred_operands: Vec::new(),
                requirement_occurrence: None,
                path_condition: Vec::new(),
                guard_inputs: Vec::new(),
                enum_scalar: None,
                float_scalar: None,
                division_scalar: None,
                solver: KaniSolver::Cadical,
                unwind: filament_codegen_kani_gen::kani::abi::KaniUnwind::Explicit(1),
                options: Vec::new(),
                witness_options: Vec::new(),
            },
            Artifact::new(format!("src/generated/{module}.rs"), String::new()),
            Artifact::new(format!("kani-obligations/{module}.json"), String::new()),
        )
    }

    #[trace("TC-033", "FR-022-AC-16")]
    #[test]
    fn tc_033_two_harnesses_sharing_a_symbol_are_a_typed_error_not_a_silent_overwrite() {
        let refused = index_harnesses(vec![
            harness("a_module", "x_proof"),
            harness("b_module", "x_proof"),
        ])
        .expect_err("a shared symbol is refused");
        let RoutedGenerationError::DuplicateHarness { harness } = refused else {
            panic!("expected DuplicateHarness, got {refused:?}");
        };
        assert_eq!(harness.to_string(), "b_module::x_proof");

        let indexed = index_harnesses(vec![harness_pair().0, harness_pair().1])
            .expect("distinct symbols are indexed");
        assert_eq!(indexed.len(), 2);
    }

    fn harness_pair() -> (KaniScalarObligationHarness, KaniScalarObligationHarness) {
        (
            harness("a_module", "a_proof"),
            harness("b_module", "b_proof"),
        )
    }
}
