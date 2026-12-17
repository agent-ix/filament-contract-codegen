//! Shared enum value mapping for linked user-rule generators (FR-015-AC-181).

use filament_contract_model::{CheckedNodeId, CheckedPackageV2, CheckedTerm};
use filament_exact::{ComparisonOperator, EnumMember, EnumShape, VariantId};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};

/// The explicit FSL mapping from one admitted member identity to a public Rust unit variant.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EnumVariantMapping {
    /// The exact declaration member, including its owner identity.
    pub member: VariantId,
    /// The linked Rust enum variant selected by the typed FSL value view.
    pub rust_variant: String,
}

/// The FSL supplied member-to-Rust-variant map before it is joined to an owner declaration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EnumValueView {
    /// The checked enum declaration selected by the value view.
    pub declaration: CheckedNodeId,
    /// Whether the FSL enum declaration is ordered.
    pub ordered: bool,
    /// Exact admitted member identities in the selected declaration's order.
    pub members: Vec<VariantId>,
    /// Explicit member mappings. Their wire order is not declaration order.
    pub mappings: Vec<EnumVariantMapping>,
}

/// An enum mapping joined to one owner-admitted declaration in FSL declaration order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EnumDomain {
    declaration: CheckedNodeId,
    shape: EnumShape,
    members: Vec<EnumMember>,
    rust_variants: Vec<String>,
}

/// The exact enum authority retained by a generated rule harness and replay record.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnumDomainIdentity {
    /// The selected checked declaration.
    pub declaration: CheckedNodeId,
    /// Whether the declaration is ordered.
    pub ordered: bool,
    /// Exact FSL member key and Rust variant pairs in FSL declaration order.
    pub member_map: Vec<EnumMemberValueIdentity>,
}

/// One exact member mapping retained at its FSL declaration rank.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnumMemberValueIdentity {
    /// Exact member name within the retained declaration identity.
    pub member_key: String,
    /// Public Rust unit variant selected by the admitted value view.
    pub rust_variant: String,
}

/// Why a typed enum value view cannot be used for a selected rule slot.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EnumValueViewRefusal {
    /// An adapter's Rust type or value expression is not valid Rust syntax.
    InvalidAdapterExpression,
    /// A mapped constructor is not a Rust identifier.
    InvalidRustVariantName,
    /// The value view selects a different checked declaration.
    DeclarationMismatch,
    /// The ordered flag differs from the owner declaration.
    OrderingMismatch,
    /// An ordering comparison selected an unordered enum declaration.
    UnorderedComparison,
    /// A member is duplicated in the exported value view.
    DuplicateMember,
    /// A Rust variant is duplicated in the exported value view.
    DuplicateRustVariant,
    /// The view omits an owner-admitted member.
    MissingMember,
    /// The view includes a member not admitted by the selected declaration.
    ForeignMember,
    /// The view names no Rust variant.
    EmptyRustVariant,
    /// A Rust variant has payload fields, which the FSL enum value view does not describe.
    RustVariantHasPayload,
    /// The Rust enum can vary by conditional compilation.
    ConditionalRustEnum,
    /// The linked Rust enum is not public and nongeneric.
    RustEnumNotPublicNongeneric,
    /// The linked Rust enum's variants are not the exact mapped set.
    RustVariantSetMismatch,
    /// The Rust enum has an unsupported attribute that can change its exported shape.
    UnsupportedRustEnumAttribute,
}

impl EnumValueView {
    /// Join the typed value view to the exact checked package's enum declaration and retain its
    /// declaration order. The owner is reconstructed from the admitted package itself; callers
    /// cannot supply or mint an `OwnerEnum` as evidence.
    #[implements("FR-015-AC-181")]
    pub fn admit(&self, package: &CheckedPackageV2) -> Result<EnumDomain, EnumValueViewRefusal> {
        let selected_key = package
            .structural_key(&self.declaration)
            .and_then(|key| fsl_package::wire_id::structural_key(key).ok())
            .ok_or(EnumValueViewRefusal::DeclarationMismatch)?;
        if self
            .members
            .iter()
            .any(|member| member.owner() != &selected_key)
        {
            return Err(EnumValueViewRefusal::ForeignMember);
        }
        if let Some(CheckedTerm::NominalBody(body)) = package.term(&self.declaration) {
            let (ordered, cases) = body
                .enum_details()
                .ok_or(EnumValueViewRefusal::DeclarationMismatch)?;
            if self.ordered != ordered
                || !cases
                    .iter()
                    .map(|case| case.as_ref())
                    .eq(self.members.iter().map(VariantId::case))
            {
                return Err(EnumValueViewRefusal::OrderingMismatch);
            }
            return self.admit_members();
        }
        let selected_body = package
            .model_variant_body(&self.declaration)
            .ok_or(EnumValueViewRefusal::DeclarationMismatch)?;
        let cases = selected_body.cases();
        if cases.len() != self.members.len() {
            return Err(EnumValueViewRefusal::MissingMember);
        }
        for case in cases {
            if case.arity() != 0 {
                return Err(EnumValueViewRefusal::DeclarationMismatch);
            }
            if self.members.get(case.position()).map(VariantId::case) != Some(case.name()) {
                return Err(EnumValueViewRefusal::OrderingMismatch);
            }
        }
        self.admit_members()
    }

    pub(super) fn admission_work(&self) -> u128 {
        self.declaration.path.len() as u128
            + (self.members.len() as u128) * (self.members.len() as u128)
            + (self.mappings.len() as u128) * (self.mappings.len() as u128)
            + self
                .mappings
                .iter()
                .map(|mapping| mapping.rust_variant.len() as u128)
                .sum::<u128>()
    }

    fn admit_members(&self) -> Result<EnumDomain, EnumValueViewRefusal> {
        let mut seen_members = Vec::<&VariantId>::new();
        let mut seen_variants = Vec::<&str>::new();
        for mapping in &self.mappings {
            if mapping.rust_variant.is_empty() {
                return Err(EnumValueViewRefusal::EmptyRustVariant);
            }
            if seen_members.contains(&&mapping.member) {
                return Err(EnumValueViewRefusal::DuplicateMember);
            }
            if seen_variants.contains(&mapping.rust_variant.as_str()) {
                return Err(EnumValueViewRefusal::DuplicateRustVariant);
            }
            seen_members.push(&mapping.member);
            seen_variants.push(&mapping.rust_variant);
        }

        let mut members = Vec::with_capacity(self.members.len());
        let mut rust_variants = Vec::with_capacity(self.members.len());
        let mut variants = Vec::with_capacity(self.members.len());
        for (rank, variant) in self.members.iter().enumerate() {
            if self.members[..rank].contains(&variant) {
                return Err(EnumValueViewRefusal::DuplicateMember);
            }
            let Some(mapping) = self
                .mappings
                .iter()
                .find(|mapping| mapping.member == *variant)
            else {
                return Err(EnumValueViewRefusal::MissingMember);
            };
            let rank = u32::try_from(rank).map_err(|_| EnumValueViewRefusal::MissingMember)?;
            variants.push(variant.clone());
            members.push(EnumMember::new(variant.clone(), rank));
            rust_variants.push(mapping.rust_variant.clone());
        }
        if self.members.is_empty() || self.mappings.len() != self.members.len() {
            return Err(EnumValueViewRefusal::ForeignMember);
        }
        Ok(EnumDomain {
            declaration: self.declaration.clone(),
            shape: EnumShape::new(self.ordered, variants),
            members,
            rust_variants,
        })
    }
}

impl EnumDomain {
    /// Build the replay identity from the exact selected declaration and map.
    #[implements("FR-015-AC-181")]
    pub fn identity(&self) -> EnumDomainIdentity {
        EnumDomainIdentity {
            declaration: self.declaration.clone(),
            ordered: self.shape.is_ordered(),
            member_map: self
                .members
                .iter()
                .zip(&self.rust_variants)
                .map(|(member, rust_variant)| EnumMemberValueIdentity {
                    member_key: member.variant().case().to_owned(),
                    rust_variant: rust_variant.clone(),
                })
                .collect(),
        }
    }

    /// The selected declaration node.
    pub fn declaration(&self) -> &CheckedNodeId {
        &self.declaration
    }

    /// The owner-admitted enum shape, including its authoritative order.
    pub fn shape(&self) -> &EnumShape {
        &self.shape
    }

    /// The inclusive finite domain of a symbolic rank draw.
    pub fn rank_bounds(&self) -> (i64, i64) {
        (0, self.members.len() as i64 - 1)
    }

    /// Exact Rust variant names in the admitted map.
    pub fn rust_variants(&self) -> &[String] {
        &self.rust_variants
    }

    /// Render a checked comparison between two ranks of this exact declaration.
    #[implements("FR-015-AC-181")]
    pub fn compare_ranks(
        &self,
        operator: ComparisonOperator,
        left: &str,
        right: &str,
    ) -> Result<String, EnumValueViewRefusal> {
        let ordered = self.shape.is_ordered();
        if !ordered && operator.is_ordering() {
            return Err(EnumValueViewRefusal::UnorderedComparison);
        }
        let left = syn::parse_str::<syn::Expr>(left)
            .map_err(|_| EnumValueViewRefusal::InvalidAdapterExpression)?;
        let right = syn::parse_str::<syn::Expr>(right)
            .map_err(|_| EnumValueViewRefusal::InvalidAdapterExpression)?;
        let count =
            u32::try_from(self.members.len()).map_err(|_| EnumValueViewRefusal::MissingMember)?;
        let operator = quote::format_ident!("{operator:?}");
        Ok(quote::quote! {
            compare_admitted_enum_ranks(
                ::filament_exact::ComparisonOperator::#operator, #ordered, #count,
                (#left) as u32, (#right) as u32,
            )
        }
        .to_string())
    }

    /// The exact member identity and corresponding Rust variant at each rank.
    pub fn ranked_variants(&self) -> impl ExactSizeIterator<Item = (&EnumMember, &str)> {
        self.members
            .iter()
            .zip(&self.rust_variants)
            .map(|(member, variant)| (member, variant.as_str()))
    }

    /// The Rust variant selected for an owner member's rank.
    pub fn variant_for_rank(&self, rank: usize) -> Option<&str> {
        self.rust_variants.get(rank).map(String::as_str)
    }

    /// The rank of an exact owner member identity.
    pub fn rank_of(&self, member: &VariantId) -> Option<usize> {
        self.members
            .iter()
            .position(|candidate| candidate.variant() == member)
    }

    /// Render the explicit finite-rank-to-Rust constructor adapter for one symbolic input.
    #[implements("FR-015-AC-181")]
    pub fn rust_value_for_rank(
        &self,
        rust_type: &str,
        rank: &str,
    ) -> Result<String, EnumValueViewRefusal> {
        let rust_type = syn::parse_str::<syn::TypePath>(rust_type)
            .map_err(|_| EnumValueViewRefusal::InvalidAdapterExpression)?;
        let rank = syn::parse_str::<syn::Expr>(rank)
            .map_err(|_| EnumValueViewRefusal::InvalidAdapterExpression)?;
        let arms = self
            .rust_variants
            .iter()
            .enumerate()
            .map(|(rank, variant)| {
                let rank = syn::Index::from(rank);
                let variant = syn::parse_str::<syn::Ident>(variant)
                    .map_err(|_| EnumValueViewRefusal::InvalidRustVariantName)?;
                Ok(quote::quote! { #rank => #rust_type::#variant })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(quote::quote! {
            match #rank {
                #(#arms,)*
                _ => enum_rank_out_of_domain(),
            }
        }
        .to_string())
    }

    /// Render the explicit Rust-variant-to-finite-rank adapter for a linked result or field.
    #[implements("FR-015-AC-181")]
    pub fn rank_for_rust_value(
        &self,
        rust_type: &str,
        value: &str,
    ) -> Result<String, EnumValueViewRefusal> {
        let rust_type = syn::parse_str::<syn::TypePath>(rust_type)
            .map_err(|_| EnumValueViewRefusal::InvalidAdapterExpression)?;
        let value = syn::parse_str::<syn::Expr>(value)
            .map_err(|_| EnumValueViewRefusal::InvalidAdapterExpression)?;
        let arms = self
            .rust_variants
            .iter()
            .enumerate()
            .map(|(rank, variant)| {
                let rank = syn::Index::from(rank);
                let variant = syn::parse_str::<syn::Ident>(variant)
                    .map_err(|_| EnumValueViewRefusal::InvalidRustVariantName)?;
                Ok(quote::quote! { #rust_type::#variant => #rank })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(quote::quote! {
            match #value {
                #(#arms,)*
            }
        }
        .to_string())
    }

    /// Validate the exact linked Rust enum declaration selected for this value view.
    #[implements("FR-015-AC-181")]
    pub fn validate_rust_enum(&self, item: &syn::ItemEnum) -> Result<(), EnumValueViewRefusal> {
        use filament_codegen_rule_function::RustEnumRefusal;
        use EnumValueViewRefusal as Refusal;
        filament_codegen_rule_function::validate_rust_enum(item, &self.rust_variants).map_err(
            |reason| match reason {
                RustEnumRefusal::NotPublicNongeneric => Refusal::RustEnumNotPublicNongeneric,
                RustEnumRefusal::ConditionalDeclaration => Refusal::ConditionalRustEnum,
                RustEnumRefusal::UnsupportedAttribute => Refusal::UnsupportedRustEnumAttribute,
                RustEnumRefusal::VariantHasPayload => Refusal::RustVariantHasPayload,
                RustEnumRefusal::VariantSetMismatch => Refusal::RustVariantSetMismatch,
            },
        )
    }
}

pub(super) fn enum_comparison_helper() -> String {
    use crate::kani::abi::{scalar_limit_fields, SCALAR_HARNESS_LIMITS};

    let limits = scalar_limit_fields(&SCALAR_HARNESS_LIMITS).map(|(name, limit)| {
        let field = quote::format_ident!("{name}");
        quote::quote! { #field: #limit }
    });
    quote::quote! {
        fn enum_rank_out_of_domain() -> ! {
            panic!("the enum rank must be within its admitted domain")
        }

        fn compare_admitted_enum_ranks(
            operator: ::filament_exact::ComparisonOperator,
            ordered: bool, count: u32, left: u32, right: u32,
        ) -> bool {
            use ::filament_exact as enum_exact;
            let left = enum_exact::NativeEnum::from_index(0, ordered, left, count)
                .expect("the left enum rank belongs to the admitted declaration");
            let right = enum_exact::NativeEnum::from_index(0, ordered, right, count)
                .expect("the right enum rank belongs to the admitted declaration");
            let mut meter = enum_exact::Meter::new(enum_exact::ScalarLimits { #(#limits,)* });
            let outcome = enum_exact::compare_native_enum(operator, &left, &right, &mut meter);
            let comparison = match &outcome {
                Ok(enum_exact::Outcome::Completed(value)) => *value,
                _ => panic!("the admitted enum comparison did not complete"),
            };
            core::mem::forget(outcome);
            core::mem::forget(meter);
            comparison
        }
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::oracle::equality::admitted::OwnerEnum;
    use filament_contract_model::CheckedNodePathSegment;
    use filament_exact::PathSegment;
    use ix_trace_rs::trace;

    fn owner() -> OwnerEnum {
        let package = "enum-values";
        let declaration = CheckedNodeId {
            package: package.to_owned().into(),
            path: vec![
                CheckedNodePathSegment::Name("model".into()),
                CheckedNodePathSegment::Name("Color".into()),
            ],
            ordinal: 1,
        };
        let node = filament_exact::NodeKey::new(
            package,
            vec![
                PathSegment::Text("model".to_owned()),
                PathSegment::Text("Color".to_owned()),
            ],
            1,
        )
        .unwrap();
        let variants = ["Amber", "Blue", "Cyan"]
            .into_iter()
            .map(|name| VariantId::new(node.clone(), name).unwrap())
            .collect::<Vec<_>>();
        let members = variants
            .iter()
            .enumerate()
            .map(|(rank, variant)| EnumMember::new(variant.clone(), rank as u32))
            .collect();
        OwnerEnum {
            node: declaration,
            shape: EnumShape::new(true, variants),
            members,
            qualified: vec!["model".to_owned(), "Color".to_owned()],
            cases: vec!["Amber".to_owned(), "Blue".to_owned(), "Cyan".to_owned()],
        }
    }

    fn mapping(owner: &OwnerEnum, member: &str, rust_variant: &str) -> EnumVariantMapping {
        let exact = owner
            .members
            .iter()
            .find(|candidate| candidate.variant().case() == member)
            .unwrap();
        EnumVariantMapping {
            member: exact.variant().clone(),
            rust_variant: rust_variant.to_owned(),
        }
    }

    fn view(owner: &OwnerEnum, mappings: Vec<EnumVariantMapping>) -> EnumValueView {
        EnumValueView {
            declaration: owner.node.clone(),
            ordered: true,
            members: owner
                .members
                .iter()
                .map(|member| member.variant().clone())
                .collect(),
            mappings,
        }
    }

    #[trace("FR-015-AC-181")]
    #[test]
    fn explicit_map_order_is_joined_by_identity_then_reordered_to_fsl_rank() {
        let owner = owner();
        // FSL declaration order, exported map order and Rust source order are deliberately
        // different: Amber -> Warm, Blue -> Deep, Cyan -> Pale.
        let domain = view(
            &owner,
            vec![
                mapping(&owner, "Cyan", "Pale"),
                mapping(&owner, "Amber", "Warm"),
                mapping(&owner, "Blue", "Deep"),
            ],
        )
        .admit_members()
        .unwrap();
        assert_eq!(domain.variant_for_rank(0), Some("Warm"));
        assert_eq!(domain.variant_for_rank(1), Some("Deep"));
        assert_eq!(domain.variant_for_rank(2), Some("Pale"));
        assert_eq!(
            domain
                .ranked_variants()
                .map(|(member, variant)| (member.variant().case(), variant))
                .collect::<Vec<_>>(),
            [("Amber", "Warm"), ("Blue", "Deep"), ("Cyan", "Pale")]
        );
    }

    #[trace("FR-015-AC-181")]
    #[test]
    fn distinct_typed_views_produce_distinct_rank_mappings() {
        let owner = owner();
        let valid = view(
            &owner,
            vec![
                mapping(&owner, "Amber", "Warm"),
                mapping(&owner, "Blue", "Deep"),
                mapping(&owner, "Cyan", "Pale"),
            ],
        );
        let valid_domain = valid.admit_members().unwrap();
        let swapped = view(
            &owner,
            vec![
                mapping(&owner, "Amber", "Deep"),
                mapping(&owner, "Blue", "Warm"),
                mapping(&owner, "Cyan", "Pale"),
            ],
        );
        let swapped_domain = swapped.admit_members().unwrap();
        assert_ne!(valid_domain.identity(), swapped_domain.identity());
        let serialized = serde_json::to_value(valid_domain.identity()).unwrap();
        assert_eq!(serialized["memberMap"][0]["memberKey"], "Amber");
        assert_eq!(serialized["memberMap"][0]["rustVariant"], "Warm");
        assert_eq!(valid_domain.rank_of(&owner.members[0].variant()), Some(0));
        assert_eq!(swapped_domain.variant_for_rank(0), Some("Deep"));
        let constructor = valid_domain
            .rust_value_for_rank("subject::Color", "color_rank")
            .unwrap();
        let observer = valid_domain
            .rank_for_rust_value("subject::Color", "subject::Color::Warm")
            .unwrap();
        assert!(
            constructor.contains("0 => subject :: Color :: Warm"),
            "{constructor}"
        );
        assert!(
            observer.contains("subject :: Color :: Warm => 0"),
            "{observer}"
        );
        let valid_rank = valid_domain
            .rank_for_rust_value("subject::Color", "subject::Color::Warm")
            .unwrap();
        let swapped_rank = swapped_domain
            .rank_for_rust_value("subject::Color", "subject::Color::Warm")
            .unwrap();
        assert!(valid_rank.contains("=> 0"), "{valid_rank}");
        assert!(swapped_rank.contains("=> 1"), "{swapped_rank}");
        assert_ne!(valid_domain.identity(), swapped_domain.identity());
    }

    #[trace("FR-015-AC-181")]
    #[test]
    fn the_linked_rust_enum_is_checked_as_an_exact_public_unit_variant_set() {
        let owner = owner();
        let domain = view(
            &owner,
            vec![
                mapping(&owner, "Cyan", "Pale"),
                mapping(&owner, "Amber", "Warm"),
                mapping(&owner, "Blue", "Deep"),
            ],
        )
        .admit_members()
        .unwrap();
        let valid = syn::parse_file("pub enum RustColor { Pale, Warm, Deep }").unwrap();
        let syn::Item::Enum(valid) = &valid.items[0] else {
            panic!("fixture is an enum")
        };
        assert_eq!(domain.validate_rust_enum(valid), Ok(()));

        for source in [
            "pub enum RustColor { Pale, Warm }",
            "pub enum RustColor { Pale, Warm, Deep, Extra }",
            "pub enum RustColor { Pale, Warm(u8), Deep }",
            "pub enum RustColor { #[cfg(any())] Pale, Warm, Deep }",
        ] {
            let file = syn::parse_file(source).unwrap();
            let syn::Item::Enum(candidate) = &file.items[0] else {
                panic!("fixture is an enum")
            };
            assert_ne!(domain.validate_rust_enum(candidate), Ok(()), "{source}");
        }
    }

    #[trace("FR-015-AC-181")]
    #[test]
    fn mapping_must_be_a_total_bijection() {
        let owner = owner();
        let mut duplicate_member = view(
            &owner,
            vec![
                mapping(&owner, "Amber", "Warm"),
                mapping(&owner, "Amber", "Deep"),
                mapping(&owner, "Cyan", "Pale"),
            ],
        );
        assert_eq!(
            duplicate_member.admit_members(),
            Err(EnumValueViewRefusal::DuplicateMember)
        );
        duplicate_member.mappings[1] = mapping(&owner, "Blue", "Warm");
        assert_eq!(
            duplicate_member.admit_members(),
            Err(EnumValueViewRefusal::DuplicateRustVariant)
        );
    }
}
