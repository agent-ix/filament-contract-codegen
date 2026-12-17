// SPDX-License-Identifier: AGPL-3.0-or-later
//! Expressions shared by Codegen and the independent agreement obligations.

pub fn expression(op: &str, a: &str, b: &str) -> Option<String> {
    let symbol = match op {
        "decimal.add" => return Some(format!("(i128::from({a}) + i128::from({b}))")),
        "decimal.sub" => return Some(format!("(i128::from({a}) - i128::from({b}))")),
        "decimal.negate" => return Some(format!("(-i128::from({a}))")),
        "decimal.compare" => {
            return Some(format!("i128::from({a}).cmp(&i128::from({b}))"));
        }
        "integer.add" => "+",
        "integer.sub" => "-",
        "integer.mul" => return Some(format!("i128::from((({a}) as i64) * (({b}) as i64))")),
        "integer.negate" => return Some(format!("(-{a})")),
        "numeric.convert" | "numeric.narrow" => return Some(format!("({a})")),
        "integer.lt" => "<",
        "integer.le" => "<=",
        "integer.gt" => ">",
        "integer.ge" => ">=",
        "integer.eq" | "boolean.eq" => "==",
        "integer.ne" | "boolean.ne" => "!=",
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
