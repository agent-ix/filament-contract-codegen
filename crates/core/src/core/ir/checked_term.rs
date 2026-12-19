// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Shared typed walkers over admitted checked terms.

use filament_contract_model::{ApplicationOperator, CheckedNodeId, CheckedTerm, LiteralKind};
use filament_exact::{Bounds, Cancel, Integer, StorageBudget, StorageClass, ValueLimits};

/// The node named by a checked reference term.
pub fn reference(term: &CheckedTerm) -> Option<&CheckedNodeId> {
    match term {
        CheckedTerm::Reference { target } => Some(target),
        _ => None,
    }
}

/// Arguments of an application with the selected checked operator and identity.
pub fn application<'a>(
    body: &'a CheckedTerm,
    operator: ApplicationOperator,
    identity: &str,
) -> Option<&'a [CheckedTerm]> {
    match body {
        CheckedTerm::Application {
            operator: actual,
            operation,
            arguments,
            ..
        } if *actual == operator && operation.identity()? == identity => Some(arguments),
        _ => None,
    }
}

/// The members of an admitted aggregate, without interpreting its wire representation.
pub fn aggregate_members<'a>(
    term: impl Into<Option<&'a CheckedTerm>>,
) -> Option<&'a [CheckedTerm]> {
    match term.into()? {
        CheckedTerm::Aggregate { members, .. } => Some(members),
        _ => None,
    }
}

/// Select the complete, unique set of named bound members in the requested order.
pub fn bound_members<'a, const N: usize>(
    members: &'a [CheckedTerm],
    names: [&str; N],
) -> Option<[&'a CheckedTerm; N]> {
    if members.len() != N {
        return None;
    }
    let mut found = [None; N];
    for member in members {
        let CheckedTerm::Binding { name, value, .. } = member else {
            return None;
        };
        let slot = &mut found[names
            .iter()
            .position(|expected| *expected == name.as_ref())?];
        if slot.replace(value.as_ref()).is_some() {
            return None;
        }
    }
    found
        .into_iter()
        .collect::<Option<Vec<_>>>()?
        .try_into()
        .ok()
}

/// The unchanged string payload of a literal of the selected closed kind.
pub fn literal(term: &CheckedTerm, kind: LiteralKind) -> Option<&str> {
    match term {
        CheckedTerm::Literal {
            value_kind, value, ..
        } if *value_kind == kind => value.as_str(),
        _ => None,
    }
}

/// Limits for reading admitted literal spellings at generation time. The generator has no
/// caller-supplied execution context; a spelling beyond these limits is unreadable.
const READER_LIMITS: ValueLimits = ValueLimits {
    integer_bits: 1 << 20,
    decimal_digits: 1 << 20,
    scale_expansion: 1 << 20,
    text_input_bytes: 1 << 20,
    text_scalars: 1 << 20,
    normalized_scalars: 1 << 20,
    unit_edges: 1 << 10,
    value_occurrences: 1 << 20,
};
const READER_STORAGE_BYTES: u64 = 256 * 1024 * 1024;

/// The generation-time reader bounds and storage owner, for callers that hold them across a
/// whole item rather than one read.
pub fn reader_context() -> (Bounds, StorageBudget) {
    (
        Bounds::new(READER_LIMITS, Cancel::new()),
        StorageBudget::new(StorageClass::Workspace, READER_STORAGE_BYTES),
    )
}

/// Run `read` under the generation-time reader bounds. No cancellation is observable here.
pub fn with_reader_bounds<R>(read: impl FnOnce(&Bounds, &StorageBudget) -> R) -> R {
    let bounds = Bounds::new(READER_LIMITS, Cancel::new());
    let storage = StorageBudget::new(StorageClass::Workspace, READER_STORAGE_BYTES);
    read(&bounds, &storage)
}

/// The same canonical arbitrary-precision integer accepted by the scalar bound reader.
pub fn literal_integer(term: &CheckedTerm) -> Option<Integer> {
    let spelling = literal(term, LiteralKind::Integer)?;
    with_reader_bounds(|bounds, storage| Integer::parse_canonical(spelling, bounds, storage).ok())
}

/// The canonical spelling of an integer under the reader bounds.
pub fn integer_spelling(value: &Integer) -> Option<String> {
    with_reader_bounds(|bounds, storage| {
        value
            .to_decimal_text(bounds, storage)
            .ok()
            .map(|text| text.as_str().to_owned())
    })
}

/// A canonical integer literal whose value fits the cardinality counter.
pub fn literal_count(term: &CheckedTerm) -> Option<u64> {
    let spelling = literal(term, LiteralKind::Integer)?;
    let value: u64 = spelling.parse().ok()?;
    (value.to_string() == spelling).then_some(value)
}

/// Display adapter for an integer's canonical spelling, rendered under the reader bounds.
/// Every integer reaching generation was admitted under the same bounds, so rendering
/// does not stop; a stop surfaces as a formatting error rather than a wrong spelling.
pub struct Spelled<'a>(pub &'a Integer);

impl std::fmt::Display for Spelled<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = integer_spelling(self.0).ok_or(std::fmt::Error)?;
        formatter.write_str(&text)
    }
}

/// Display adapter for a kernel node key's canonical spelling, rendered under the reader
/// bounds; a stop surfaces as a formatting error.
pub struct KeySpelled<'a>(pub &'a filament_exact::NodeKey);

impl std::fmt::Display for KeySpelled<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = with_reader_bounds(|bounds, storage| {
            self.0
                .to_identity_text(bounds, storage)
                .ok()
                .map(|text| text.as_str().to_owned())
        })
        .ok_or(std::fmt::Error)?;
        formatter.write_str(&text)
    }
}
