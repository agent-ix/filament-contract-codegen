//! Oracle generation and evidence subsystem.
#![forbid(unsafe_code)]

#[cfg(test)]
extern crate self as filament_contract_codegen;

pub mod evidence;
pub mod oracle;

#[cfg(test)]
#[path = "../../../tests/checked_package_support/evidence.rs"]
pub(crate) mod checked_package_evidence;

pub use filament_codegen_core::core;

#[cfg(test)]
pub use filament_codegen_core::core::test_support;

#[cfg(test)]
pub use crate::core::contract_package::{
    routed_contract_lowering_profile, ContractDriverResultSelection, ContractRequestPosition,
};

#[cfg(test)]
pub use crate::oracle::equality::{
    CompositeEqualityItem, EqualityOperandDescriptor, EqualityOperatorKind,
};

#[cfg(test)]
pub use crate::oracle::function::{
    owner_path::{
        apply_checked_function, checked_composite_declarations, checked_function_declarations,
        select_checked_callable, selected_nested_call_site, CheckedFunctionError,
        CheckedFunctionResources, CheckedFunctionSource,
    },
    ExactFunctionBody, ExactFunctionDeclaration, ExactFunctionItem, FunctionParameter,
};
