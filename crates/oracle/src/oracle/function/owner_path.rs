// SPDX-License-Identifier: AGPL-3.0-or-later
//! FR-021: apply a generated body through FSL's retained checked closure.

use fsl_semantics::library::LibraryName;
use fsl_semantics_model::model::normalize::ModelRefusal;
use ix_trace_rs::implements;

use filament_codegen_core::core::fsl_replay::acquire_checked_closure;
use filament_contract_model::{
    CheckedNodeId, CheckedOccurrenceRole, CheckedPackageV2, ContractSourceKeyV1,
};
use filament_eval::{Admission, BodyFactory, CallFailure, Evaluation};
use filament_exact::{Meter, NodeKey, Value};
use filament_semantic_value::object_closure::ObjectClosure;
use fsl_foundation::SourceIdentity;
use fsl_replay_base::{bounds::ReplayLimits, limits::spine_limits::StageLimits};
use fsl_replay_engine::application::{
    ApplicationBeginRefusal, ApplicationEnvironment, CallableLookupRefusal, CallableSelection,
    CheckedClosureCompilation, ClosureOwnerRefusal, NestedCallOccurrence, NestedCallSite,
    NestedCallSiteRefusal, NominalDeclaration, NominalDeclarationMember, NominalDeclarationRefusal,
    SelectionRefusal,
};
use fsl_replay_spine::{
    admitted::AdmittedRefusal,
    spine::{compile::CompileUnit, DependencyInput},
};

use super::ExactFunctionRefusal;

/// Caller-owned limits and cancellation for the generated body's FSV work.
#[derive(Clone, Default)]
pub struct CheckedFunctionResources {
    /// Limits for assembling the selected owner's nominal environment.
    pub environment_limits: filament_semantic_value::declaration::TypeEnvironmentLimits,
    /// The original cancellation handle, retained for typed work-stop attribution.
    pub cancel: filament_exact::Cancel,
}

/// The caller-owned inputs to one checked-closure acquisition.
pub struct CheckedFunctionSource<'a> {
    /// Identity of the supplied unit source.
    pub source: SourceIdentity,
    /// Source path used by FSL diagnostics.
    pub path: &'a str,
    /// Exact unit source bytes.
    pub bytes: &'a [u8],
    /// Supplied package bytes, in caller order.
    pub packages: &'a [&'a [u8]],
    /// Exact linked dependency input.
    pub dependencies: &'a DependencyInput,
    /// Compilation-stage limits.
    pub limits: StageLimits,
    /// Replay-stage limits.
    pub replay_limits: ReplayLimits,
    /// Body-side FSV limits, cancellation and reservation policy.
    pub body_resources: CheckedFunctionResources,
}

/// Stable categories of a checked-function application failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CheckedFunctionErrorCode {
    /// Acquisition boundary.
    Acquisition,
    /// Checked nominal declaration boundary.
    NominalDeclaration,
    /// InvalidIdentity boundary.
    InvalidIdentity,
    /// PackageEncoding boundary.
    PackageEncoding,
    /// ModelIntake boundary.
    ModelIntake,
    /// OwnerPackage boundary.
    OwnerPackage,
    /// OwnerIdentityMismatch boundary.
    OwnerIdentityMismatch,
    /// FacadeLookup boundary.
    FacadeLookup,
    /// SelectionRefused boundary.
    SelectionRefused,
    /// MissingCallOccurrence boundary.
    MissingCallOccurrence,
    /// AmbiguousCallOccurrence boundary.
    AmbiguousCallOccurrence,
    /// NestedCallSiteRefused boundary.
    NestedCallSiteRefused,
    /// RegistrationNotAccepted boundary.
    RegistrationNotAccepted,
    /// ApplicationBeginRefused boundary.
    ApplicationBeginRefused,
}

/// A typed failure before a checked function application can run.
#[derive(Debug, thiserror::Error)]
pub enum CheckedFunctionError {
    /// FSL did not admit the supplied closure; no handle was issued.
    #[error("checked closure acquisition refused: {0:?}")]
    Acquisition(AdmittedRefusal),
    /// The selected owner did not issue its reachable nominal declaration.
    #[error(transparent)]
    NominalDeclaration(NominalDeclarationRefusal),
    /// An admitted source identity could not be resolved in its own graph frame.
    #[error("node identity cannot be resolved in its admitted source frame")]
    InvalidIdentity,
    /// The admitted package could not be represented by its canonical writer.
    #[error("admitted package encoding failed")]
    PackageEncoding,
    /// FSL refused the retained owner payload without recompiling it.
    #[error(transparent)]
    OwnerPackage(ClosureOwnerRefusal),
    /// The acquired unit or checker-issued selection differs from the IR-admitted identities.
    #[error("checked unit or declaring owner contents differ from the acquisition")]
    OwnerIdentityMismatch,
    /// FSL did not issue a callable selection.
    #[error(transparent)]
    FacadeLookup(CallableLookupRefusal),
    /// FCD package documents were refused before closure acquisition.
    #[error("model package intake refused: {0:?}")]
    ModelIntake(ModelRefusal),
    /// The selection belongs to a different acquisition.
    #[error(transparent)]
    SelectionRefused(SelectionRefusal),
    /// The declaring package has no expression occurrence for the requested call node.
    #[error("call node has no expression occurrence")]
    MissingCallOccurrence,
    /// More than one source occurrence of this call belongs to the selected body.
    #[error("call node has multiple matching expression occurrences")]
    AmbiguousCallOccurrence,
    /// FSL did not issue a nested site inside the selected checked body.
    #[error(transparent)]
    NestedCallSiteRefused(NestedCallSiteRefusal),
    /// The leaf did not accept the generated body registration.
    #[error("generated body registration refused: {0:?}")]
    RegistrationNotAccepted(Admission),
    /// Begin refused before body invocation or application charge.
    #[error(transparent)]
    ApplicationBeginRefused(ApplicationBeginRefusal),
}

impl CheckedFunctionError {
    /// The stable category, independent of the original typed payload.
    pub fn code(&self) -> CheckedFunctionErrorCode {
        match self {
            Self::Acquisition(_) => CheckedFunctionErrorCode::Acquisition,
            Self::NominalDeclaration(_) => CheckedFunctionErrorCode::NominalDeclaration,
            Self::InvalidIdentity => CheckedFunctionErrorCode::InvalidIdentity,
            Self::PackageEncoding => CheckedFunctionErrorCode::PackageEncoding,
            Self::ModelIntake(_) => CheckedFunctionErrorCode::ModelIntake,
            Self::OwnerPackage(_) => CheckedFunctionErrorCode::OwnerPackage,
            Self::OwnerIdentityMismatch => CheckedFunctionErrorCode::OwnerIdentityMismatch,
            Self::FacadeLookup(_) => CheckedFunctionErrorCode::FacadeLookup,
            Self::SelectionRefused(_) => CheckedFunctionErrorCode::SelectionRefused,
            Self::MissingCallOccurrence => CheckedFunctionErrorCode::MissingCallOccurrence,
            Self::AmbiguousCallOccurrence => CheckedFunctionErrorCode::AmbiguousCallOccurrence,
            Self::NestedCallSiteRefused(_) => CheckedFunctionErrorCode::NestedCallSiteRefused,
            Self::RegistrationNotAccepted(_) => CheckedFunctionErrorCode::RegistrationNotAccepted,
            Self::ApplicationBeginRefused(_) => CheckedFunctionErrorCode::ApplicationBeginRefused,
        }
    }

    /// Convert a post-acquisition failure into the claim-map's stable serializable refusal.
    /// Acquisition and malformed admitted IR identities retain their own typed boundaries.
    #[expect(
        clippy::result_large_err,
        reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
    )]
    pub fn into_claim_refusal(self) -> Result<ExactFunctionRefusal, Self> {
        match self {
            Self::OwnerIdentityMismatch => Ok(ExactFunctionRefusal::OwnerIdentityMismatch),
            Self::OwnerPackage(cause) => {
                let cause_code = match cause {
                    ClosureOwnerRefusal::WrongAcquisition => "owner.wrong_acquisition",
                    ClosureOwnerRefusal::Unknown => "owner.unknown",
                    ClosureOwnerRefusal::OwnUnit => "owner.own_unit",
                };
                Ok(ExactFunctionRefusal::OwnerPackageRefused {
                    cause_code,
                    detail: format!("{cause:?}"),
                })
            }
            Self::FacadeLookup(cause) => Ok(map_lookup_refusal(cause)),
            Self::SelectionRefused(cause) => Ok(map_selection_refusal(cause)),
            Self::MissingCallOccurrence => Ok(ExactFunctionRefusal::NestedCallSite {
                cause_code: "site.missing_occurrence",
                detail: "the declaring V2 source map has no expression occurrence for this call"
                    .to_owned(),
            }),
            Self::AmbiguousCallOccurrence => Ok(ExactFunctionRefusal::NestedCallSite {
                cause_code: "site.ambiguous_occurrence",
                detail: "multiple call occurrences belong to the selected body".to_owned(),
            }),
            Self::NestedCallSiteRefused(cause) => Ok(map_nested_site_refusal(cause)),
            Self::RegistrationNotAccepted(admission) => {
                map_registration(admission).ok_or(Self::RegistrationNotAccepted(admission))
            }
            Self::ApplicationBeginRefused(cause) => Ok(map_begin_refusal(cause)),
            Self::Acquisition(_)
            | Self::NominalDeclaration(_)
            | Self::InvalidIdentity
            | Self::PackageEncoding
            | Self::ModelIntake(_) => Err(self),
        }
    }
}

fn map_lookup_refusal(cause: CallableLookupRefusal) -> ExactFunctionRefusal {
    let cause_code = match cause {
        CallableLookupRefusal::Unknown => "lookup.unknown",
        CallableLookupRefusal::Foreign(_) => "lookup.foreign",
        CallableLookupRefusal::WrongKind => "lookup.wrong_kind",
    };
    ExactFunctionRefusal::FacadeLookup {
        cause_code,
        detail: format!("{cause:?}"),
    }
}

fn map_registration(admission: Admission) -> Option<ExactFunctionRefusal> {
    let cause_code = match admission {
        Admission::Accepted => return None,
        Admission::RegistrySealed => "registration.registry_sealed",
        Admission::CallableNotAdmitted => "registration.callable_not_admitted",
        Admission::SignatureMismatch => "registration.signature_mismatch",
        Admission::DuplicateBinding => "registration.duplicate_binding",
    };
    Some(ExactFunctionRefusal::RegistrationNotAccepted {
        cause_code,
        detail: format!("{admission:?}"),
    })
}

fn map_selection_refusal(cause: SelectionRefusal) -> ExactFunctionRefusal {
    let cause_code = match cause {
        SelectionRefusal::WrongAcquisition => "selection.wrong_acquisition",
    };
    ExactFunctionRefusal::SelectionRefused {
        cause_code,
        detail: format!("{cause:?}"),
    }
}

fn map_nested_site_refusal(cause: NestedCallSiteRefusal) -> ExactFunctionRefusal {
    let cause_code = match cause {
        NestedCallSiteRefusal::WrongAcquisition => "site.wrong_acquisition",
        NestedCallSiteRefusal::UnknownCall => "site.unknown_call",
        NestedCallSiteRefusal::ForeignCall(_) => "site.foreign_call",
        NestedCallSiteRefusal::WrongKind => "site.wrong_kind",
        NestedCallSiteRefusal::UnknownOccurrence => "site.unknown_occurrence",
        NestedCallSiteRefusal::Unreachable => "site.unreachable",
    };
    ExactFunctionRefusal::NestedCallSite {
        cause_code,
        detail: format!("{cause:?}"),
    }
}

fn map_begin_refusal(cause: ApplicationBeginRefusal) -> ExactFunctionRefusal {
    let cause_code = match &cause {
        ApplicationBeginRefusal::WrongAcquisition => "begin.wrong_acquisition",
        ApplicationBeginRefusal::Call(failure) => match failure {
            CallFailure::Input(_) => "begin.call.input",
            CallFailure::Admission(_) => "begin.call.admission",
            CallFailure::Body(_) => "begin.call.body",
            CallFailure::Fault(_) => "begin.call.fault",
            CallFailure::Cancelled(_) => "begin.call.cancelled",
            CallFailure::Storage { .. } => "begin.call.storage",
            CallFailure::Supplied(_) => "begin.call.supplied",
            CallFailure::UnsupportedHelper(_) => "begin.call.unsupported_helper",
            CallFailure::Unsupported(_) => "begin.call.unsupported",
            CallFailure::Limit(_) => "begin.call.limit",
        },
    };
    ExactFunctionRefusal::ApplicationBeginRefused {
        cause_code,
        detail: format!("{cause:?}"),
    }
}

/// Resolve an IR node in its admitted source graph, without inventing an identity.
#[expect(
    clippy::result_large_err,
    reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
)]
#[implements("FR-039-AC-13")]
pub fn checked_function_key(
    package: &CheckedPackageV2,
    node: &CheckedNodeId,
) -> Result<NodeKey, CheckedFunctionError> {
    let key = ContractSourceKeyV1::from_v2_request(package, node)
        .ok_or(CheckedFunctionError::InvalidIdentity)?;
    fsl_package::wire_id::structural_key(key.structural_key())
        .map_err(|_| CheckedFunctionError::InvalidIdentity)
}

#[expect(
    clippy::result_large_err,
    reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
)]
fn owner_name(package: &CheckedPackageV2) -> Result<LibraryName, CheckedFunctionError> {
    LibraryName::new(package.name()).map_err(|_| CheckedFunctionError::InvalidIdentity)
}

/// The package's canonical bytes as FSL's admitted closure carries them: the one encoding the
/// equality oracle compares an owner context against, including the requirement items and the
/// protocol correlation rows an admitted package holds.
#[implements("FR-021-AC-36")]
#[expect(
    clippy::result_large_err,
    reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
)]
fn package_bytes(package: &CheckedPackageV2) -> Result<Vec<u8>, CheckedFunctionError> {
    crate::core::ir::original_encoding::encode_original_package_bytes(package)
        .map_err(|_| CheckedFunctionError::PackageEncoding)
}

/// Select a callable only after binding complete unit and owner contents to this acquisition.
#[expect(
    clippy::result_large_err,
    reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
)]
pub fn select_checked_callable(
    admitted_unit: &CheckedPackageV2,
    declaring_package: &CheckedPackageV2,
    function: &CheckedNodeId,
    acquired: &CheckedClosureCompilation,
) -> Result<CallableSelection, CheckedFunctionError> {
    let expected_unit = owner_name(admitted_unit)?;
    let expected_owner = owner_name(declaring_package)?;
    let unit_bytes = package_bytes(admitted_unit)?;
    let handle = acquired.handle();
    if handle.package_name() != &expected_unit || acquired.package().package().bytes() != unit_bytes
    {
        return Err(CheckedFunctionError::OwnerIdentityMismatch);
    }
    if !std::ptr::eq(admitted_unit, declaring_package) {
        let actual = if expected_owner == expected_unit {
            acquired.package().package().bytes()
        } else {
            acquired
                .owner_package_bytes(&expected_owner)
                .map_err(CheckedFunctionError::OwnerPackage)?
        };
        if actual != package_bytes(declaring_package)? {
            return Err(CheckedFunctionError::OwnerIdentityMismatch);
        }
    }
    let expected_function = checked_function_key(declaring_package, function)?;
    let selection = handle
        .lookup_callable(&expected_owner, &expected_function)
        .map_err(CheckedFunctionError::FacadeLookup)?;
    validate_selected_callable(&expected_owner, &expected_function, &selection)?;
    Ok(selection)
}

#[expect(
    clippy::result_large_err,
    reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
)]
fn validate_selected_callable(
    owner: &LibraryName,
    function: &filament_exact::NodeKey,
    selection: &CallableSelection,
) -> Result<(), CheckedFunctionError> {
    if selection.owner_package_name() != owner || selection.key() != function {
        return Err(CheckedFunctionError::OwnerIdentityMismatch);
    }
    Ok(())
}

/// Issue the checked call location for one body-root call in a selected callable.
/// Only expression ordinals recorded by the declaring V2 package are considered;
/// FSL then verifies which of them belongs to this caller's retained body.
///
/// # Errors
///
/// Refuses an invalid owner or node identity, a missing or ambiguous source
/// occurrence, or FSL's typed refusal for a call outside the selected body.
#[expect(
    clippy::result_large_err,
    reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
)]
pub fn selected_nested_call_site(
    declaring_package: &CheckedPackageV2,
    call: &CheckedNodeId,
    acquired: &CheckedClosureCompilation,
    caller: &CallableSelection,
) -> Result<NestedCallSite, CheckedFunctionError> {
    let handle = acquired.handle();
    let actual = match handle.selection_owner_package_bytes(caller) {
        Ok(bytes) => bytes,
        Err(ClosureOwnerRefusal::OwnUnit) => acquired.package().package().bytes(),
        Err(cause) => return Err(CheckedFunctionError::OwnerPackage(cause)),
    };
    if caller.owner_package_name() != &owner_name(declaring_package)?
        || actual != package_bytes(declaring_package)?
    {
        return Err(CheckedFunctionError::OwnerIdentityMismatch);
    }
    let call_wire = checked_function_key(declaring_package, call)?;
    let mut found = None;
    let mut first_refusal = None;
    let mut had_occurrence = false;
    for occurrence in declaring_package
        .source_map()
        .iter()
        .filter(|entry| entry.node_id == *call && entry.role == CheckedOccurrenceRole::Expression)
    {
        had_occurrence = true;
        match handle.nested_call_site(
            caller,
            NestedCallOccurrence::new(call_wire.clone(), occurrence.ordinal),
        ) {
            Ok(_) if found.is_some() => return Err(CheckedFunctionError::AmbiguousCallOccurrence),
            Ok(site) => found = Some(site),
            Err(refusal) => {
                first_refusal.get_or_insert(refusal);
            }
        }
    }
    if let Some(site) = found {
        return Ok(site);
    }
    if !had_occurrence {
        return Err(CheckedFunctionError::MissingCallOccurrence);
    }
    match first_refusal {
        Some(refusal) => Err(CheckedFunctionError::NestedCallSiteRefused(refusal)),
        None => Err(CheckedFunctionError::MissingCallOccurrence),
    }
}

/// Read each distinct nominal declaration reachable from the selected signature
/// through the owning checked closure. Keys, member order and sealed union
/// witnesses are returned unchanged; no declaration is invented or recompiled.
///
/// # Errors
/// Returns FSL's typed owner refusal if a reachable declaration is unavailable.
#[expect(
    clippy::result_large_err,
    reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
)]
pub fn checked_function_declarations(
    declaring_package: &CheckedPackageV2,
    acquired: &CheckedClosureCompilation,
    selection: &CallableSelection,
) -> Result<Vec<NominalDeclaration>, CheckedFunctionError> {
    let handle = acquired.handle();
    let actual = match handle.selection_owner_package_bytes(selection) {
        Ok(bytes) => bytes,
        Err(ClosureOwnerRefusal::OwnUnit) => acquired.package().package().bytes(),
        Err(cause) => return Err(CheckedFunctionError::OwnerPackage(cause)),
    };
    if selection.owner_package_name() != &owner_name(declaring_package)?
        || actual != package_bytes(declaring_package)?
    {
        return Err(CheckedFunctionError::OwnerIdentityMismatch);
    }
    let mut declarations = Vec::new();
    let mut keys = std::collections::BTreeSet::new();
    for node in declaring_package
        .resolved_graph()
        .nodes
        .iter()
        .filter(|node| {
            node.node_tag.as_ref() == "composite_type"
                && matches!(node.semantic_form.as_ref(), "record" | "tuple" | "union")
        })
    {
        // The facade takes wire node identities. Union ValueType identities
        // instead carry kernel handles; retain the owner's explicit mapping.
        let node_key = checked_function_key(declaring_package, &node.node_id)?;
        match handle.nominal_declaration(selection, &node_key) {
            Ok(declaration) => {
                keys.insert(declaration.key().clone());
                keys.insert(declaration.node().clone());
                declarations.push(declaration);
            }
            // This authentic owner declaration is not reachable from this
            // selected signature. FSL owns and checks that reachability.
            Err(NominalDeclarationRefusal::Unknown) => {}
            Err(cause) => return Err(CheckedFunctionError::NominalDeclaration(cause)),
        }
    }
    let mut pending = selection
        .signature()
        .parameters()
        .iter()
        .chain(std::iter::once(selection.signature().result()))
        .collect::<Vec<_>>();
    for declaration in &declarations {
        for member in declaration.members() {
            match member {
                NominalDeclarationMember::RecordField { value_type, .. }
                | NominalDeclarationMember::TuplePosition { value_type, .. } => {
                    pending.push(value_type)
                }
                NominalDeclarationMember::UnionMember { payload, .. } => pending.extend(payload),
            }
        }
    }
    while let Some(value_type) = pending.pop() {
        match value_type {
            filament_exact::ValueType::Option(payload) => pending.push(payload),
            filament_exact::ValueType::Collection(collection) => pending.push(collection.element()),
            filament_exact::ValueType::Map(map) => pending.push(map.values()),
            filament_exact::ValueType::Composite(key) if !keys.contains(key) => {
                return Err(CheckedFunctionError::NominalDeclaration(
                    NominalDeclarationRefusal::Unknown,
                ));
            }
            filament_exact::ValueType::Composite(_)
            | filament_exact::ValueType::Boolean
            | filament_exact::ValueType::Integer
            | filament_exact::ValueType::Int(_)
            | filament_exact::ValueType::Rational(_)
            | filament_exact::ValueType::Decimal(_)
            | filament_exact::ValueType::Float(_)
            | filament_exact::ValueType::Quantity(_)
            | filament_exact::ValueType::BoundedQuantity(_)
            | filament_exact::ValueType::Text(_)
            | filament_exact::ValueType::String
            | filament_exact::ValueType::Bytes
            | filament_exact::ValueType::JsonObject
            | filament_exact::ValueType::ClockReference
            | filament_exact::ValueType::Uuid
            | filament_exact::ValueType::Timestamp
            | filament_exact::ValueType::Enum(_)
            | filament_exact::ValueType::Reference(_)
            | filament_exact::ValueType::Population(_)
            | filament_exact::ValueType::CarriedQuantity(_) => {}
        }
    }
    Ok(declarations)
}

/// Acquire the checked closure of `source` for the admitted unit, through FSL's genuine
/// acquisition. Application and the Kani-harness entry share this one call.
#[expect(
    clippy::result_large_err,
    reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
)]
pub fn acquire_checked_source(
    admitted_unit: &CheckedPackageV2,
    source: &CheckedFunctionSource<'_>,
) -> Result<CheckedClosureCompilation, CheckedFunctionError> {
    let packages = fsl_model_intake::package_input_from_documents(source.packages.iter().copied())
        .map_err(CheckedFunctionError::ModelIntake)?;
    acquire_checked_closure(
        CompileUnit {
            source: source.source.clone(),
            package_name: admitted_unit.name().to_owned(),
            path: source.path,
            bytes: source.bytes,
        },
        &packages,
        source.dependencies,
        source.limits.clone(),
        source.replay_limits,
    )
    .map_err(CheckedFunctionError::Acquisition)
}

/// Convert the owner's nominal declaration views into the FSV composite declarations the
/// generated `PreparedFunction::new` admits, refusing a member that does not match its
/// declaration's form or an invalid union member identifier. Generated source and the
/// Kani-harness entry share this one conversion.
///
/// # Errors
/// Returns [`CheckedFunctionError::InvalidIdentity`] for such a malformed view.
#[expect(
    clippy::result_large_err,
    reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
)]
pub fn checked_composite_declarations(
    owner: &[NominalDeclaration],
) -> Result<Vec<filament_semantic_value::declaration::CompositeDeclaration>, CheckedFunctionError> {
    use filament_semantic_value::declaration::{
        CompositeDeclaration, CompositeShape, FieldDeclaration, UnionMemberDeclaration,
    };
    use fsl_replay_engine::application::NominalDeclarationForm as Form;
    let mut declarations = Vec::with_capacity(owner.len());
    for view in owner {
        let shape = match view.form() {
            Form::Record => CompositeShape::Record(
                view.members()
                    .iter()
                    .map(
                        #[expect(
                            clippy::result_large_err,
                            reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
                        )]
                        |member| match member {
                        NominalDeclarationMember::RecordField {
                            identifier,
                            value_type,
                            presence,
                        } => Ok(FieldDeclaration::new(
                            identifier.as_str(),
                            value_type.clone(),
                            *presence,
                        )),
                        _ => Err(CheckedFunctionError::InvalidIdentity),
                    })
                    .collect::<Result<_, _>>()?,
            ),
            Form::Tuple => CompositeShape::Tuple(
                view.members()
                    .iter()
                    .map(
                        #[expect(
                            clippy::result_large_err,
                            reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
                        )]
                        |member| match member {
                        NominalDeclarationMember::TuplePosition { value_type, .. } => {
                            Ok(value_type.clone())
                        }
                        _ => Err(CheckedFunctionError::InvalidIdentity),
                    })
                    .collect::<Result<_, _>>()?,
            ),
            Form::Union => CompositeShape::Union(
                view.members()
                    .iter()
                    .map(
                        #[expect(
                            clippy::result_large_err,
                            reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
                        )]
                        |member| match member {
                        NominalDeclarationMember::UnionMember {
                            member, payload, ..
                        } => Ok(UnionMemberDeclaration::resolved(
                            filament_exact::Identifier::new(member.identifier())
                                .map_err(|_| CheckedFunctionError::InvalidIdentity)?,
                            payload.clone(),
                        )),
                        _ => Err(CheckedFunctionError::InvalidIdentity),
                    })
                    .collect::<Result<_, _>>()?,
            ),
        };
        declarations.push(CompositeDeclaration::new(
            view.key().clone(),
            view.qualified_name()
                .iter()
                .map(filament_exact::Identifier::as_str)
                .collect::<Vec<_>>()
                .join("."),
            shape,
        ));
    }
    Ok(declarations)
}

/// Acquire one genuine checked closure, bind a generated body, and run its selected callable.
/// The returned inner `CallFailure` is the leaf's terminal result, never a CG reinterpretation.
#[expect(
    clippy::result_large_err,
    reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
)]
pub fn apply_checked_function<Factory, Build>(
    source: CheckedFunctionSource<'_>,
    admitted_unit: &CheckedPackageV2,
    declaring_package: &CheckedPackageV2,
    function: &CheckedNodeId,
    arguments: Vec<Value>,
    objects: ObjectClosure,
    meter: &mut Meter,
    build_factory: Build,
) -> Result<Result<Evaluation, CallFailure>, CheckedFunctionError>
where
    Factory: BodyFactory + 'static,
    Build: FnOnce(
        &CheckedClosureCompilation,
        &CallableSelection,
        &CheckedFunctionResources,
    ) -> Result<Factory, CheckedFunctionError>,
{
    let acquired = acquire_checked_source(admitted_unit, &source)?;
    let handle = acquired.handle();
    let selection = select_checked_callable(admitted_unit, declaring_package, function, &acquired)?;
    let factory = build_factory(&acquired, &selection, &source.body_resources)?;
    let mut registry = handle.registry();
    let admission = registry
        .register(&selection, selection.signature(), factory)
        .map_err(CheckedFunctionError::SelectionRefused)?;
    if admission != Admission::Accepted {
        return Err(CheckedFunctionError::RegistrationNotAccepted(admission));
    }
    let environment = ApplicationEnvironment::new(objects);
    let session = registry
        .begin_call_default(&selection, arguments, &environment, meter)
        .map_err(CheckedFunctionError::ApplicationBeginRefused)?;
    Ok(session.run())
}

#[cfg(test)]
mod tests {
    use super::*;
    use filament_contract_model::{
        CheckedPackageEvidence, CheckedPackageReadLimits, CheckedPackageV2,
        CheckedPackageV2ReadResult,
    };
    use filament_eval::{Body, ChildRequest, FamilyOutcome, Resume, Transition};
    use filament_exact::{Integer, LimitKind, NodeKey, Outcome, ScalarLimits};
    use filament_semantic_value::catalog::InternalFault;
    use filament_semantic_value::location::ExpressionLocation as Location;
    use ix_trace_rs::trace;
    use std::sync::Arc;

    #[trace("FR-018-AC-33", "FR-021-AC-36")]
    #[test]
    fn original_encoders_preserve_absent_empty_and_populated_invariant_forms() {
        const MODEL: &str = "test/original-encoding";
        for slot in ["absent", "empty", "populated"] {
            let mut packages = fsl_model_intake::ModelPackageInput::new();
            let mut model_document = None;
            let model_selection = if slot == "absent" {
                String::new()
            } else {
                let invariant = if slot == "populated" {
                    "invariant NonNegative { self.amount >= 0 };"
                } else {
                    ""
                };
                let model = format!(
                    "language \"ix:native\" edition \"1-draft\";\n\
                     domain \"{MODEL}\";\n\
                     object Money {{ amount: Integer; {invariant} }}\n"
                );
                packages = fsl_model_intake::package_input([model.as_bytes()])
                    .expect("the original model unit compiles");
                model_document = Some(
                    serde_json::to_vec(packages.get(MODEL).expect("compiled model").tree())
                        .expect("the owner-produced model document serializes"),
                );
                format!("model M = \"{MODEL}\";\n")
            };
            let source = format!(
                "language \"ix:native\" edition \"1-draft\";\n\
                 profile v = \"filament.value.complete/v1\";\n\
                 {model_selection}\
                 function keep using v(x: Integer): Integer pure {{ x }}\n"
            );
            let compiled = filament_codegen_core::core::fsl_replay::compile_admitted(
                fsl_replay_spine::spine::compile::CompileRequest::new(
                    fsl_replay_spine::spine::compile::CompileUnit {
                        source: fsl_foundation::SourceIdentity::new("test", "original-encoding"),
                        package_name: "original-encoding".to_owned(),
                        path: "original-encoding.native",
                        bytes: source.as_bytes(),
                    },
                    &packages,
                    &DependencyInput::default(),
                    StageLimits::default(),
                    ReplayLimits::default(),
                ),
            )
            .unwrap_or_else(|error| panic!("the {slot} original source must compile: {error:?}"));
            let mut evidence = CheckedPackageEvidence::new();
            evidence.support_feature("filament.value.complete/v1");
            if let Some(document) = &model_document {
                evidence
                    .insert_domain_package_document(MODEL, document.as_slice())
                    .expect("retain the original owner-produced model evidence");
            }
            let CheckedPackageV2ReadResult::Admitted(package) = CheckedPackageV2::read(
                compiled.package().bytes(),
                CheckedPackageReadLimits::bounded(),
                &evidence,
            ) else {
                panic!("the {slot} source emission must genuinely admit");
            };
            match (slot, package.type_invariant_form_rows()) {
                ("absent", None) => {}
                ("empty", Some(rows)) => assert!(rows.is_empty()),
                ("populated", Some(rows)) => {
                    assert_eq!(rows.len(), 1);
                    assert_eq!(rows[0].clause.as_ref(), "NonNegative");
                }
                _ => panic!("the {slot} case did not establish its original carrier state"),
            }
            let core = crate::core::ir::original_encoding::encode_original_package_bytes(&package)
                .expect("the original package encodes");
            let equality = crate::oracle::equality::encode_original_package(&package)
                .expect("the equality wrapper encodes the original package");
            let function = package_bytes(&package).expect("the function wrapper encodes");
            for bytes in [core.as_slice(), equality.as_bytes(), function.as_slice()] {
                assert_eq!(bytes, compiled.package().bytes(), "the {slot} owner bytes");
                assert_eq!(
                    bytes,
                    compiled.context().package_bytes(),
                    "the {slot} context"
                );
            }
            let CheckedPackageV2ReadResult::Admitted(readback) =
                CheckedPackageV2::read(&core, CheckedPackageReadLimits::bounded(), &evidence)
            else {
                panic!("the original {slot} re-encoding must admit");
            };
            assert_eq!(
                readback.graph().to_owned_wire(),
                package.graph().to_owned_wire()
            );
        }
    }

    /// The owner-path identity comparison reads FSLs closure bytes, which carry the packages
    /// `requirement_items`; `package_bytes` must be the one canonical re-encoding that carries them
    /// too (QSL-2940: it once dropped them, so every such package was refused OwnerIdentityMismatch).
    #[test]
    fn package_bytes_carry_requirement_items_and_equal_the_fsl_closure_bytes() {
        let compiled = filament_codegen_core::core::fsl_replay::compile_admitted(
            fsl_replay_spine::spine::compile::CompileRequest::new(
            fsl_replay_spine::spine::compile::CompileUnit {
                source: fsl_foundation::SourceIdentity::new("test", "bytes.native"),
                package_name: "bytes".to_owned(),
                path: "bytes.native",
                bytes: b"language \"ix:native\" edition \"1-draft\";\nprofile v = \"filament.value.complete/v1\";\nfunction t using v(x: Int[0, 9]): Int[0, 10] pure { x + 1 }\n",
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &fsl_replay_spine::spine::DependencyInput::default(),
            fsl_replay_base::limits::spine_limits::StageLimits::default(),
            fsl_replay_base::bounds::ReplayLimits::default(),
            )
        )
        .expect("the one-operation package compiles");
        let mut evidence = CheckedPackageEvidence::new();
        evidence.support_feature("filament.value.complete/v1");
        let CheckedPackageV2ReadResult::Admitted(package) = CheckedPackageV2::read(
            compiled.package().bytes(),
            CheckedPackageReadLimits::bounded(),
            &evidence,
        ) else {
            panic!("the one-operation package is admitted");
        };
        assert!(
            !package.requirement_items().is_empty(),
            "FSL emits a requirement item for the scalar operation"
        );
        let bytes = package_bytes(&package).expect("the package encodes");
        assert_eq!(bytes, compiled.package().bytes());
        assert_eq!(
            bytes,
            crate::core::ir::original_encoding::encode_original_package_bytes(&package)
                .expect("the original package encodes")
        );
    }

    const SOURCE: &str = concat!(
        "language \"ix:native\" edition \"1-draft\";\n",
        "profile v = \"filament.value.complete/v1\";\n",
        "function f using v(x: Integer): Integer pure { x }\n",
        "function g using v(x: Integer): Integer pure { x }\n",
    );
    const OTHER_SOURCE: &str = concat!(
        "language \"ix:native\" edition \"1-draft\";\n",
        "profile v = \"filament.value.complete/v1\";\n",
        "function f using v(x: Integer): Integer pure { x }\n",
    );
    const LIBRARY_SOURCE: &str = concat!(
        "language \"ix:native\" edition \"1-draft\";\n",
        "profile v = \"filament.value.complete/v1\";\n",
        "function imported using v(x: Integer): Integer pure { x }\n",
        "function outer using v(x: Integer): Integer pure { imported(x) }\n",
    );

    fn identity() -> SourceIdentity {
        SourceIdentity::new("agent-ix", "function-owner")
    }

    fn admitted() -> (CheckedPackageV2, CheckedNodeId, CheckedNodeId) {
        let compiled = acquire_checked_closure(
            CompileUnit {
                source: identity(),
                package_name: "function-owner".to_owned(),
                path: "function-owner.native",
                bytes: SOURCE.as_bytes(),
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &DependencyInput::default(),
            StageLimits::default(),
            ReplayLimits::default(),
        )
        .expect("genuine checked source");
        let mut evidence = CheckedPackageEvidence::new();
        evidence.support_feature("filament.value.complete/v1");
        let read = CheckedPackageV2::read(
            compiled.package().package().bytes(),
            CheckedPackageReadLimits::bounded(),
            &evidence,
        );
        let CheckedPackageV2ReadResult::Admitted(package) = read else {
            panic!("the same FSL emission must be admitted by Contract IR: {read:?}");
        };
        let function = |name: &str| {
            package
                .resolved_graph()
                .nodes
                .iter()
                .find(|node| {
                    node.declaration
                        .as_ref()
                        .is_some_and(|decl| decl.qualified_name == [Box::<str>::from(name)])
                })
                .expect("named source function")
                .node_id
                .clone()
        };
        let f = function("f");
        let g = function("g");
        (*package, f, g)
    }

    fn separately_admitted_unit() -> CheckedPackageV2 {
        let compiled = acquire_checked_closure(
            CompileUnit {
                source: identity(),
                package_name: "function-owner".to_owned(),
                path: "function-owner.native",
                bytes: OTHER_SOURCE.as_bytes(),
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &DependencyInput::default(),
            StageLimits::default(),
            ReplayLimits::default(),
        )
        .expect("second genuine checked source");
        let mut evidence = CheckedPackageEvidence::new();
        evidence.support_feature("filament.value.complete/v1");
        let CheckedPackageV2ReadResult::Admitted(package) = CheckedPackageV2::read(
            compiled.package().package().bytes(),
            CheckedPackageReadLimits::bounded(),
            &evidence,
        ) else {
            panic!("the second FSL emission must be admitted by Contract IR");
        };
        *package
    }

    fn imported() -> (
        CheckedPackageV2,
        Arc<CheckedPackageV2>,
        CheckedNodeId,
        DependencyInput,
        String,
    ) {
        let library_source = SourceIdentity::new("agent-ix", "function-library");
        let library_compiled = acquire_checked_closure(
            CompileUnit {
                source: library_source.clone(),
                package_name: "test/function-library".to_owned(),
                path: "function-library.native",
                bytes: LIBRARY_SOURCE.as_bytes(),
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &DependencyInput::default(),
            StageLimits::default(),
            ReplayLimits::default(),
        )
        .expect("genuine library source");
        let mut library_evidence = CheckedPackageEvidence::new();
        library_evidence.support_feature("filament.value.complete/v1");
        let library_read = CheckedPackageV2::read(
            library_compiled.package().package().bytes(),
            CheckedPackageReadLimits::bounded(),
            &library_evidence,
        );
        let CheckedPackageV2ReadResult::Admitted(library) = library_read else {
            panic!("Contract IR must admit the library: {library_read:?}");
        };
        let library = Arc::new(*library);
        let function = library
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.declaration.as_ref().is_some_and(|declaration| {
                    declaration.qualified_name == [Box::<str>::from("imported")]
                })
            })
            .expect("library function declaration")
            .node_id
            .clone();
        let unit_source = concat!(
            "language \"ix:native\" edition \"1-draft\";\n",
            "profile v = \"filament.value.complete/v1\";\n",
            "import \"test/function-library\" as lib;\n",
            "function caller using v(x: Integer): Integer pure { lib::imported(x) }\n",
        );
        let dependencies = DependencyInput::new([fsl_replay_spine::spine::SuppliedLibrary {
            identity: "test/function-library".to_owned(),
            source: library_source,
            path: "function-library.native".to_owned(),
            bytes: LIBRARY_SOURCE.as_bytes().to_vec(),
        }])
        .expect("one authentic supplied library");
        let unit_compiled = acquire_checked_closure(
            CompileUnit {
                source: identity(),
                package_name: "function-importer".to_owned(),
                path: "function-importer.native",
                bytes: unit_source.as_bytes(),
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &dependencies,
            StageLimits::default(),
            ReplayLimits::default(),
        )
        .expect("unit imports the supplied library");
        let mut unit_evidence = CheckedPackageEvidence::new();
        unit_evidence.support_feature("filament.value.complete/v1");
        unit_evidence
            .insert_dependency_package("test/function-library", Arc::clone(&library))
            .expect("retain the admitted declaring package");
        let CheckedPackageV2ReadResult::Admitted(unit) = CheckedPackageV2::read(
            unit_compiled.package().package().bytes(),
            CheckedPackageReadLimits::bounded(),
            &unit_evidence,
        ) else {
            panic!("Contract IR must admit the importing unit");
        };
        (
            *unit,
            library,
            function,
            dependencies,
            unit_source.to_owned(),
        )
    }

    fn meter_with_work(work_units: u64) -> Meter {
        let large = u64::from(u32::MAX);
        Meter::new(ScalarLimits {
            integer_bits: large,
            decimal_digits: large,
            scale_expansion: large,
            text_input_bytes: large,
            text_scalars: large,
            normalized_scalars: large,
            unit_edges: large,
            value_occurrences: large,
            work_units,
            result_units: large,
            projection_bytes: u64::MAX,
        })
    }

    fn meter() -> Meter {
        meter_with_work(u64::from(u32::MAX))
    }

    struct EchoFactory;
    impl BodyFactory for EchoFactory {
        fn begin(&self) -> Box<dyn Body> {
            Box::new(EchoBody)
        }
    }
    struct EchoBody;
    impl Body for EchoBody {
        fn resume(
            &mut self,
            input: Resume,
            _context: &mut filament_eval::LiveContext,
            _meter: &mut Meter,
        ) -> Result<Transition, filament_eval::BodyFailure> {
            match input {
                Resume::Start(mut arguments) if arguments.len() == 1 => {
                    Ok(Transition::Done(Evaluation::completed(arguments.remove(0))))
                }
                _ => Err(InternalFault::new("generated_function", "unexpected_resume").into()),
            }
        }
    }

    struct SitedCallFactory {
        callee: NodeKey,
        site: Location,
    }

    impl BodyFactory for SitedCallFactory {
        fn begin(&self) -> Box<dyn Body> {
            Box::new(SitedCallBody {
                callee: self.callee.clone(),
                site: self.site.clone(),
            })
        }
    }

    struct SitedCallBody {
        callee: NodeKey,
        site: Location,
    }

    impl Body for SitedCallBody {
        fn resume(
            &mut self,
            input: Resume,
            _context: &mut filament_eval::LiveContext,
            _meter: &mut Meter,
        ) -> Result<Transition, filament_eval::BodyFailure> {
            match input {
                Resume::Start(arguments) => Ok(Transition::Call(ChildRequest {
                    callee: self.callee.clone(),
                    arguments,
                    site: self.site.clone(),
                })),
                Resume::Child(result) => Ok(Transition::Done(*result)),
                Resume::Again => {
                    Err(InternalFault::new("generated_function", "unexpected_resume").into())
                }
            }
        }
    }

    #[trace("TC-031", "FR-021-AC-35", "FR-021-AC-36")]
    #[test]
    fn checked_owner_path_applies_a_genuine_source_callable() {
        let (package, f, _) = admitted();
        let dependencies = DependencyInput::default();
        let mut meter = meter();
        let value = Value::Integer(Integer::from(4_u64));
        let result = apply_checked_function(
            CheckedFunctionSource {
                source: identity(),
                path: "function-owner.native",
                bytes: SOURCE.as_bytes(),
                packages: &[],
                dependencies: &dependencies,
                limits: StageLimits::default(),
                replay_limits: ReplayLimits::default(),
                body_resources: CheckedFunctionResources::default(),
            },
            &package,
            &package,
            &f,
            vec![value],
            ObjectClosure::default(),
            &mut meter,
            #[expect(
                clippy::result_large_err,
                reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
            )]
            |_, _, _| Ok(EchoFactory),
        )
        .expect("same source and admitted identities")
        .expect("leaf terminal result");
        assert!(matches!(
            result.outcome,
            FamilyOutcome::Evaluated(Outcome::Completed(Value::Integer(ref number)))
                if *number == Integer::from(4_u64)
        ));
    }

    #[trace("TC-031", "FR-021-AC-35", "FR-021-AC-36")]
    #[test]
    fn checked_owner_path_applies_a_locked_imported_callable() {
        let (unit, library, function, dependencies, source_bytes) = imported();
        assert_ne!(unit.name(), library.name());
        assert!(unit
            .lock()
            .dependency_selections
            .iter()
            .any(|selection| selection.identity.as_ref() == library.name()));
        let mut meter = meter();
        let result = apply_checked_function(
            CheckedFunctionSource {
                source: identity(),
                path: "function-importer.native",
                bytes: source_bytes.as_bytes(),
                packages: &[],
                dependencies: &dependencies,
                limits: StageLimits::default(),
                replay_limits: ReplayLimits::default(),
                body_resources: CheckedFunctionResources::default(),
            },
            &unit,
            &library,
            &function,
            vec![Value::Integer(Integer::from(6_u64))],
            ObjectClosure::default(),
            &mut meter,
            #[expect(
                clippy::result_large_err,
                reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
            )]
            |handle, selection, _| {
                assert_eq!(
                    selection.owner_package_name(),
                    &owner_name(&library).expect("IR library identity")
                );
                assert_eq!(
                    selection.key(),
                    &checked_function_key(&library, &function).expect("IR declaration identity")
                );
                assert_eq!(
                    handle.handle().package_name(),
                    &owner_name(&unit).expect("IR unit identity")
                );
                Ok(EchoFactory)
            },
        )
        .expect("FSL selected the locked imported declaration")
        .expect("the leaf completed the imported callable");
        assert!(matches!(
            result.outcome,
            FamilyOutcome::Evaluated(Outcome::Completed(Value::Integer(ref number)))
                if *number == Integer::from(6_u64)
        ));
    }

    #[trace("TC-031", "FR-021-AC-17", "FR-021-AC-36")]
    #[test]
    fn nested_call_site_comes_from_the_selected_checked_body() {
        let (unit, library, imported_function, dependencies, source_bytes) = imported();
        let acquired = acquire_checked_closure(
            CompileUnit {
                source: identity(),
                package_name: "function-importer".to_owned(),
                path: "function-importer.native",
                bytes: source_bytes.as_bytes(),
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &dependencies,
            StageLimits::default(),
            ReplayLimits::default(),
        )
        .expect("FSL retains the imported closure");
        let handle = &acquired;
        let caller = unit
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.declaration.as_ref().is_some_and(|declaration| {
                    declaration.qualified_name == [Box::<str>::from("caller")]
                })
            })
            .expect("admitted caller")
            .node_id
            .clone();
        let call = unit
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.node_tag.as_ref() == "expression" && node.semantic_form.as_ref() == "call"
            })
            .expect("checked nested call")
            .node_id
            .clone();
        let occurrence = unit
            .source_map()
            .iter()
            .find(|entry| entry.node_id == call && entry.role == CheckedOccurrenceRole::Expression)
            .expect("exact expression occurrence in the IR-admitted source map");
        let caller_selection = select_checked_callable(&unit, &unit, &caller, handle)
            .expect("FSL selects the own caller");
        let site = selected_nested_call_site(&unit, &call, handle, &caller_selection)
            .expect("FSL issues this caller's nested site");
        assert_eq!(site.owner_package_name(), &owner_name(&unit).unwrap());
        let issued = handle
            .handle()
            .nested_call_site(
                &caller_selection,
                NestedCallOccurrence::new(
                    checked_function_key(&unit, &call).expect("admitted call identity"),
                    occurrence.ordinal,
                ),
            )
            .expect("FSL issues the IR-selected occurrence");
        assert_eq!(site.location(), issued.location());
        assert!(matches!(
            &site.location().origin,
            filament_semantic_value::location::ExpressionOwner::Body { function, .. } if function == "caller"
        ));

        let wrong_ordinal = handle.handle().nested_call_site(
            &caller_selection,
            NestedCallOccurrence::new(
                checked_function_key(&unit, &call).expect("admitted call identity"),
                occurrence.ordinal + 100,
            ),
        );
        assert!(matches!(
            wrong_ordinal,
            Err(NestedCallSiteRefusal::UnknownOccurrence)
        ));

        let imported_selection =
            select_checked_callable(&unit, &library, &imported_function, handle)
                .expect("FSL selects the imported declaration");
        assert!(matches!(
            selected_nested_call_site(&unit, &call, handle, &imported_selection),
            Err(CheckedFunctionError::OwnerIdentityMismatch)
        ));

        let outer = library
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.declaration.as_ref().is_some_and(|declaration| {
                    declaration.qualified_name == [Box::<str>::from("outer")]
                })
            })
            .expect("admitted imported caller")
            .node_id
            .clone();
        let imported_call = library
            .resolved_graph()
            .nodes
            .iter()
            .find(|node| {
                node.node_tag.as_ref() == "expression" && node.semantic_form.as_ref() == "call"
            })
            .expect("admitted imported caller's call")
            .node_id
            .clone();
        let outer_selection = select_checked_callable(&unit, &library, &outer, handle)
            .expect("FSL selects the imported caller");
        let imported_site =
            selected_nested_call_site(&library, &imported_call, handle, &outer_selection)
                .expect("FSL issues the imported caller's site");
        assert_eq!(
            imported_site.owner_package_name(),
            &owner_name(&library).expect("IR library identity")
        );
        assert!(matches!(
            &imported_site.location().origin,
            filament_semantic_value::location::ExpressionOwner::Body { function, .. } if function == "outer"
        ));
    }

    #[trace("TC-031", "FR-021-AC-17", "FR-021-AC-35", "FR-021-AC-36")]
    #[test]
    fn own_and_imported_callers_charge_their_checked_nested_site() {
        let (unit, library, _, dependencies, source_bytes) = imported();
        for (caller_package, caller_name, callee_name) in [
            (&unit, "caller", "imported"),
            (&library, "outer", "imported"),
        ] {
            let function = |package: &CheckedPackageV2, name: &str| {
                package
                    .resolved_graph()
                    .nodes
                    .iter()
                    .find(|node| {
                        node.declaration.as_ref().is_some_and(|declaration| {
                            declaration.qualified_name == [Box::<str>::from(name)]
                        })
                    })
                    .expect("admitted callable")
                    .node_id
                    .clone()
            };
            let caller = function(caller_package, caller_name);
            let callee = function(&library, callee_name);
            let call = caller_package
                .resolved_graph()
                .nodes
                .iter()
                .find(|node| {
                    node.node_tag.as_ref() == "expression" && node.semantic_form.as_ref() == "call"
                })
                .expect("admitted nested call")
                .node_id
                .clone();
            let source = || CheckedFunctionSource {
                source: identity(),
                path: "function-importer.native",
                bytes: source_bytes.as_bytes(),
                packages: &[],
                dependencies: &dependencies,
                limits: StageLimits::default(),
                replay_limits: ReplayLimits::default(),
                body_resources: CheckedFunctionResources::default(),
            };
            let argument = || vec![Value::Integer(Integer::from(6_u64))];

            let mut baseline_meter = meter();
            apply_checked_function(
                source(),
                &unit,
                caller_package,
                &caller,
                argument(),
                ObjectClosure::default(),
                &mut baseline_meter,
                #[expect(
                    clippy::result_large_err,
                    reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
                )]
                |_, _, _| Ok(EchoFactory),
            )
            .expect("root selection and registration")
            .expect("root completes without a child");
            let root_work = baseline_meter.consumed(LimitKind::WorkUnits);
            assert!(root_work > 0, "the root call must charge before its body");

            let mut full_meter = meter();
            let completed = apply_checked_function(
                source(),
                &unit,
                caller_package,
                &caller,
                argument(),
                ObjectClosure::default(),
                &mut full_meter,
                #[expect(
                    clippy::result_large_err,
                    reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
                )]
                |handle, caller_selection, _| {
                    let callee_selection =
                        select_checked_callable(&unit, &library, &callee, handle)?;
                    let site =
                        selected_nested_call_site(caller_package, &call, handle, caller_selection)?;
                    Ok(SitedCallFactory {
                        callee: callee_selection.key().clone(),
                        site: site.location().clone(),
                    })
                },
            )
            .expect("FSL selects both callables and the checked child site")
            .expect("the leaf applies the interpreted child");
            assert!(matches!(
                completed.outcome,
                FamilyOutcome::Evaluated(Outcome::Completed(Value::Integer(ref number)))
                    if *number == Integer::from(6_u64)
            ));
            assert!(full_meter.admission_count() >= 2, "root and child charges");
            assert!(
                full_meter.consumed(LimitKind::WorkUnits) > root_work,
                "the nested call follows the admitted root charge"
            );

            let mut limited_meter = meter_with_work(root_work);
            let mut issued_site = None;
            let denied = apply_checked_function(
                source(),
                &unit,
                caller_package,
                &caller,
                argument(),
                ObjectClosure::default(),
                &mut limited_meter,
                #[expect(
                    clippy::result_large_err,
                    reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
                )]
                |handle, caller_selection, _| {
                    let callee_selection =
                        select_checked_callable(&unit, &library, &callee, handle)?;
                    let site =
                        selected_nested_call_site(caller_package, &call, handle, caller_selection)?;
                    issued_site = Some(site.location().clone());
                    Ok(SitedCallFactory {
                        callee: callee_selection.key().clone(),
                        site: site.location().clone(),
                    })
                },
            )
            .expect("the same checked child site is issued before Begin")
            .expect("denied child charge is a located evaluation");
            assert!(matches!(
                denied.outcome,
                FamilyOutcome::Evaluated(Outcome::Incomplete(_))
            ));
            assert_eq!(denied.location, issued_site);
            assert_eq!(limited_meter.consumed(LimitKind::WorkUnits), root_work);
        }
    }

    #[trace("TC-031", "FR-021-AC-35")]
    #[test]
    fn malformed_source_stops_at_acquisition() {
        let (package, f, _) = admitted();
        let dependencies = DependencyInput::default();
        let mut meter = meter();
        let refusal = apply_checked_function(
            CheckedFunctionSource {
                source: identity(),
                path: "function-owner.native",
                bytes: b"not a FSL unit",
                packages: &[],
                dependencies: &dependencies,
                limits: StageLimits::default(),
                replay_limits: ReplayLimits::default(),
                body_resources: CheckedFunctionResources::default(),
            },
            &package,
            &package,
            &f,
            vec![Value::Integer(Integer::from(4_u64))],
            ObjectClosure::default(),
            &mut meter,
            #[expect(
                clippy::result_large_err,
                reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
            )]
            |_, _, _| Ok(EchoFactory),
        )
        .expect_err("malformed source must issue no checked handle");
        assert!(matches!(refusal, CheckedFunctionError::Acquisition(_)));
    }

    #[trace("TC-031", "FR-021-AC-37")]
    #[test]
    fn genuine_other_unit_identity_stops_before_lookup_or_registration() {
        let (package, f, _) = admitted();
        let other = separately_admitted_unit();
        assert_eq!(package.name(), other.name());
        assert_ne!(
            package_bytes(&package).unwrap(),
            package_bytes(&other).unwrap()
        );
        let dependencies = DependencyInput::default();
        let mut meter = meter();
        let refusal = apply_checked_function(
            CheckedFunctionSource {
                source: identity(),
                path: "function-owner.native",
                bytes: SOURCE.as_bytes(),
                packages: &[],
                dependencies: &dependencies,
                limits: StageLimits::default(),
                replay_limits: ReplayLimits::default(),
                body_resources: CheckedFunctionResources::default(),
            },
            &other,
            &package,
            &f,
            vec![Value::Integer(Integer::from(4_u64))],
            ObjectClosure::default(),
            &mut meter,
            #[expect(
                clippy::result_large_err,
                reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
            )]
            |_, _, _| Ok(EchoFactory),
        )
        .expect_err("another admitted unit cannot authorize this source");
        assert!(matches!(
            refusal,
            CheckedFunctionError::OwnerIdentityMismatch
        ));
    }

    #[trace("TC-031", "FR-021-AC-35", "FR-021-AC-37")]
    #[test]
    fn unrelated_declaring_package_cannot_authorize_a_callable() {
        let (unit, f, _) = admitted();
        let unrelated = separately_admitted_unit();
        assert_eq!(unit.name(), unrelated.name());
        assert_ne!(
            package_bytes(&unit).unwrap(),
            package_bytes(&unrelated).unwrap()
        );
        let acquisition = acquire_checked_closure(
            CompileUnit {
                source: identity(),
                package_name: "function-owner".to_owned(),
                path: "function-owner.native",
                bytes: SOURCE.as_bytes(),
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &DependencyInput::default(),
            StageLimits::default(),
            ReplayLimits::default(),
        )
        .expect("genuine checked source");
        assert!(matches!(
            select_checked_callable(&unit, &unrelated, &f, &acquisition),
            Err(CheckedFunctionError::OwnerIdentityMismatch)
        ));
    }

    #[trace("TC-031", "FR-021-AC-37")]
    #[test]
    fn post_lookup_guard_refuses_a_genuine_second_selection() {
        let (package, f, g) = admitted();
        let acquisition = acquire_checked_closure(
            CompileUnit {
                source: identity(),
                package_name: "function-owner".to_owned(),
                path: "function-owner.native",
                bytes: SOURCE.as_bytes(),
            },
            &fsl_model_intake::ModelPackageInput::new(),
            &DependencyInput::default(),
            StageLimits::default(),
            ReplayLimits::default(),
        )
        .expect("same source");
        let owner = owner_name(&package).expect("IR package id");
        let second = acquisition
            .handle()
            .lookup_callable(
                &owner,
                &checked_function_key(&package, &g).expect("IR node id"),
            )
            .expect("genuine second callable");
        assert!(matches!(
            validate_selected_callable(
                &owner,
                &checked_function_key(&package, &f).expect("IR node id"),
                &second,
            ),
            Err(CheckedFunctionError::OwnerIdentityMismatch)
        ));
    }

    #[trace("TC-031", "FR-021-AC-37")]
    #[test]
    fn typed_facade_outcomes_keep_distinct_serializable_cause_codes() {
        let (package, _, _) = admitted();
        let owner = owner_name(&package).expect("IR package id");
        let cases = [
            map_lookup_refusal(CallableLookupRefusal::Unknown),
            map_lookup_refusal(CallableLookupRefusal::Foreign(owner.clone())),
            map_lookup_refusal(CallableLookupRefusal::WrongKind),
            map_selection_refusal(SelectionRefusal::WrongAcquisition),
            map_begin_refusal(ApplicationBeginRefusal::WrongAcquisition),
        ];
        let encoded = cases
            .iter()
            .map(|refusal| serde_json::to_value(refusal).expect("serializable claim refusal"))
            .collect::<Vec<_>>();
        let pairs = encoded
            .iter()
            .map(|record| {
                (
                    record["code"].as_str().expect("outer code"),
                    record["cause_code"].as_str().expect("cause code"),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            pairs,
            [
                ("facade_lookup", "lookup.unknown"),
                ("facade_lookup", "lookup.foreign"),
                ("facade_lookup", "lookup.wrong_kind"),
                ("selection_refused", "selection.wrong_acquisition"),
                ("application_begin_refused", "begin.wrong_acquisition"),
            ]
        );
        assert!(encoded[1]["detail"]
            .as_str()
            .is_some_and(|s| s.contains(owner.as_str())));
        assert!(map_registration(Admission::Accepted).is_none());
        for (admission, code) in [
            (Admission::RegistrySealed, "registration.registry_sealed"),
            (
                Admission::CallableNotAdmitted,
                "registration.callable_not_admitted",
            ),
            (
                Admission::SignatureMismatch,
                "registration.signature_mismatch",
            ),
            (
                Admission::DuplicateBinding,
                "registration.duplicate_binding",
            ),
        ] {
            let refusal = map_registration(admission).expect("non-accepted admission");
            let record = serde_json::to_value(refusal).expect("serializable claim refusal");
            assert_eq!(record["code"], "registration_not_accepted");
            assert_eq!(record["cause_code"], code);
        }
    }
}
