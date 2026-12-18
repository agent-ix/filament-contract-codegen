//! Resolve modeled enum slots against their linked Rust declarations.

use ix_trace_rs::implements;
use syn::{Item, Type};

use super::{plain_type_path, source, ResolveCode, ResolveError};

pub(super) fn resolve(
    library: &source::LibrarySource,
    modules: &[String],
    ty: &Type,
    expected: &[String],
    slot: &str,
) -> Result<String, ResolveError> {
    let invalid = || source::error(ResolveCode::InvalidEnumAbi, slot);
    let path = plain_type_path(ty).ok_or_else(invalid)?;
    if path.leading_colon.is_some()
        || path
            .segments
            .iter()
            .any(|segment| !segment.arguments.is_empty())
    {
        return Err(invalid());
    }
    let mut parts = path
        .segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .peekable();
    let mut qualified = modules.to_vec();
    match parts.peek().map(String::as_str) {
        Some("crate") => {
            qualified.clear();
            parts.next();
        }
        Some("self") => {
            parts.next();
        }
        Some("super") => {
            while parts.next_if(|segment| segment == "super").is_some() {
                qualified.pop().ok_or_else(invalid)?;
            }
        }
        _ => {}
    }
    let mut relative = parts.collect::<Vec<_>>();
    let name = relative.pop().ok_or_else(invalid)?;
    qualified.extend(relative);
    let selected = library.select(&qualified, false)?;
    let mut candidates = selected.items.iter().filter_map(|item| match item {
        Item::Enum(item) if item.ident == name => Some(item),
        _ => None,
    });
    let item = candidates.next().ok_or_else(invalid)?;
    if candidates.next().is_some() {
        return Err(invalid());
    }
    validate(item, expected).map_err(|reason| {
        source::error(ResolveCode::InvalidEnumAbi, format!("{slot}: {reason:?}"))
    })?;
    qualified.push(name);
    Ok(qualified.join("::"))
}

/// Why a linked Rust enum cannot carry the selected finite model domain.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RustEnumRefusal {
    /// The enum is inaccessible to the generated proof or uses generic parameters.
    NotPublicNongeneric,
    /// An attribute could change the declaration or the set of variants.
    ConditionalDeclaration,
    /// An enum-level attribute has not been admitted for linked proofs.
    UnsupportedAttribute,
    /// A variant carries fields.
    VariantHasPayload,
    /// The linked variants differ from the declared member map.
    VariantSetMismatch,
}

/// Verify that the linked Rust declaration is exactly the mapped unit-variant set.
#[implements("FR-015-AC-189")]
pub fn validate(item: &syn::ItemEnum, expected: &[String]) -> Result<(), RustEnumRefusal> {
    use RustEnumRefusal as Refusal;
    if !matches!(item.vis, syn::Visibility::Public(_))
        || !item.generics.params.is_empty()
        || item.generics.where_clause.is_some()
    {
        return Err(Refusal::NotPublicNongeneric);
    }
    for attribute in &item.attrs {
        let path = attribute.path();
        if path.is_ident("cfg") || path.is_ident("cfg_attr") {
            return Err(Refusal::ConditionalDeclaration);
        }
        if !(path.is_ident("derive") || path.is_ident("doc") || path.is_ident("repr")) {
            return Err(Refusal::UnsupportedAttribute);
        }
    }
    let mut actual = Vec::with_capacity(item.variants.len());
    for variant in &item.variants {
        if variant
            .attrs
            .iter()
            .any(|attribute| !attribute.path().is_ident("doc"))
        {
            return Err(Refusal::ConditionalDeclaration);
        }
        if !matches!(variant.fields, syn::Fields::Unit) {
            return Err(Refusal::VariantHasPayload);
        }
        actual.push(variant.ident.to_string());
    }
    actual.sort_unstable();
    let mut expected = expected.iter().collect::<Vec<_>>();
    expected.sort_unstable();
    if actual.iter().ne(expected.into_iter()) {
        return Err(Refusal::VariantSetMismatch);
    }
    Ok(())
}
