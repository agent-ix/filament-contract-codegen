//! Shared source spelling for native signed integer literals.

/// Renders an `i128` literal while keeping the minimum value parseable.
pub(crate) fn i128_literal(value: i128) -> String {
    if value == i128::MIN {
        "i128::MIN".to_owned()
    } else {
        format!("{value}_i128")
    }
}
