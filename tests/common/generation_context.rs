//! The caller-owned value and storage bounds used by Kani generation fixtures.

macro_rules! generation_context {
    () => {
        &mut filament_contract_codegen::kani::generate::context::GenerationContext::new(
            filament_exact::Bounds::new(
                filament_contract_codegen::kani::abi::SCALAR_HARNESS_LIMITS,
                filament_exact::Cancel::new(),
            ),
            filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, 1_000_000),
        )
    };
}

pub(crate) use generation_context;
