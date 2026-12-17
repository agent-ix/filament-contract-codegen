// SPDX-License-Identifier: AGPL-3.0-or-later
//! Symbolic draws and schema admission for recursively bounded collection fields.

use super::{bounds_type, CollectionKindIdentity, CollectionObjectFieldIdentity, SymbolicBounds};
use std::fmt::Write;

pub(super) const ADMISSION: &str = r#"
fn admit_nested(ty: &filament_exact::ValueType, value: &filament_exact::Value) -> Result<(), filament_exact::ConstructionCause> {
    if let filament_exact::ValueType::Collection(ty) = ty {
        if matches!(filament_exact::inspect_typed_poststate(ty, value, &mut meter(), Some(&mut admit_nested)), Ok(filament_exact::Outcome::Completed(_))) {
            return Ok(());
        }
    } else if ty.admits(value) {
        return Ok(());
    }
    Err(filament_exact::ConstructionCause::TypeMismatch)
}
"#;

fn collection_type(bounds: &SymbolicBounds, kinds: &[CollectionKindIdentity]) -> Option<String> {
    let SymbolicBounds::Sequence {
        minimum_length,
        maximum_length,
        element,
    } = bounds
    else {
        return None;
    };
    let (kind, child_kinds) = kinds.split_first()?;
    let kind = match kind {
        CollectionKindIdentity::Sequence => "Sequence",
        CollectionKindIdentity::OrderedSet => "OrderedSet",
        CollectionKindIdentity::Set => "Set",
        CollectionKindIdentity::Bag => "Bag",
    };
    let element = if child_kinds.is_empty() {
        bounds_type(element)?
    } else {
        format!(
            "filament_exact::ValueType::collection({})",
            collection_type(element, child_kinds)?
        )
    };
    Some(format!("filament_exact::CollectionType::new(filament_exact::CollectionKind::{kind}, {element}, Some(filament_exact::CardinalityBound::new({minimum_length}, {maximum_length}).expect(\"checked cardinality\")))"))
}

fn kinds(field: &CollectionObjectFieldIdentity) -> Vec<CollectionKindIdentity> {
    field
        .collection_kind
        .into_iter()
        .chain(field.nested_kinds.iter().copied())
        .collect()
}

pub(super) fn schema(source: &mut String, field: &CollectionObjectFieldIdentity) -> Option<()> {
    let ty = collection_type(&field.bounds, &kinds(field))?;
    writeln!(
        source,
        "fn type_{}() -> filament_exact::CollectionType {{ {ty} }}",
        field.slot
    )
    .ok()?;
    writeln!(source, "fn admit_{}(ty: &filament_exact::ValueType, value: &filament_exact::Value) -> Result<(), filament_exact::ConstructionCause> {{ admit_nested(ty, value) }}", field.slot).ok()
}

pub(super) fn draw(source: &mut String, field: &CollectionObjectFieldIdentity) -> Option<()> {
    draw_active(source, &field.slot, &field.bounds, &kinds(field), "true")?;
    writeln!(
        source,
        "let {} = {}.expect(\"active root collection\");",
        field.slot, field.slot
    )
    .ok()
}

fn draw_active(
    source: &mut String,
    name: &str,
    bounds: &SymbolicBounds,
    kinds: &[CollectionKindIdentity],
    active: &str,
) -> Option<()> {
    let (minimum, maximum, element) = match bounds {
        SymbolicBounds::Sequence {
            minimum_length,
            maximum_length,
            element,
        } => (*minimum_length, *maximum_length, element),
        SymbolicBounds::Boolean => {
            writeln!(source, "let {name}: bool = kani::any();\nlet {name} = ({active}).then(|| filament_exact::Value::Boolean({name}));").ok()?;
            return Some(());
        }
        SymbolicBounds::Integer { minimum, maximum } => {
            let minimum = super::i64_literal(*minimum);
            let maximum = super::i64_literal(*maximum);
            writeln!(source, "let {name}: i64 = kani::any();\nkani::assume(!({active}) || ({name} >= {minimum} && {name} <= {maximum}));\nlet {name} = ({active}).then(|| filament_exact::Value::Integer(filament_exact::Integer::from({name})));").ok()?;
            return Some(());
        }
    };
    let (kind, child_kinds) = kinds.split_first()?;
    writeln!(source, "let {name}_len: i64 = kani::any();\nkani::assume(!({active}) || ({name}_len >= {minimum} && {name}_len <= {maximum}));\nlet mut {name}_values = Vec::new();").ok()?;
    for index in 0..maximum {
        let child = format!("{name}_{index}");
        let child_active = format!("({active}) && {name}_len > {index}");
        draw_active(source, &child, element, child_kinds, &child_active)?;
        writeln!(source, "if let Some(value) = {child} {{").ok()?;
        if kind.is_unique() {
            writeln!(
                source,
                "kani::assume(!{name}_values.iter().any(|held| structural_equal(held, &value)));"
            )
            .ok()?;
        }
        writeln!(source, "{name}_values.push(value);\n}}").ok()?;
    }
    let ty = collection_type(bounds, kinds)?;
    writeln!(source, "let {name} = ({active}).then(|| match filament_exact::build_typed_prestate(&{ty}, {name}_values, &mut meter(), Some(&mut admit_nested)) {{ Ok(filament_exact::Outcome::Completed(value)) => value, _ => panic!(\"the complete admitted prestate must construct\") }});").ok()
}
