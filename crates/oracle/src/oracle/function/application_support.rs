// SPDX-License-Identifier: AGPL-3.0-or-later
//! FR-021: apply a generated body through FSL's retained checked closure.

use fsl_semantics::library::LibraryName;
use fsl_semantics_model::model::normalize::ModelRefusal;
use ix_trace_rs::implements;

use filament_contract_model::{
    encode_checked_package_v2_with_type_invariant_forms, CheckedNodeId, CheckedOccurrenceRole,
    CheckedPackageSidecarsRef, CheckedPackageSourceCorrespondenceRef, CheckedPackageV2,
    ContractSourceKeyV1, ProtocolCorrelationProvenance,
};
use filament_eval::{Admission, BodyFactory, CallFailure, Evaluation, Exec};
use filament_exact::{NodeKey, Value};
use filament_semantic_value::object_closure::ObjectClosure;
use fsl_foundation::exec::{Exec as FslExec, StorageOwner};
use fsl_foundation::SourceIdentity;
use fsl_replay::acquire_checked_closure;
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

/// Caller-owned limits, cancellation and live storage for the generated body's FSV work.
#[derive(Clone)]
pub struct CheckedFunctionResources {
    /// Limits for assembling the selected owner's nominal environment.
    pub environment_limits: filament_semantic_value::declaration::TypeEnvironmentLimits,
    /// The caller's value bounds and cancellation handle.
    pub bounds: filament_exact::Bounds,
    /// The cancellation handle shared with `bounds` and nominal environment admission.
    pub cancel: filament_exact::Cancel,
    /// The caller's owner of live allocated bytes.
    pub storage: filament_exact::StorageBudget,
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
    /// Caller-owned execution bounds stopped checked owner access.
    Stopped,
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
    /// Caller-owned execution bounds stopped checked owner access.
    #[error("checked owner access stopped: {0:?}")]
    Stopped(filament_exact::Stop),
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
    /// Begin refused before body invocation or application item admission.
    #[error(transparent)]
    ApplicationBeginRefused(ApplicationBeginRefusal),
}

impl CheckedFunctionError {
    /// The stable category, independent of the original typed payload.
    pub fn code(&self) -> CheckedFunctionErrorCode {
        match self {
            Self::Stopped(_) => CheckedFunctionErrorCode::Stopped,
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
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
) -> Result<NodeKey, CheckedFunctionError> {
    let key = ContractSourceKeyV1::from_v2_request(package, node)
        .ok_or(CheckedFunctionError::InvalidIdentity)?;
    fsl_package::wire_id::structural_key(key.structural_key(), bounds, storage).map_err(|error| {
        match error {
            fsl_package::wire_id::WireIdError::Stopped(stop) => CheckedFunctionError::Stopped(stop),
            _ => CheckedFunctionError::InvalidIdentity,
        }
    })
}

#[expect(
    clippy::result_large_err,
    reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
)]
pub(super) fn owner_name(package: &CheckedPackageV2) -> Result<LibraryName, CheckedFunctionError> {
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
pub(super) fn package_bytes(package: &CheckedPackageV2) -> Result<Vec<u8>, CheckedFunctionError> {
    let correlation_rows = match package.protocol_correlation_provenance() {
        ProtocolCorrelationProvenance::Unavailable(_) => None,
        ProtocolCorrelationProvenance::Complete(table) => Some(
            table
                .groups()
                .flat_map(|group| group.clauses().iter().cloned())
                .collect::<Vec<_>>(),
        ),
    };
    let requirement_items = package.requirement_items();
    let path_condition_frames = package.path_condition_frames();
    encode_checked_package_v2_with_type_invariant_forms(
        package.name(),
        package.lock(),
        &package.graph().to_owned_wire(),
        CheckedPackageSourceCorrespondenceRef {
            source_map: package.source_map(),
            refinement_step_rows: package.refinement_step_rows(),
        },
        CheckedPackageSidecarsRef {
            checked_term_data: package.checked_term_data(),
            claim_names: package.claim_names(),
            temporal_bindings: package.temporal_bindings(),
            temporal_clause_names: package.temporal_clause_names(),
            schedulability_claims: package.schedulability_claim_rows(),
            operation_effects: package.operation_effect_rows(),
            operation_bodies: package.operation_body_rows(),
        },
        (!requirement_items.is_empty()).then_some(requirement_items),
        correlation_rows.as_deref(),
        (!path_condition_frames.is_empty()).then_some(path_condition_frames),
        package.type_invariant_form_rows(),
        package.capability_report(),
        package.diagnostics(),
        filament_canonical::Limits::new(u64::MAX),
    )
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
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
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
    let expected_function = checked_function_key(declaring_package, function, bounds, storage)?;
    let selection = handle
        .lookup_callable(&expected_owner, &expected_function, bounds, storage)
        .map_err(CheckedFunctionError::FacadeLookup)?;
    validate_selected_callable(&expected_owner, &expected_function, &selection)?;
    Ok(selection)
}

#[expect(
    clippy::result_large_err,
    reason = "preserve inline ModelRefusal declaration-key detail under caller funding; boxing adds an unfunded allocation"
)]
pub(super) fn validate_selected_callable(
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
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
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
    let call_wire = checked_function_key(declaring_package, call, bounds, storage)?;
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
            bounds,
            storage,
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
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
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
        let node_key = checked_function_key(declaring_package, &node.node_id, bounds, storage)?;
        match handle.nominal_declaration(selection, &node_key, bounds, storage) {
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
    let bounds = &source.body_resources.bounds;
    let storage = &source.body_resources.storage;
    let packages = fsl_model_intake::package_input_from_documents(
        source.packages.iter().copied(),
        bounds,
        storage,
    )
    .map_err(|failure| match failure {
        fsl_model_intake::ReadFailure::Refused(refusal) => {
            CheckedFunctionError::ModelIntake(refusal)
        }
        fsl_model_intake::ReadFailure::Stopped(stop) => CheckedFunctionError::Stopped(stop),
    })?;
    let exec = FslExec::route_root(
        bounds,
        StorageOwner::new(storage.clone(), "filament.codegen.checked_closure"),
    );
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
        &exec,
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
    bounds: &filament_exact::Bounds,
    storage: &filament_exact::StorageBudget,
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
                            value_type
                                .checked_copy(bounds, storage)
                                .map_err(CheckedFunctionError::Stopped)?,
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
                            value_type
                                .checked_copy(bounds, storage)
                                .map_err(CheckedFunctionError::Stopped)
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
                        } => {
                            let identifier = filament_exact::Identifier::construct(
                                member.identifier().to_owned(),
                                bounds,
                                storage,
                            )
                            .map_err(CheckedFunctionError::Stopped)?;
                            let payload = payload
                                .iter()
                                .map(|value_type| {
                                    value_type
                                        .checked_copy(bounds, storage)
                                        .map_err(CheckedFunctionError::Stopped)
                                })
                                .collect::<Result<Vec<_>, _>>()?;
                            Ok(UnionMemberDeclaration::resolved(identifier, payload))
                        }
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
    exec: &mut Exec<'_>,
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
    let selection = select_checked_callable(
        admitted_unit,
        declaring_package,
        function,
        &acquired,
        &source.body_resources.bounds,
        &source.body_resources.storage,
    )?;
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
        .begin_call_default(&selection, arguments, &environment, exec)
        .map_err(CheckedFunctionError::ApplicationBeginRefused)?;
    Ok(session.run())
}
