// SPDX-License-Identifier: AGPL-3.0-or-later
//! Owned inputs from which both generation and the emitted differential build the owner values.

use super::super::owner_path::{CheckedFunctionResources, CheckedFunctionSource};
use filament_contract_model::{
    CheckedArtifactRef, CheckedExtensionDefinition, CheckedNodeId, CheckedPackageEvidence,
    CheckedPackageEvidenceInsertionError, CheckedPackageReadLimits, CheckedPackageV2,
    CheckedPackageV2BudgetedReadResult,
};
use filament_exact::{Bounds, Cancel, CancelCause, StorageBudget, StorageClass, ValueLimits};
use filament_semantic_value::declaration::TypeEnvironmentLimits;
use fsl_foundation::source::SourceIdentity;
use fsl_replay_base::bounds::ReplayLimits;
use fsl_replay_base::limits::spine_limits::{StageLimitNameRefusal, StageLimits, StageLimitsExt};
use fsl_replay_spine::spine::{DependencyInput, DependencyInputRefusal, SuppliedLibrary};
use fsl_semantics::check::admit_integer_division;
use fsl_semantics::value::DefinitionRole;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Everything needed to derive the prepared data for one function body.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KaniFunctionRequest {
    /// The unit's original retained checked package.
    pub package_bytes: Vec<u8>,
    /// The strict reader's ceilings.
    #[serde(with = "ReadLimits")]
    pub read_limits: CheckedPackageReadLimits,
    /// Inputs for the strict reader's evidence constructor.
    pub evidence: KaniReaderEvidence,
    /// Source and caller inputs for FSL acquisition and body preparation.
    pub source: KaniFunctionSource,
    /// The checked function declaration to prove.
    pub function: CheckedNodeId,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "CheckedPackageReadLimits", deny_unknown_fields)]
struct ReadLimits {
    bytes: u64,
    nodes: u64,
    edges: u64,
    occurrences: u64,
    diagnostics: u64,
}

/// Inputs retained before constructing the strict reader's evidence.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KaniReaderEvidence {
    /// Exact domain package identities and document bytes.
    pub domain_packages: Vec<(String, Vec<u8>)>,
    /// Supplied checked dependencies with their own strict reader inputs.
    pub dependency_packages: Vec<KaniReaderDependency>,
    /// Validated extension schemas keyed by their exact definition reference.
    pub extension_definitions: Vec<(CheckedArtifactRef, CheckedExtensionDefinition)>,
    /// Feature names the reader supports.
    pub supported_features: Vec<String>,
}

/// A retained dependency and the evidence needed to admit it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KaniReaderDependency {
    /// The dependency identity the import names.
    pub identity: String,
    /// Original retained checked package bytes.
    pub package_bytes: Vec<u8>,
    /// Its own strict reader ceilings.
    #[serde(with = "ReadLimits")]
    pub read_limits: CheckedPackageReadLimits,
    /// Its own strict reader evidence.
    pub evidence: KaniReaderEvidence,
}

impl KaniReaderEvidence {
    fn admit(
        &self,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<CheckedPackageEvidence, KaniHarnessInputRefusal> {
        let mut evidence = CheckedPackageEvidence::new();
        for (identity, bytes) in &self.domain_packages {
            evidence.insert_domain_package_document(identity.as_str(), bytes.as_slice())?;
        }
        for (reference, extension) in &self.extension_definitions {
            evidence.insert_extension_definition(reference.clone(), extension.clone())?;
        }
        for feature in &self.supported_features {
            evidence.support_feature(feature.as_str());
        }
        for dependency in &self.dependency_packages {
            let local = dependency.evidence.admit(bounds, storage)?;
            let package = match CheckedPackageV2::read_with_budget_bounded(
                &dependency.package_bytes,
                dependency.read_limits,
                &local,
                bounds,
                storage,
            ) {
                CheckedPackageV2BudgetedReadResult::Admitted(package) => package,
                CheckedPackageV2BudgetedReadResult::Refused(cause) => {
                    return Err(KaniHarnessInputRefusal::DependencyPackageRefused {
                        identity: dependency.identity.clone(),
                        cause: Box::new(cause),
                    });
                }
                CheckedPackageV2BudgetedReadResult::Incomplete(cause) => {
                    return Err(KaniHarnessInputRefusal::DependencyPackageIncomplete {
                        identity: dependency.identity.clone(),
                        cause: Box::new(cause),
                    });
                }
                CheckedPackageV2BudgetedReadResult::CatalogUnavailable(cause) => {
                    return Err(
                        KaniHarnessInputRefusal::DependencyPackageCatalogUnavailable {
                            identity: dependency.identity.clone(),
                            cause: Box::new(cause),
                        },
                    );
                }
                CheckedPackageV2BudgetedReadResult::Stopped(cause) => {
                    return Err(KaniHarnessInputRefusal::DependencyPackageStopped {
                        identity: dependency.identity.clone(),
                        cause,
                    });
                }
            };
            evidence.insert_dependency_package(
                dependency.identity.as_str(),
                std::sync::Arc::from(package),
            )?;
        }
        Ok(evidence)
    }
}

/// Original source bytes, labels, and path for acquisition.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KaniSourceUnit {
    /// Original source authority.
    pub authority: String,
    /// Original source identity within the authority.
    pub identity: String,
    /// Diagnostic path.
    pub path: String,
    /// Original bytes.
    pub bytes: Vec<u8>,
}

impl KaniSourceUnit {
    fn source_identity(&self) -> SourceIdentity {
        SourceIdentity::new(&self.authority, &self.identity)
    }
}

/// Caller inputs for exactly one FSL checked acquisition.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KaniFunctionSource {
    /// The unit the callable belongs to.
    pub unit: KaniSourceUnit,
    /// Supplied model packages, in caller order.
    pub packages: Vec<Vec<u8>>,
    /// Caller-supplied library inputs.
    pub dependencies: Vec<KaniLibraryInput>,
    /// Stage and accounting entries by their exact setting names.
    pub limits: BTreeMap<String, u64>,
    /// Replay input byte ceiling.
    pub replay_input_bytes: u64,
    /// Body-side environment limit and cancel source.
    pub body_resources: KaniBodyResources,
}

/// Original library units and their caller-supplied configuration.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KaniLibraryInput {
    /// The library identity the source imports.
    pub identity: String,
    /// Every original source unit declared under that library identity.
    pub units: Vec<KaniSourceUnit>,
    /// Optional unchecked refinement internals.
    pub refinement_internals: Option<serde_json::Value>,
    /// Optional caller-selected integer division law.
    pub integer_division: Option<KaniLibraryDivision>,
}

impl KaniLibraryInput {
    fn supplied(&self, unit: &KaniSourceUnit) -> SuppliedLibrary {
        SuppliedLibrary {
            identity: self.identity.clone(),
            source: unit.source_identity(),
            path: unit.path.clone(),
            bytes: unit.bytes.clone(),
        }
    }
}

/// A caller-selected library division law, admitted again by the semantic owner.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KaniLibraryDivision {
    /// Euclidean division.
    Euclidean,
    /// Division rounded toward negative infinity.
    Floor,
    /// Division truncated toward zero.
    Truncating,
}

impl KaniLibraryDivision {
    fn role(self) -> DefinitionRole {
        match self {
            Self::Euclidean => DefinitionRole::IntegerDivisionEuclidean,
            Self::Floor => DefinitionRole::IntegerDivisionFloor,
            Self::Truncating => DefinitionRole::IntegerDivisionTruncating,
        }
    }
}

impl KaniFunctionSource {
    fn dependency_input(&self) -> Result<DependencyInput, KaniHarnessInputRefusal> {
        let mut primary = Vec::with_capacity(self.dependencies.len());
        for library in &self.dependencies {
            let first =
                library
                    .units
                    .first()
                    .ok_or_else(|| DependencyInputRefusal::EmptyLibraryUnits {
                        identity: library.identity.clone(),
                    })?;
            primary.push(library.supplied(first));
        }
        let mut input = DependencyInput::new(primary)?;
        for library in &self.dependencies {
            if library.units.len() > 1 {
                input = input.with_library_units(
                    &library.identity,
                    library
                        .units
                        .iter()
                        .map(|unit| library.supplied(unit))
                        .collect(),
                )?;
            }
        }
        input =
            input.with_refinement_internals(self.dependencies.iter().filter_map(|library| {
                library
                    .refinement_internals
                    .clone()
                    .map(|value| (library.identity.clone(), value))
            }))?;
        let mut laws = Vec::new();
        for library in &self.dependencies {
            if let Some(law) = library.integer_division {
                let law =
                    admit_integer_division(&[law.role().reference()], None).map_err(|_| {
                        KaniHarnessInputRefusal::DivisionLaw {
                            identity: library.identity.clone(),
                        }
                    })?;
                laws.push((library.identity.clone(), law));
            }
        }
        Ok(input.with_integer_division(laws)?)
    }

    /// Reconstruct the caller's exact source for an acquisition and lend it to the owner.
    ///
    /// # Errors
    /// Returns the failing dependency or stage-limit construction.
    #[doc(hidden)]
    pub fn with_checked<T>(
        &self,
        resources: CheckedFunctionResources,
        run: impl FnOnce(CheckedFunctionSource<'_>) -> T,
    ) -> Result<T, KaniHarnessInputRefusal> {
        let dependencies = self.dependency_input()?;
        let packages = self.packages.iter().map(Vec::as_slice).collect::<Vec<_>>();
        let limits = StageLimits::decode(self.limits.clone(), true)?;
        Ok(run(CheckedFunctionSource {
            source: self.unit.source_identity(),
            path: &self.unit.path,
            bytes: &self.unit.bytes,
            packages: &packages,
            dependencies: &dependencies,
            limits,
            replay_limits: ReplayLimits::default().with_input_bytes(self.replay_input_bytes),
            body_resources: resources,
        }))
    }
}

/// The value limits a rebuilt generated function body runs under.
pub const BODY_VALUE_LIMITS: ValueLimits = ValueLimits {
    integer_bits: 65_536,
    decimal_digits: 16_384,
    scale_expansion: 4_096,
    text_input_bytes: 1_048_576,
    text_scalars: 1_048_576,
    normalized_scalars: 4_194_304,
    unit_edges: 1_024,
    value_occurrences: 1_048_576,
};

/// Live storage bound of a rebuilt generated function body.
pub const BODY_STORAGE_BYTES: u64 = 16 * 1024 * 1024;

/// The two supported cancellation states and the caller's environment ceilings.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KaniBodyResources {
    /// The maximum nominal ancestor steps.
    pub ancestor_steps: u64,
    /// A cancellation cause already present at the start of the request.
    #[serde(with = "cancel_cause")]
    pub cancelled: Option<CancelCause>,
}

impl Default for KaniBodyResources {
    fn default() -> Self {
        let limits = TypeEnvironmentLimits::default();
        Self {
            ancestor_steps: limits.ancestor_steps,
            cancelled: None,
        }
    }
}

impl KaniBodyResources {
    /// Rebuild the described limits and cancellation source for the generated body.
    #[doc(hidden)]
    pub fn rebuild(self) -> CheckedFunctionResources {
        let cancel = Cancel::new();
        if let Some(cause) = self.cancelled {
            cancel.cancel(cause);
        }
        CheckedFunctionResources {
            environment_limits: TypeEnvironmentLimits {
                ancestor_steps: self.ancestor_steps,
            },
            bounds: Bounds::new(BODY_VALUE_LIMITS, cancel.clone()),
            cancel,
            storage: StorageBudget::new(StorageClass::Workspace, BODY_STORAGE_BYTES),
        }
    }
}

mod cancel_cause {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    #[serde(remote = "filament_exact::CancelCause", rename_all = "snake_case")]
    enum Cause {
        Requested,
        Deadline,
    }

    #[derive(Serialize, Deserialize)]
    struct Wrapped(#[serde(with = "Cause")] filament_exact::CancelCause);

    pub(super) fn serialize<S: Serializer>(
        value: &Option<filament_exact::CancelCause>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        value.map(Wrapped).serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<filament_exact::CancelCause>, D::Error> {
        Option::<Wrapped>::deserialize(deserializer).map(|value| value.map(|Wrapped(cause)| cause))
    }
}

/// Failure to reconstruct the request passed to the strict reader or FSL.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum KaniHarnessInputRefusal {
    /// The reader rejected conflicting evidence.
    Evidence(CheckedPackageEvidenceInsertionError),
    /// A retained dependency did not pass the strict reader.
    DependencyPackageRefused {
        /// Identity supplied by the caller for this dependency.
        identity: String,
        /// The strict reader's refusal.
        cause: Box<filament_contract_model::CheckedPackageRefusal>,
    },
    /// A retained dependency hit a strict-reader resource limit.
    DependencyPackageIncomplete {
        /// Identity supplied by the caller for this dependency.
        identity: String,
        /// The strict reader's limit.
        cause: Box<filament_contract_model::CheckedPackageIncomplete>,
    },
    /// The required operation catalog was unavailable during the dependency read.
    DependencyPackageCatalogUnavailable {
        /// Identity supplied by the caller for this dependency.
        identity: String,
        /// The strict reader's catalog error.
        cause: Box<filament_contract_model::CatalogReadError>,
    },
    /// The dependency read stopped without a verdict.
    DependencyPackageStopped {
        /// Identity supplied by the caller for this dependency.
        identity: String,
        /// The strict reader's stop.
        cause: filament_exact::Stop,
    },
    /// The source library inputs were refused by FSL.
    DependencyInput(Box<DependencyInputRefusal>),
    /// The selected division law could not be admitted.
    DivisionLaw {
        /// Identity supplied by the caller for this library.
        identity: String,
    },
    /// A stage or accounting limit was refused by FSL.
    StageLimit(StageLimitNameRefusal),
}

impl From<CheckedPackageEvidenceInsertionError> for KaniHarnessInputRefusal {
    fn from(cause: CheckedPackageEvidenceInsertionError) -> Self {
        Self::Evidence(cause)
    }
}

impl From<DependencyInputRefusal> for KaniHarnessInputRefusal {
    fn from(cause: DependencyInputRefusal) -> Self {
        Self::DependencyInput(Box::new(cause))
    }
}

impl From<StageLimitNameRefusal> for KaniHarnessInputRefusal {
    fn from(cause: StageLimitNameRefusal) -> Self {
        Self::StageLimit(cause)
    }
}

impl KaniFunctionRequest {
    /// Run the unmodified reader on these exact bytes, limits, and constructed evidence.
    ///
    /// # Errors
    /// Returns a typed failure to build the reader evidence.
    #[doc(hidden)]
    pub fn read(
        &self,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<CheckedPackageV2BudgetedReadResult, KaniHarnessInputRefusal> {
        self.read_bytes(&self.package_bytes, bounds, storage)
    }

    /// Run the same reader with an alternate byte slice for a differential control.
    ///
    /// # Errors
    /// Returns a typed failure to build the reader evidence.
    #[doc(hidden)]
    pub fn read_bytes(
        &self,
        bytes: &[u8],
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<CheckedPackageV2BudgetedReadResult, KaniHarnessInputRefusal> {
        let evidence = self.evidence.admit(bounds, storage)?;
        Ok(CheckedPackageV2::read_with_budget_bounded(
            bytes,
            self.read_limits,
            &evidence,
            bounds,
            storage,
        ))
    }

    /// Decode the exact request embedded in an emitted harness.
    ///
    /// # Errors
    /// Returns the decoding error if the embedded copy is malformed.
    #[doc(hidden)]
    pub fn from_embedded(input: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(input)
    }
}
