//! Caller-owned traversal and cancellation for Kani generation.

use super::outcome::{KaniObligationError, UnsupportedObligation};
use filament_codegen_core::core::ir::traversal;
use filament_contract_model::{
    CheckedModelOperationsBounded, CheckedNativeTraversalBudget, CheckedNodeId,
    CheckedOperationReadBoundedError, CheckedPackageV2, NativeJoinLocus, NativeJoinLocusSource,
};
use filament_exact::{Bounds, Stop, StorageBudget};

/// The existing allowance and cancellation handle shared by all items in a generation request.
pub struct GenerationContext {
    /// The caller's value limits and cancellation handle.
    bounds: Bounds,
    /// The caller's live storage allowance.
    storage: StorageBudget,
}

impl GenerationContext {
    /// Take ownership of the request's bounds and live storage owner.
    pub fn new(bounds: Bounds, storage: StorageBudget) -> Self {
        Self { bounds, storage }
    }

    /// Adapt the same ledger for the checked package's typed traversal APIs.
    pub fn traversal(&mut self) -> CheckedNativeTraversalBudget<'_> {
        CheckedNativeTraversalBudget::new(&self.bounds, &self.storage)
    }

    pub(super) fn bounds(&self) -> &Bounds {
        &self.bounds
    }

    pub(super) fn storage(&self) -> &StorageBudget {
        &self.storage
    }

    /// Poll the caller's cancellation handle at a generation boundary.
    pub(super) fn poll_cancellation(
        &mut self,
        _index: usize,
        _form: &'static str,
    ) -> Result<(), Stop> {
        traversal::poll(&self.traversal())
    }

    pub(super) fn index_entry(
        &mut self,
        index: usize,
        form: &'static str,
        owned_bytes: u128,
    ) -> Result<(), Stop> {
        self.poll_cancellation(index, form)?;
        traversal::admit_bytes(&self.traversal(), owned_bytes)
    }

    pub(super) fn locus(index: usize, form: &'static str) -> NativeJoinLocus {
        NativeJoinLocus {
            source: NativeJoinLocusSource::PreparationOutput(index),
            form,
        }
    }

    /// Read the pinned SDK's complete operation census under the request's
    /// bounds and storage budget. The SDK publishes no partial census.
    pub(super) fn model_operations<'p>(
        &mut self,
        _index: usize,
        package: &'p CheckedPackageV2,
        object: &CheckedNodeId,
    ) -> Result<CheckedModelOperationsBounded<'p>, CheckedOperationReadBoundedError> {
        package.model_operations_bounded(object, &self.bounds, &self.storage)
    }

    pub(super) fn render<T>(
        &mut self,
        index: usize,
        form: &'static str,
        generate: impl FnOnce() -> Result<T, UnsupportedObligation>,
    ) -> Result<Result<T, UnsupportedObligation>, KaniObligationError> {
        self.poll_cancellation(index, form)
            .map_err(KaniObligationError::Stopped)?;
        let outcome = generate();
        self.poll_cancellation(index, form)
            .map_err(KaniObligationError::Stopped)?;
        Ok(outcome)
    }
}

#[cfg(test)]
pub(in crate::kani::generate) fn test_context(
    cancel: filament_exact::Cancel,
    storage_bytes: u64,
) -> GenerationContext {
    GenerationContext::new(
        Bounds::new(crate::kani::abi::SCALAR_HARNESS_LIMITS, cancel),
        StorageBudget::new(filament_exact::StorageClass::Workspace, storage_bytes),
    )
}
