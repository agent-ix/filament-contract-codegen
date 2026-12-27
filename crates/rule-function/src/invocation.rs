// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_codegen_core::core::shape::{
    AdmittedShape, IntegerDomain, Refusal as ShapeRefusal, Scalar, Shape,
};
use filament_codegen_user_source::UserSourceSnapshot;
use filament_contract_model::{CheckedNodeId, CheckedNodeKind, CompositeTypeForm};
use filament_exact::{Bounds, StorageBudget};
use fsl_package::{BarePackage, OperationBinding, ProofJob, ProofMember, ProofSelectionRefusal};

use super::{
    resolve_layout, source, IntegerRange, LibrarySource, RangeFacts, ResolveCode, ResolveError,
    ResolvedPreservationFunction, RustBindingLayout,
};

/// The implementation activity the selected checked proof requires.
#[derive(Debug)]
pub enum Invocation<'a> {
    /// Evaluate the original checked Value or Definedness rule using inputs.
    InputsOnly,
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
}

impl<'a> PreparedMember<'a> {
    /// Prepare the original member once, using the same positional and source
    /// authority for generation, either backend, and a later concrete replay.
    pub fn prepare(
        job: ProofJob<'a>,
        position: usize,
        source: Option<&'a UserSourceSnapshot>,
        bounds: &Bounds,
        storage: &StorageBudget,
    ) -> Result<Self, ResolveError> {
        let member = job
            .member(position)
            .ok_or_else(|| source::error(ResolveCode::WrongSelection, "checked proof member"))?;
        let invocation = match member {
            ProofMember::Inputs => Invocation::InputsOnly,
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
        Ok(Self {
            job,
            position,
            invocation,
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

    /// Borrow the original FSL proof for this member.
    pub fn job(&self) -> &ProofJob<'a> {
        &self.job
    }

    /// Borrow the selected call or inputs-only activity.
    pub fn invocation(&self) -> &Invocation<'a> {
        &self.invocation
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
        let shape =
            AdmittedShape::derive_intrinsic(&domain, bounds, storage).map_err(
                |error| match error {
                    ShapeRefusal::Stopped(stop) => ResolveError {
                        code: ResolveCode::Stopped,
                        element: name.to_owned(),
                        stop: Some(stop),
                    },
                    _ => source::error(ResolveCode::InvalidDomain, name),
                },
            )?;
        let range = match shape.shape() {
            Shape::Scalar(Scalar::Integer(IntegerDomain::Inline(range))) => range,
            Shape::Scalar(Scalar::Integer(IntegerDomain::Exact { .. })) => {
                return Err(source::error(ResolveCode::InvalidDomain, name));
            }
            _ => return Ok(None),
        };
        let endpoint = |value| {
            i64::try_from(value).map_err(|_| source::error(ResolveCode::InvalidDomain, name))
        };
        Ok(Some(IntegerRange {
            lower: endpoint(range.lower)?,
            upper: endpoint(range.upper)?,
        }))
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
