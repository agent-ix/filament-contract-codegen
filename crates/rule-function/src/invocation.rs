// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_codegen_core::core::shape::{
    AdmittedShape, CheckedDeclarations, IntegerDomain, Refusal as ShapeRefusal, Scalar, Shape,
};
use filament_codegen_user_source::UserSourceSnapshot;
use filament_contract_model::{
    CheckedAbstractionField, CheckedAbstractionFrame, CheckedAbstractionParameter, CheckedNodeId,
    CheckedNodeKind, CheckedTerm, CompositeTypeForm, ExactTypeProjection,
};
use filament_exact::{Bounds, Needed, PhysicalStop, Stop, StorageBudget, StorageLease, Value};
use fsl_package::{
    BarePackage, BareWorld, ContractProof, OperationBinding, ProofJob, ProofMember,
    ProofSelectionRefusal,
};
use ix_trace_rs::implements;

use super::{
    resolve_layout, source, IntegerRange, LibrarySource, RangeFacts, ResolveCode, ResolveError,
    ResolvedPreservationFunction, RustBindingLayout,
};

/// The implementation activity the selected checked proof requires.
#[derive(Debug)]
pub enum Invocation<'a> {
    /// Evaluate the original checked Value or Definedness rule using inputs.
    InputsOnly,
    /// Check the exact generated contract used by the original caller.
    Contract(&'a ContractProof<'a>),
    /// Call the resolved implementation from the sealed library snapshot.
    Call {
        /// Original snapshot used by generation, the verifier, and native replay.
        source: &'a UserSourceSnapshot,
        /// Original checked receiver, parameter, result and frame views.
        binding: &'a OperationBinding<'a>,
        /// Checked library entry inside the same source snapshot.
        library_entry: std::path::PathBuf,
        /// Resolved implementation and its complete argument and result ABI.
        resolved: Box<ResolvedPreservationFunction>,
    },
}

/// One renderer-ready member and its original checked proof authority.
pub struct PreparedMember<'a> {
    job: ProofJob<'a>,
    position: usize,
    invocation: Invocation<'a>,
    sites: Vec<ReadSite<'a>>,
    bounds: &'a Bounds,
    storage: &'a StorageBudget,
    _site_storage: StorageLease,
}

/// Shared representations for every checked site of one prepared member, in site order.
pub struct PreparedShapes<'site, 'proof> {
    member: &'site PreparedMember<'proof>,
    shapes: Vec<AdmittedShape<'site>>,
    _storage: StorageLease,
}

impl<'site, 'proof> PreparedShapes<'site, 'proof> {
    /// Borrow the already prepared invocation and original checked site identities.
    pub const fn member(&self) -> &'site PreparedMember<'proof> {
        self.member
    }

    /// Borrow the same shapes for emission, outcome construction, or replay.
    pub fn shapes(&self) -> &[AdmittedShape<'site>] {
        &self.shapes
    }

    /// Reconstruct one original site's concrete playback value under its original budget.
    #[implements("FR-022-AC-46")]
    pub fn decode_site(
        &self,
        position: usize,
        words: &[i128],
    ) -> Result<Value, ShapeRefusal<'site>> {
        let shape = self
            .shapes
            .get(position)
            .ok_or_else(|| ShapeRefusal::Unsupported {
                path: Vec::new(),
                kind: "unknown-proof-site",
            })?;
        shape.decode(words, self.member.bounds, self.member.storage)
    }

    /// Check the exact proof-scoped bounds, storage and admitted call snapshot.
    pub fn belongs_to(
        &self,
        bounds: &Bounds,
        storage: &StorageBudget,
        source: Option<&UserSourceSnapshot>,
    ) -> bool {
        std::ptr::eq(self.member.bounds, bounds)
            && std::ptr::eq(self.member.storage, storage)
            && match &self.member.invocation {
                Invocation::Call { source: prepared, .. } => {
                    source.is_some_and(|original| std::ptr::eq(*prepared, original))
                }
                Invocation::InputsOnly | Invocation::Contract(_) => true,
            }
    }
}

/// One original checked input or observation supplied to the common representation.
#[derive(Debug)]
pub enum ReadSiteOrigin<'a> {
    /// An input-only member's parameter node, in declaration order.
    Input(&'a CheckedNodeId),
    /// The original Rust field mapping for both entry and current receiver views.
    Receiver(&'a CheckedAbstractionField),
    /// The original Rust argument mapping, in the resolved function's argument order.
    Parameter(&'a CheckedAbstractionParameter),
    /// The original checked success-result view.
    Result(&'a CheckedAbstractionFrame),
    /// The original checked result type of a selected callee.
    ContractResult(&'a CheckedNodeId),
}

/// A site and its Exact type projected through the same admitted package.
#[derive(Debug)]
pub struct ReadSite<'a> {
    origin: ReadSiteOrigin<'a>,
    projection: ExactTypeProjection,
}

impl<'a> ReadSite<'a> {
    /// The original parameter or Rust binding at this site.
    pub const fn origin(&self) -> &ReadSiteOrigin<'a> {
        &self.origin
    }

    /// Borrow the same checked type for symbolic shapes and native playback.
    pub const fn projection(&self) -> &ExactTypeProjection {
        &self.projection
    }
}

impl<'a> PreparedMember<'a> {
    /// Prepare the original member once, using the same positional and source
    /// authority for generation, either backend, and a later concrete replay.
    #[implements("FR-022-AC-41")]
    pub fn prepare(
        job: ProofJob<'a>,
        position: usize,
        source: Option<&'a UserSourceSnapshot>,
        bounds: &'a Bounds,
        storage: &'a StorageBudget,
    ) -> Result<Self, ResolveError> {
        let member = job
            .member(position)
            .ok_or_else(|| source::error(ResolveCode::WrongSelection, "checked proof member"))?;
        let invocation = match member {
            ProofMember::Inputs => Invocation::InputsOnly,
            ProofMember::Contract(contract) => Invocation::Contract(contract),
            ProofMember::Call(call) => {
                let source = source.ok_or_else(|| {
                    source::error(
                        ResolveCode::SourceRead,
                        "checked call requires admitted source",
                    )
                })?;
                Self::resolve_selected(&job, call, source, bounds, storage)?
            }
        };
        let (sites, site_storage) = read_sites(&job, &invocation, bounds, storage)?;
        Ok(Self {
            job,
            position,
            invocation,
            sites,
            bounds,
            storage,
            _site_storage: site_storage,
        })
    }

    /// Derive all representations against the original checked world's declaration authority.
    pub fn admit_shapes<'site>(
        &'site self,
        package: &BarePackage<'_>,
        world: &'site BareWorld,
    ) -> Result<PreparedShapes<'site, 'a>, ShapeRefusal<'site>> {
        if !std::ptr::eq(package.package(), self.job.package()) || !world.belongs_to(package) {
            return Err(ShapeRefusal::Unsupported {
                path: Vec::new(),
                kind: "foreign-proof-world",
            });
        }
        let bounds = self.bounds;
        bounds.poll().map_err(ShapeRefusal::Stopped)?;
        let count = self.sites.len();
        let bytes = count
            .checked_mul(std::mem::size_of::<AdmittedShape<'site>>())
            .ok_or_else(|| {
                ShapeRefusal::Stopped(Stop::Physical(PhysicalStop::Capacity {
                    requested: Needed::Unrepresentable,
                }))
            })?;
        let held = self
            .storage
            .reserve(bytes as u64)
            .map_err(ShapeRefusal::Stopped)?;
        let mut shapes = Vec::new();
        shapes.try_reserve_exact(count).map_err(|_| {
            ShapeRefusal::Stopped(Stop::Physical(PhysicalStop::Allocation {
                requested_bytes: bytes,
            }))
        })?;
        let declarations = CheckedDeclarations::new(world.types(), bounds, self.storage);
        for site in &self.sites {
            shapes.push(AdmittedShape::derive(
                site.projection().value_type(),
                &declarations,
                bounds,
                self.storage,
            )?);
        }
        Ok(PreparedShapes {
            member: self,
            shapes,
            _storage: held,
        })
    }

    fn resolve_selected(
        job: &ProofJob<'a>,
        call: &'a OperationBinding<'a>,
        source: &'a UserSourceSnapshot,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Invocation<'a>, ResolveError> {
        let frame = call.frame();
        let receiver = call.receiver();
        let stopped = |stop| ResolveError {
            code: ResolveCode::Stopped,
            element: frame.operation.to_string(),
            stop: Some(stop),
        };
        bounds.poll().map_err(stopped)?;
        if frame.receiver.as_ref() != "self" {
            return Err(source::error(
                ResolveCode::InvalidFunction,
                "checked call receiver",
            ));
        }
        source
            .verify()
            .map_err(|error| source::error(ResolveCode::SourceRead, error.to_string()))?;
        bounds.poll().map_err(stopped)?;
        let library = LibrarySource::from_crate(source.directory())?;
        let library_entry = library.entry().to_owned();
        let receiver_object = BarePackage::new(job.package())
            .node_key(&receiver.type_id, bounds, storage)
            .map_err(stopped)?
            .ok_or_else(|| source::error(ResolveCode::WrongSelection, frame.operation.as_ref()))?;
        let function = frame.function.join("::");
        let receiver_path = receiver.type_path.join("::");
        let layout = RustBindingLayout {
            operation: &frame.operation,
            declaring_object: receiver_object.clone(),
            receiver_object,
            function: &function,
            receiver: &receiver_path,
            fields: receiver
                .fields
                .iter()
                .map(|field| (field.name.as_ref(), field.field_ident.as_ref()))
                .collect(),
            parameters: frame
                .parameters
                .iter()
                .map(|parameter| (parameter.name.as_ref(), parameter.parameter_ident.as_ref()))
                .collect(),
        };
        let ranges = checked_ranges(job, call, bounds, storage)?;
        let mut resolved = resolve_layout(layout, library, &ranges, false, true)?;
        resolved
            .function
            .parameters
            .sort_by_key(|argument| argument.rust_position);
        if resolved
            .function
            .parameters
            .iter()
            .enumerate()
            .any(|(position, parameter)| position != parameter.rust_position)
        {
            return Err(source::error(
                ResolveCode::InvalidFunction,
                "incomplete Rust argument positions",
            ));
        }
        bounds.poll().map_err(stopped)?;
        Ok(Invocation::Call {
            source,
            binding: call,
            library_entry,
            resolved: Box::new(resolved),
        })
    }

    /// Position in the original checked proof's member inventory.
    pub const fn position(&self) -> usize {
        self.position
    }

    /// Borrow the original value sites in their admitted construction order.
    pub fn read_sites(&self) -> &[ReadSite<'a>] {
        &self.sites
    }

    /// Borrow the original FSL proof for this member.
    pub fn job(&self) -> &ProofJob<'a> {
        &self.job
    }

    /// Borrow the selected call or inputs-only activity.
    pub fn invocation(&self) -> &Invocation<'a> {
        &self.invocation
    }
}

fn read_sites<'a>(
    job: &ProofJob<'a>,
    invocation: &Invocation<'a>,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<(Vec<ReadSite<'a>>, StorageLease), ResolveError> {
    let inputs = match invocation {
        Invocation::InputsOnly => job.input_parameters().map_err(selection_error)?,
        Invocation::Contract(contract) => contract.parameters(),
        Invocation::Call { .. } => &[],
    };
    let count = match invocation {
        Invocation::InputsOnly => inputs.len(),
        Invocation::Contract(_) => inputs.len() + 1,
        Invocation::Call { binding, .. } => {
            binding.receiver().fields.len()
                + binding.frame().parameters.len()
                + usize::from(binding.frame().result_view.is_some())
        }
    };
    let bytes = count
        .checked_mul(std::mem::size_of::<ReadSite<'a>>())
        .ok_or_else(|| {
            stopped_site(Stop::Physical(PhysicalStop::Capacity {
                requested: Needed::Unrepresentable,
            }))
        })?;
    let held = storage.reserve(bytes as u64).map_err(stopped_site)?;
    let mut sites = Vec::new();
    sites.try_reserve_exact(count).map_err(|_| {
        stopped_site(Stop::Physical(PhysicalStop::Allocation {
            requested_bytes: bytes,
        }))
    })?;
    let mut push = |origin, node, width, name| -> Result<(), ResolveError> {
        let projection = job
            .type_projection(node, bounds, storage)
            .map_err(selection_error)?;
        if let Some(width) = width {
            if matches!(projection.value_type(), filament_exact::ValueType::Int(_)) {
                let shape =
                    AdmittedShape::derive_intrinsic(projection.value_type(), bounds, storage)
                        .map_err(|refusal| shape_error(refusal, name))?;
                if !matches!(shape.shape(), Shape::Scalar(Scalar::Integer(domain)) if domain.fits_signed_rust(width))
                {
                    return Err(source::error(ResolveCode::InvalidDomain, name));
                }
            }
        }
        sites.push(ReadSite { origin, projection });
        Ok(())
    };
    match invocation {
        Invocation::InputsOnly | Invocation::Contract(_) => {
            for input in inputs {
                let CheckedTerm::Reference { target } = input else {
                    return Err(source::error(
                        ResolveCode::WrongSelection,
                        "checked input parameter",
                    ));
                };
                push(
                    ReadSiteOrigin::Input(target),
                    target,
                    None,
                    "checked input parameter",
                )?;
            }
            if let Invocation::Contract(contract) = invocation {
                let result = contract.result_type();
                push(
                    ReadSiteOrigin::ContractResult(result),
                    result,
                    None,
                    "checked callee result",
                )?;
            }
        }
        Invocation::Call {
            binding, resolved, ..
        } => {
            for (field, resolved) in binding
                .receiver()
                .fields
                .iter()
                .zip(&resolved.function.fields)
            {
                push(
                    ReadSiteOrigin::Receiver(field),
                    &field.view.type_id,
                    resolved.rust_width,
                    field.name.as_ref(),
                )?;
            }
            for parameter in &resolved.function.parameters {
                let mapping = binding
                    .frame()
                    .parameters
                    .iter()
                    .find(|mapping| {
                        mapping.name.as_ref() == parameter.model_name
                            && mapping.parameter_ident.as_ref() == parameter.rust_name
                    })
                    .ok_or_else(|| {
                        source::error(ResolveCode::WrongSelection, &parameter.model_name)
                    })?;
                push(
                    ReadSiteOrigin::Parameter(mapping),
                    &mapping.view.type_id,
                    parameter.rust_width,
                    mapping.name.as_ref(),
                )?;
            }
            if let Some(result) = &binding.frame().result_view {
                push(
                    ReadSiteOrigin::Result(binding.frame()),
                    &result.type_id,
                    None,
                    "result",
                )?;
            }
        }
    }
    Ok((sites, held))
}

fn selection_error(refusal: ProofSelectionRefusal) -> ResolveError {
    match refusal {
        ProofSelectionRefusal::Stopped(stop) => stopped_site(stop),
        other => source::error(ResolveCode::InvalidDomain, other.to_string()),
    }
}

fn stopped_site(stop: Stop) -> ResolveError {
    ResolveError {
        code: ResolveCode::Stopped,
        element: "checked read site".to_owned(),
        stop: Some(stop),
    }
}

fn shape_error(refusal: ShapeRefusal<'_>, name: &str) -> ResolveError {
    match refusal {
        ShapeRefusal::Stopped(stop) => ResolveError {
            code: ResolveCode::Stopped,
            element: name.to_owned(),
            stop: Some(stop),
        },
        _ => source::error(ResolveCode::InvalidDomain, name),
    }
}

fn checked_ranges(
    job: &ProofJob<'_>,
    call: &OperationBinding<'_>,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<RangeFacts, ResolveError> {
    let range = |node: &CheckedNodeId, name: &str| {
        let domain = job
            .scalar_domain(node, bounds, storage)
            .map_err(|refusal| match refusal {
                ProofSelectionRefusal::Stopped(stop) => ResolveError {
                    code: ResolveCode::Stopped,
                    element: name.to_owned(),
                    stop: Some(stop),
                },
                _ => source::error(ResolveCode::InvalidDomain, name),
            })?;
        let Some(domain) = domain else {
            return Ok(None);
        };
        let shape = AdmittedShape::derive_intrinsic(&domain, bounds, storage)
            .map_err(|refusal| shape_error(refusal, name))?;
        let Shape::Scalar(Scalar::Integer(IntegerDomain::Inline(range))) = shape.shape() else {
            return Ok(None);
        };
        Ok(i64::try_from(range.lower)
            .ok()
            .zip(i64::try_from(range.upper).ok())
            .map(|(lower, upper)| IntegerRange { lower, upper }))
    };
    let mut facts = RangeFacts::default();
    for field in &call.receiver().fields {
        if let Some(domain) = range(&field.view.type_id, &field.name)? {
            facts.fields.insert(field.name.to_string(), domain);
        }
    }
    for parameter in &call.frame().parameters {
        if let Some(domain) = range(&parameter.view.type_id, &parameter.name)? {
            facts.parameters.insert(parameter.name.to_string(), domain);
        }
        facts.nominal_union_abi |= job.package().node_kind(&parameter.view.type_id)
            == Some(CheckedNodeKind::CompositeType(CompositeTypeForm::Union));
    }
    let result = call.frame().result_view.as_ref();
    facts.nominal_union_abi |= result.is_some_and(|result| {
        job.package().node_kind(&result.type_id)
            == Some(CheckedNodeKind::CompositeType(CompositeTypeForm::Union))
    });
    Ok(facts)
}
