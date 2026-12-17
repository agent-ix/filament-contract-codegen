//! Caller-owned traversal and cancellation for Kani generation.

use super::outcome::{KaniObligationError, UnsupportedObligation};
use filament_contract_model::{
    CheckedModelOperations, CheckedNativeTraversalBudget, CheckedNodeId, CheckedOperationReadError,
    CheckedPackageV2, CheckedTraversalBudget, CheckedTraversalBudgetError, CheckedTraversalCharge,
    CheckedTraversalFootprint, NativeJoinBudget, NativeJoinLocus, NativeJoinLocusSource,
};
use filament_exact::Cancel;

/// The existing allowance and cancellation handle shared by all items in a generation request.
pub struct GenerationContext<'a> {
    /// Native joins and checked-package traversals debit this same ledger.
    pub budget: &'a mut NativeJoinBudget,
    /// Cancellation of the original generation request.
    pub cancel: &'a Cancel,
}

impl<'a> GenerationContext<'a> {
    /// Borrow the caller's existing ledger and cancellation handle.
    pub fn new(budget: &'a mut NativeJoinBudget, cancel: &'a Cancel) -> Self {
        Self { budget, cancel }
    }

    /// Adapt the same ledger for the checked package's typed traversal APIs.
    pub fn traversal(&mut self) -> CheckedNativeTraversalBudget<'_> {
        CheckedNativeTraversalBudget::new(self.budget, self.cancel)
    }

    pub(crate) fn charge(
        &mut self,
        index: usize,
        form: &'static str,
    ) -> Result<(), CheckedTraversalBudgetError> {
        self.work(index, form, 1)
    }

    pub(super) fn work(
        &mut self,
        index: usize,
        form: &'static str,
        units: u128,
    ) -> Result<(), CheckedTraversalBudgetError> {
        self.traversal().charge(CheckedTraversalCharge::Work {
            units,
            locus: Self::locus(index, form),
        })
    }

    pub(super) fn index_entry(
        &mut self,
        index: usize,
        form: &'static str,
        footprint: CheckedTraversalFootprint,
    ) -> Result<(), CheckedTraversalBudgetError> {
        self.charge(index, form)?;
        self.traversal().charge(CheckedTraversalCharge::Storage {
            footprint,
            locus: Self::locus(index, form),
        })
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
        index: usize,
        package: &'p CheckedPackageV2,
        object: &CheckedNodeId,
    ) -> Result<
        Result<CheckedModelOperations<'p>, CheckedOperationReadError>,
        CheckedTraversalBudgetError,
    > {
        let form = "read Kani clause model operations";
        self.work(index, form, 0)?;
        let remaining = self.budget.work_limit() - self.budget.consumed().work;
        let census = package.model_operations(object, remaining);
        let work = census
            .as_ref()
            .map_or_else(|refusal| refusal.work, CheckedModelOperations::work);
        self.work(index, form, work.into())?;
        Ok(census)
    }

    pub(super) fn render<T>(
        &mut self,
        index: usize,
        form: &'static str,
        generate: impl FnOnce() -> Result<T, UnsupportedObligation>,
    ) -> Result<Result<T, UnsupportedObligation>, KaniObligationError> {
        self.charge(index, form)
            .map_err(KaniObligationError::Stopped)?;
        let outcome = generate();
        self.work(index, form, 0)
            .map_err(KaniObligationError::Stopped)?;
        Ok(outcome)
    }
}
