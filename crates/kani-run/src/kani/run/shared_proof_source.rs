// SPDX-License-Identifier: AGPL-3.0-or-later
//! Bind the selected FSL operation to Rust in the original captured source tree.

use std::{path::Path, sync::Arc};

use filament_codegen_core::core::{
    canonical::{content_digest, preimage_value, DigestError},
    proof_material::{
        original_operation, Invocation, MemberOrigin, Occurrence, ProofRefusal, Resolved, RuleKind,
    },
    requirement::RequirementOccurrence,
};
use filament_codegen_kani_gen::kani::generate::rule_function::{
    RangeFacts, ResolveError, ResolvedFunction, RuleFunctionLink,
};
use filament_codegen_user_source::{SnapshotError, UserSourceSnapshot};
use filament_contract_model::CheckedAbstractionFrame;
use filament_exact::{Bounds, StorageBudget};

/// Original material selection used to capture and resolve the Rust body before preparation.
pub(crate) struct SharedCallInput<'a> {
    pub origin: MemberOrigin<'a>,
    pub kind: RuleKind,
    pub original: Occurrence<'a>,
    pub link: RuleFunctionLink<'a>,
    pub manifest_path: &'a Path,
    pub ranges: &'a RangeFacts,
    pub bounds: &'a Bounds,
    pub storage: &'a StorageBudget,
}

/// Why the original checked operation could not borrow its Rust body.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SharedCallError<'a> {
    #[error("the checked proof source refused its operation: {0:?}")]
    CheckedSource(ProofRefusal<'a>),
    #[error("the original checked operation has no linked Rust frame")]
    MissingFrame,
    #[error("the resolver's Rust function or arguments disagree with the checked abstraction")]
    Binding,
    #[error("the Cargo manifest is outside the crate named by the checked Rust link")]
    ForeignCrate,
    #[error("the checked crate path could not be resolved: {0}")]
    SourcePath(#[from] std::io::Error),
    #[error("the original Rust snapshot was refused: {0}")]
    Snapshot(#[from] SnapshotError),
    #[error("the original Rust binding was refused: {0:?}")]
    Resolution(ResolveError),
    #[error("the checked abstraction identity could not be recorded: {0:?}")]
    Identity(DigestError),
}

/// The exact checked frame and the one captured Rust implementation.
pub(crate) struct SharedRustCall<'a> {
    frame: &'a CheckedAbstractionFrame,
    snapshot: Arc<UserSourceSnapshot>,
    resolved: ResolvedFunction,
    module_depth: usize,
    adapter: [u8; 32],
}

impl<'a> SharedRustCall<'a> {
    pub(crate) fn resolve(input: SharedCallInput<'a>) -> Result<Self, SharedCallError<'a>> {
        let operation = original_operation(
            input.origin,
            input.kind,
            input.original,
            input.bounds,
            input.storage,
        )
        .map_err(SharedCallError::CheckedSource)?
        .ok_or(SharedCallError::MissingFrame)?;
        let frame = operation.binding().ok_or(SharedCallError::MissingFrame)?;
        let manifest = input.manifest_path.canonicalize()?;
        let original_crate = input.link.user_crate.canonicalize()?;
        if manifest.parent() != Some(original_crate.as_path()) {
            return Err(SharedCallError::ForeignCrate);
        }
        let snapshot = Arc::new(UserSourceSnapshot::capture(&manifest)?);
        let link = RuleFunctionLink {
            bound: input.link.bound,
            user_crate: snapshot.directory(),
        };
        let selected = RequirementOccurrence {
            node_id: input.original.node().clone(),
            role: input.original.site().role.clone(),
            ordinal: input.original.site().ordinal,
        };
        let resolved = link
            .resolve_for_occurrence(
                input.original.package(),
                &selected,
                input.ranges,
                input.bounds,
                input.storage,
            )
            .map_err(SharedCallError::Resolution)?;
        snapshot.verify()?;
        let module_depth = resolved
            .receiver
            .len()
            .checked_sub(1)
            .ok_or(SharedCallError::Binding)?;
        let expected_function = match frame.function.split_first() {
            Some((prefix, tail)) if prefix.as_ref() == "crate" => tail,
            _ => &frame.function,
        };
        if operation.operation() != resolved.model_operation
            || !expected_function
                .iter()
                .map(Box::as_ref)
                .eq(resolved.function.iter().map(String::as_str))
            || frame.parameters.len() != resolved.parameters.len()
            || !frame.parameters.iter().all(|parameter| {
                resolved.parameters.iter().any(|resolved| {
                    parameter.name.as_ref() == resolved.model_name
                        && parameter.parameter_ident.as_ref() == resolved.rust_name
                })
            })
        {
            return Err(SharedCallError::Binding);
        }
        let adapter = content_digest(&preimage_value(frame).map_err(SharedCallError::Identity)?)
            .map_err(SharedCallError::Identity)?;
        Ok(Self {
            frame,
            snapshot,
            resolved,
            module_depth,
            adapter,
        })
    }

    pub(crate) fn invocation(&self) -> Invocation<'_, UserSourceSnapshot, ResolvedFunction> {
        Invocation::Call(
            &self.snapshot,
            Resolved::project(
                &self.resolved.function,
                &self.resolved.receiver[..self.module_depth],
                &[],
                &self.resolved,
                self.frame,
                self.adapter,
                *self.snapshot.digest().as_bytes(),
            ),
        )
    }

    pub(crate) fn snapshot(&self) -> &Arc<UserSourceSnapshot> {
        &self.snapshot
    }
}
