//! The explicit caller allowance used by Kani generation fixtures.

macro_rules! generation_context {
    () => {
        &mut filament_contract_codegen::kani::generate::context::GenerationContext::new(
            &mut filament_contract_model::NativeJoinBudget::new(16_000_000, 1_000_000),
            &filament_exact::Cancel::new(),
        )
    };
}

pub(crate) use generation_context;
