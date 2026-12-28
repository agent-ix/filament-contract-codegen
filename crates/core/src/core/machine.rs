// SPDX-License-Identifier: AGPL-3.0-or-later
//! Source expressions shared by Codegen's native lowering and its Exact agreement proofs.

/// Render one machine expression only for an operation with an Exact agreement row.
pub fn expression(op: &str, a: &str, b: &str) -> Option<String> {
    let symbol = match op {
        "integer.add" => "+",
        "integer.sub" => "-",
        "integer.mul" => return Some(format!("(({a} as i128) * ({b} as i128))")),
        "integer.negate" => return Some(format!("(-{a})")),
        "numeric.convert" | "numeric.narrow" => return Some(format!("({a})")),
        "integer.lt" => "<",
        "integer.le" => "<=",
        "integer.gt" => ">",
        "integer.ge" => ">=",
        "integer.eq" | "boolean.eq" | "decimal.eq" => "==",
        "integer.ne" | "boolean.ne" | "decimal.ne" => "!=",
        "boolean.and" => "&&",
        "boolean.or" => "||",
        "boolean.not" => return Some(format!("(!{a})")),
        "boolean.implies" => return Some(format!("(!{a} || {b})")),
        _ => return None,
    };
    Some(format!("({a} {symbol} {b})"))
}

/// Render the inclusive target membership check used by native narrowing and its proof.
pub fn inclusive_membership(value: &str, minimum: &str, maximum: &str) -> String {
    format!("(({value}) >= ({minimum}) && ({value}) <= ({maximum}))")
}

/// Compose the completed equality of a prefix with one proved field equality.
pub fn composite_equality_step(prefix_equal: &str, field_equal: &str) -> String {
    format!("({prefix_equal} && {field_equal})")
}

/// Render the dormant conjunction for a declaration's ordered, already-proved
/// field comparisons. Admission and field extraction belong to the caller.
pub fn composite_equality_fields(fields: &[String]) -> String {
    fields.iter().fold("true".to_owned(), |prefix, field| {
        composite_equality_step(&prefix, field)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composite_fields_preserve_order_and_do_not_drop_the_last_field() {
        assert_eq!(
            composite_equality_fields(&["field_0".into(), "field_1".into(), "field_2".into()]),
            "(((true && field_0) && field_1) && field_2)"
        );
        assert_eq!(composite_equality_fields(&[]), "true");
        assert_eq!(
            expression("numeric.convert", "source", ""),
            Some("(source)".into())
        );
        assert_eq!(
            expression("numeric.narrow", "source", ""),
            Some("(source)".into())
        );
        assert_eq!(
            inclusive_membership("value", "minimum", "maximum"),
            "((value) >= (minimum) && (value) <= (maximum))"
        );
    }
}
