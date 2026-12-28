// SPDX-License-Identifier: AGPL-3.0-or-later

//! Match checked model member names to the linked Rust declaration.

use std::collections::{BTreeMap, BTreeSet};

use fsl_semantics::check::ValueView;
use ix_trace_rs::implements;

use crate::{ResolvedAggregate, ResolvedField, ResolvedUnion};

/// A checked value view does not describe the linked Rust declaration.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[error("the checked member {member} has no matching finite Rust value layout")]
pub struct ValueLayoutError {
    /// Model member, or the enclosing value when its coverage differs.
    pub member: String,
}

/// A nominal Rust variant and its primitive payload types.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VariantLayout<'a> {
    /// The variant's Rust identifier in the linked enum declaration.
    pub rust_name: &'a str,
    /// The Rust types of the variant's positional payload.
    pub payload: &'a [String],
}

/// Map model record fields to the complete finite Rust aggregate declaration.
/// An absent or memberless view uses the checked legacy identity mapping.
#[implements("FSpec-FR-450-AC-13", "FSpec-FR-451-AC-1")]
pub fn record_layout<'a>(
    aggregate: &'a ResolvedAggregate,
    view: Option<&'a ValueView>,
) -> Result<BTreeMap<&'a str, &'a ResolvedField>, ValueLayoutError> {
    let rust: BTreeMap<_, _> = aggregate
        .fields
        .iter()
        .map(|field| (field.rust_name.as_str(), field))
        .collect();
    if rust.len() != aggregate.fields.len() {
        return Err(mismatch("record"));
    }
    let Some(view) = view.filter(|view| !view.members.is_empty()) else {
        return Ok(rust);
    };
    if view.members.len() != rust.len() {
        return Err(mismatch("record"));
    }
    let mut mapped = BTreeMap::new();
    let mut used = BTreeSet::new();
    for (name, member) in &view.members {
        let spelling = member.rust_name.as_str();
        let field = rust.get(spelling).ok_or_else(|| mismatch(name))?;
        if !member.view.members.is_empty() || !used.insert(spelling) {
            return Err(mismatch(name));
        }
        mapped.insert(name.as_str(), *field);
    }
    Ok(mapped)
}

/// Map each model union tag to its complete finite Rust enum declaration.
/// Explicit outcome paths have already been joined to the linked enum.
#[implements("FSpec-FR-450-AC-14", "FSpec-FR-451-AC-13")]
pub fn union_layout<'a>(
    union: &'a ResolvedUnion,
    view: Option<&'a ValueView>,
) -> Result<BTreeMap<&'a str, VariantLayout<'a>>, ValueLayoutError> {
    if union.variants.is_empty() {
        return Err(mismatch("union"));
    }
    let mut mapped = BTreeMap::new();
    let mut used = BTreeSet::new();
    if let Some(outcomes) = &union.outcomes {
        for (tag, name) in outcomes {
            add_variant(union, view, &mut mapped, &mut used, tag, name)?;
        }
    } else if let Some(view) = view.filter(|view| !view.members.is_empty()) {
        for (tag, member) in &view.members {
            add_variant(
                union,
                Some(view),
                &mut mapped,
                &mut used,
                tag,
                member.rust_name.as_str(),
            )?;
        }
    } else {
        for name in union.variants.keys() {
            add_variant(union, None, &mut mapped, &mut used, name, name)?;
        }
    }
    if mapped.len() != union.variants.len()
        || view.is_some_and(|view| !view.members.is_empty() && view.members.len() != mapped.len())
    {
        return Err(mismatch("union"));
    }
    Ok(mapped)
}

fn add_variant<'a>(
    union: &'a ResolvedUnion,
    view: Option<&ValueView>,
    mapped: &mut BTreeMap<&'a str, VariantLayout<'a>>,
    used: &mut BTreeSet<&'a str>,
    tag: &'a str,
    name: &'a str,
) -> Result<(), ValueLayoutError> {
    let payload = union.variants.get(name).ok_or_else(|| mismatch(tag))?;
    if !used.insert(name) {
        return Err(mismatch(tag));
    }
    if let Some(view) = view.filter(|view| !view.members.is_empty()) {
        let member = view.members.get(tag).ok_or_else(|| mismatch(tag))?;
        if member.rust_name.as_str() != name
            && !(union.outcomes.is_some() && member.rust_name.as_str() == tag)
        {
            return Err(mismatch(tag));
        }
        // The admitted ABI is a unit or primitive tuple variant. An explicit
        // payload view must use its declaration-order positional layout.
        let parts = &member.view.members;
        let exact_payload = if parts.is_empty() {
            // The admitted selected-model carrier uses the enclosing type for
            // a case with no payload. Data cases reference their payload.
            let nullary = member.view.type_node == view.type_node;
            payload.len() == usize::from(!nullary)
        } else {
            parts.len() == payload.len()
                && (0..payload.len()).all(|index| {
                    let position = index.to_string();
                    parts.get(&position).is_some_and(|part| {
                        part.rust_name.as_str() == position && part.view.members.is_empty()
                    })
                })
        };
        if !exact_payload {
            return Err(mismatch(tag));
        }
    }
    mapped.insert(
        tag,
        VariantLayout {
            rust_name: name,
            payload,
        },
    );
    Ok(())
}

fn mismatch(member: impl Into<String>) -> ValueLayoutError {
    ValueLayoutError {
        member: member.into(),
    }
}
