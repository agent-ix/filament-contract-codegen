//! Caller-owned traversal and cancellation for Kani generation.

use filament_contract_model::{
    CheckedNativeTraversalBudget, CheckedTraversalBudget, CheckedTraversalBudgetError,
    CheckedTraversalCharge, NativeJoinBudget, NativeJoinLocus, NativeJoinLocusSource,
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
        self.traversal().charge(CheckedTraversalCharge::Work {
            units: 1,
            locus: Self::locus(index, form),
        })
    }

    pub(super) fn locus(index: usize, form: &'static str) -> NativeJoinLocus {
        NativeJoinLocus {
            source: NativeJoinLocusSource::PreparationOutput(index),
            form,
        }
    }
}
