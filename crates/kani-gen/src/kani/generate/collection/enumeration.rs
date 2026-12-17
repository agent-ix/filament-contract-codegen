//! Direct enum slots beside the existing collection operation ABI.

use std::collections::BTreeMap;

use filament_codegen_rule_function::EnumAbiFacts;
use filament_contract_model::CheckedNodeId;

use crate::kani::generate::{
    enum_value::EnumDomain,
    typed_value::{AdmittedTypedValue, AdmittedTypedValueKind, TypedValueSlot},
};

#[derive(Clone, Debug, Default)]
pub(in crate::kani::generate) struct CollectionEnumSlots {
    fields: BTreeMap<(CheckedNodeId, String), Box<EnumDomain>>,
    parameters: BTreeMap<String, Box<EnumDomain>>,
    result: Option<Box<EnumDomain>>,
}

impl CollectionEnumSlots {
    pub(super) fn selected(values: &[AdmittedTypedValue]) -> Self {
        let mut slots = Self::default();
        for value in values {
            let AdmittedTypedValueKind::Enum(domain) = value.kind() else {
                continue;
            };
            match value.slot() {
                TypedValueSlot::Field { declaration, name } => {
                    slots
                        .fields
                        .insert((declaration.clone(), name.clone()), domain.clone());
                }
                TypedValueSlot::Parameter { name, .. } => {
                    slots.parameters.insert(name.clone(), domain.clone());
                }
                TypedValueSlot::Result { .. } => slots.result = Some(domain.clone()),
                TypedValueSlot::InvariantField { .. } => {}
            }
        }
        slots
    }

    pub(in crate::kani::generate) fn field(
        &self,
        declaration: &CheckedNodeId,
        name: &str,
    ) -> Option<&EnumDomain> {
        self.fields
            .get(&(declaration.clone(), name.to_owned()))
            .map(Box::as_ref)
    }

    pub(in crate::kani::generate) fn parameter(&self, name: &str) -> Option<&EnumDomain> {
        self.parameters.get(name).map(Box::as_ref)
    }

    pub(in crate::kani::generate) fn result(&self) -> Option<&EnumDomain> {
        self.result.as_deref()
    }

    pub(super) fn declaration(&self, declaration: &CheckedNodeId) -> Option<&EnumDomain> {
        self.fields
            .values()
            .chain(self.parameters.values())
            .chain(self.result.iter())
            .map(Box::as_ref)
            .find(|domain| domain.declaration() == declaration)
    }

    pub(in crate::kani::generate) fn is_empty(&self) -> bool {
        self.fields.is_empty() && self.parameters.is_empty() && self.result.is_none()
    }

    pub(super) fn abi_facts(&self) -> EnumAbiFacts {
        EnumAbiFacts {
            fields: self
                .fields
                .iter()
                .map(|((_, name), domain)| (name.clone(), domain.rust_variants().to_vec()))
                .collect(),
            parameters: self
                .parameters
                .iter()
                .map(|(name, domain)| (name.clone(), domain.rust_variants().to_vec()))
                .collect(),
            result: self.result().map(|domain| domain.rust_variants().to_vec()),
        }
    }
}
