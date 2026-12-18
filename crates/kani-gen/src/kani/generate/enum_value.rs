//! Rust adapters for checked enum values in linked and pure user-rule generators.

pub use filament_codegen_core::core::typed_value::{
    EnumDomain, EnumDomainIdentity, EnumMemberValueIdentity, EnumValueView, EnumValueViewRefusal,
    EnumVariantMapping,
};
use filament_exact::ComparisonOperator;
use ix_trace_rs::implements;

/// Render the Rust-side ABI and native comparison operations of a checked enum domain.
pub trait EnumRustAdapter {
    /// Render a checked comparison between two ranks of this exact declaration.
    fn compare_ranks(
        &self,
        operator: ComparisonOperator,
        left: &str,
        right: &str,
    ) -> Result<String, EnumValueViewRefusal>;

    /// Render the explicit finite-rank-to-Rust constructor adapter for one symbolic input.
    fn rust_value_for_rank(
        &self,
        rust_type: &str,
        rank: &str,
    ) -> Result<String, EnumValueViewRefusal>;

    /// Render the explicit Rust-variant-to-finite-rank adapter for a linked result or field.
    fn rank_for_rust_value(
        &self,
        rust_type: &str,
        value: &str,
    ) -> Result<String, EnumValueViewRefusal>;

    /// Validate the exact linked Rust enum declaration selected for this value view.
    fn validate_rust_enum(&self, item: &syn::ItemEnum) -> Result<(), EnumValueViewRefusal>;
}

impl EnumRustAdapter for EnumDomain {
    /// Render a checked comparison between two ranks of this exact declaration.
    #[implements("FR-015-AC-189", "FR-049-AC-12")]
    fn compare_ranks(
        &self,
        operator: ComparisonOperator,
        left: &str,
        right: &str,
    ) -> Result<String, EnumValueViewRefusal> {
        let ordered = self.shape().is_ordered();
        if !ordered && operator.is_ordering() {
            return Err(EnumValueViewRefusal::UnorderedComparison);
        }
        let left = syn::parse_str::<syn::Expr>(left)
            .map_err(|_| EnumValueViewRefusal::InvalidAdapterExpression)?;
        let right = syn::parse_str::<syn::Expr>(right)
            .map_err(|_| EnumValueViewRefusal::InvalidAdapterExpression)?;
        let count = u32::try_from(self.rust_variants().len())
            .map_err(|_| EnumValueViewRefusal::MissingMember)?;
        let operator = quote::format_ident!("{operator:?}");
        Ok(quote::quote! {
            compare_admitted_enum_ranks(
                ::filament_exact::ComparisonOperator::#operator, #ordered, #count,
                #left, #right,
            )
        }
        .to_string())
    }

    /// Render the explicit finite-rank-to-Rust constructor adapter for one symbolic input.
    #[implements("FR-015-AC-189")]
    fn rust_value_for_rank(
        &self,
        rust_type: &str,
        rank: &str,
    ) -> Result<String, EnumValueViewRefusal> {
        let rust_type = syn::parse_str::<syn::TypePath>(rust_type)
            .map_err(|_| EnumValueViewRefusal::InvalidAdapterExpression)?;
        let rank = syn::parse_str::<syn::Expr>(rank)
            .map_err(|_| EnumValueViewRefusal::InvalidAdapterExpression)?;
        let arms = self
            .rust_variants()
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
    #[implements("FR-015-AC-189")]
    fn rank_for_rust_value(
        &self,
        rust_type: &str,
        value: &str,
    ) -> Result<String, EnumValueViewRefusal> {
        let rust_type = syn::parse_str::<syn::TypePath>(rust_type)
            .map_err(|_| EnumValueViewRefusal::InvalidAdapterExpression)?;
        let value = syn::parse_str::<syn::Expr>(value)
            .map_err(|_| EnumValueViewRefusal::InvalidAdapterExpression)?;
        let arms = self
            .rust_variants()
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
    #[implements("FR-015-AC-189")]
    fn validate_rust_enum(&self, item: &syn::ItemEnum) -> Result<(), EnumValueViewRefusal> {
        use filament_codegen_rule_function::RustEnumRefusal;
        use EnumValueViewRefusal as Refusal;
        filament_codegen_rule_function::validate_rust_enum(item, self.rust_variants()).map_err(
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
    quote::quote! {
        fn enum_rank_out_of_domain() -> ! {
            panic!("the enum rank must be within its admitted domain")
        }

        fn compare_admitted_enum_ranks(
            operator: ::filament_exact::ComparisonOperator,
            ordered: bool, count: u32, left: i64, right: i64,
        ) -> bool {
            let left = ::filament_exact::NativeEnum::from_index(
                0, ordered, u32::try_from(left).expect("the enum rank is nonnegative"), count,
            )
                .expect("the left enum rank belongs to the admitted declaration");
            let right = ::filament_exact::NativeEnum::from_index(
                0, ordered, u32::try_from(right).expect("the enum rank is nonnegative"), count,
            )
                .expect("the right enum rank belongs to the admitted declaration");
            if left.declaration() != right.declaration()
                || left.member_count() != right.member_count()
                || left.is_ordered() != right.is_ordered()
            {
                panic!("enum operands must have the same admitted declaration");
            }
            if operator.is_ordering() && !left.is_ordered() {
                panic!("ordering requires an admitted ordered enum");
            }
            let left = left.index();
            let right = right.index();
            match operator {
                ::filament_exact::ComparisonOperator::Equal => left == right,
                ::filament_exact::ComparisonOperator::NotEqual => left != right,
                ::filament_exact::ComparisonOperator::Less => left < right,
                ::filament_exact::ComparisonOperator::LessOrEqual => left <= right,
                ::filament_exact::ComparisonOperator::Greater => left > right,
                ::filament_exact::ComparisonOperator::GreaterOrEqual => left >= right,
            }
        }
    }
    .to_string()
}
