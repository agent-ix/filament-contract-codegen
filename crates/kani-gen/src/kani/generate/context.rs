//! Caller-owned traversal and cancellation for Kani generation.

use super::outcome::{KaniObligationError, UnsupportedObligation};
use filament_codegen_core::core::ir::traversal;
use filament_contract_model::{
    CheckedModelOperationsBounded, CheckedNativeTraversalBudget, CheckedNodeId,
    CheckedOperationReadBoundedError, CheckedPackageV2, NativeJoinBudget, NativeJoinLocus,
    NativeJoinLocusSource,
};
use filament_exact::{Bounds, Cancel, Stop};

/// The existing allowance and cancellation handle shared by all items in a generation request.
pub struct GenerationContext<'a> {
    /// Native joins and checked-package traversals debit this same ledger.
    pub budget: &'a mut NativeJoinBudget,
    /// Cancellation of the original generation request.
    pub cancel: &'a Cancel,
    bounds: Bounds,
}

impl<'a> GenerationContext<'a> {
    /// Borrow the caller's existing ledger and cancellation handle.
    pub fn new(budget: &'a mut NativeJoinBudget, cancel: &'a Cancel) -> Self {
        let bounds = Bounds::new(*budget.bounds().limits(), cancel.clone());
        Self {
            budget,
            cancel,
            bounds,
        }
    }

    /// Adapt the same ledger for the checked package's typed traversal APIs.
    pub fn traversal(&mut self) -> CheckedNativeTraversalBudget<'_> {
        CheckedNativeTraversalBudget::new(&self.bounds, self.budget.storage())
    }

    pub(super) fn bounds(&self) -> &Bounds {
        &self.bounds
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

    /// Admit the result of the pinned SDK's synchronous operation census.
    ///
    /// Its work allowance is the caller's remaining work. The SDK reports the
    /// total attempted work and exposes no partial census, so the ledger admits
    /// the read as one charge. Cancellation is checked at both SDK boundaries.
    pub(super) fn model_operations<'p>(
        &mut self,
        _index: usize,
        package: &'p CheckedPackageV2,
        object: &CheckedNodeId,
    ) -> Result<CheckedModelOperationsBounded<'p>, CheckedOperationReadBoundedError> {
        package.model_operations_bounded(object, &self.bounds, self.budget.storage())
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
