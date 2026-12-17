// SPDX-License-Identifier: AGPL-3.0-or-later
//! Emission of whole exact-value model states and typed collection operation calls.

use super::super::{
    enum_value::{enum_comparison_helper, EnumRustAdapter},
    outcome::UnsupportedObligation,
    spec::{CollectionOperationSpec, CollectionRustType, HarnessSpec},
};
use crate::{
    core::artifact::{Artifact, MAX_GENERATED_SOURCE_BYTES},
    kani::{
        abi::i64_literal,
        identity::{
            CollectionElementIdentity, CollectionKindIdentity, CollectionObjectFieldIdentity,
            CollectionOperationConditionIdentity, CollectionPredicateIdentity, SymbolicBounds,
        },
    },
};
use std::fmt::Write;

fn primitive_type(domain: &CollectionElementIdentity) -> &'static str {
    match domain {
        CollectionElementIdentity::Boolean => "bool",
        CollectionElementIdentity::Integer { .. } => "i64",
    }
}

fn bounds_type(bounds: &SymbolicBounds) -> Option<String> {
    match bounds {
        SymbolicBounds::Boolean => Some("filament_exact::ValueType::Boolean".into()),
        SymbolicBounds::Integer { minimum, maximum } => Some(format!("filament_exact::ValueType::Int(filament_exact::IntegerInterval::new(filament_exact::Integer::from({}), filament_exact::Integer::from({})).expect(\"checked interval\"))", i64_literal(*minimum), i64_literal(*maximum))),
        SymbolicBounds::Sequence { .. } => None,
    }
}

fn domain_check(value: &str, bounds: &SymbolicBounds) -> Option<String> {
    match bounds {
        SymbolicBounds::Boolean => Some(format!("matches!({value}, filament_exact::Value::Boolean(_))")),
        SymbolicBounds::Integer { minimum, maximum } => Some(format!("matches!({value}, filament_exact::Value::Integer(value) if value >= &filament_exact::Integer::from({}) && value <= &filament_exact::Integer::from({}))", i64_literal(*minimum), i64_literal(*maximum))),
        SymbolicBounds::Sequence { .. } => None,
    }
}

fn scalar_bounds(domain: &CollectionElementIdentity) -> SymbolicBounds {
    match domain {
        CollectionElementIdentity::Boolean => SymbolicBounds::Boolean,
        CollectionElementIdentity::Integer { minimum, maximum } => SymbolicBounds::Integer {
            minimum: *minimum,
            maximum: *maximum,
        },
    }
}

fn draw_scalar(source: &mut String, name: &str, domain: &SymbolicBounds) -> Option<String> {
    match domain {
        SymbolicBounds::Boolean => {
            writeln!(source, "let {name}: bool = kani::any();").ok()?;
            Some(format!("filament_exact::Value::Boolean({name})"))
        }
        SymbolicBounds::Integer { minimum, maximum } => {
            writeln!(
                source,
                "let {name}: i64 = kani::any();\nkani::assume({name} >= {} && {name} <= {});",
                i64_literal(*minimum),
                i64_literal(*maximum)
            )
            .ok()?;
            Some(format!(
                "filament_exact::Value::Integer(filament_exact::Integer::from({name}))"
            ))
        }
        SymbolicBounds::Sequence { .. } => None,
    }
}

fn collection_schema(source: &mut String, field: &CollectionObjectFieldIdentity) -> Option<()> {
    let SymbolicBounds::Sequence {
        minimum_length,
        maximum_length,
        element,
    } = &field.bounds
    else {
        return Some(());
    };
    let ty = bounds_type(element)?;
    let check = domain_check("value", element)?;
    let kind = match field.collection_kind? {
        CollectionKindIdentity::Sequence => "Sequence",
        CollectionKindIdentity::OrderedSet => "OrderedSet",
        CollectionKindIdentity::Set => "Set",
        CollectionKindIdentity::Bag => "Bag",
    };
    writeln!(source, "fn type_{}() -> filament_exact::CollectionType {{ filament_exact::CollectionType::new(filament_exact::CollectionKind::{kind}, {ty}, Some(filament_exact::CardinalityBound::new({minimum_length}, {maximum_length}).expect(\"checked cardinality\"))) }}", field.slot).ok()?;
    writeln!(source, "fn admit_{}(ty: &filament_exact::ValueType, value: &filament_exact::Value) -> Result<(), filament_exact::ConstructionCause> {{\nif ty == &{ty} && {check} {{ Ok(()) }} else {{ Err(filament_exact::ConstructionCause::TypeMismatch) }}\n}}", field.slot).ok()?;
    Some(())
}

fn inline_ordered_integer_draw(
    source: &mut String,
    name: &str,
    maximum_length: i64,
    minimum: i64,
    maximum: i64,
    kind: CollectionKindIdentity,
) -> Option<bool> {
    let budget = MAX_GENERATED_SOURCE_BYTES.saturating_sub(source.len());
    let minimum = i64_literal(minimum);
    let maximum = i64_literal(maximum);
    let mut rendered = String::new();
    for index in 0..maximum_length {
        let item = format!("{name}_items[{index}]");
        writeln!(
            rendered,
            "kani::assume({name}_len <= {index} || ({item} >= {minimum} && {item} <= {maximum}));"
        )
        .ok()?;
        if kind == CollectionKindIdentity::OrderedSet {
            for prior in 0..index {
                writeln!(
                    rendered,
                    "kani::assume({name}_len <= {index} || {item} != {name}_items[{prior}]);"
                )
                .ok()?;
            }
        }
        if rendered.len() > budget {
            return Some(false);
        }
    }
    writeln!(
        rendered,
        "let {name}_occurrences = match {name}_len {{\n0 => Vec::new(),"
    )
    .ok()?;
    for length in 1..=maximum_length {
        write!(rendered, "{length} => vec![").ok()?;
        for index in 0..length {
            write!(rendered, "filament_exact::Value::Integer(filament_exact::Integer::from({name}_items[{index}])),").ok()?;
        }
        writeln!(rendered, "],").ok()?;
        if rendered.len() > budget {
            return Some(false);
        }
    }
    writeln!(rendered, "_ => unreachable!(\"the symbolic input length was admitted\"),\n}};\nlet {name} = filament_exact::from_admitted(type_{name}(), {name}_occurrences);").ok()?;
    if rendered.len() > budget {
        return Some(false);
    }
    source.push_str(&rendered);
    Some(true)
}

fn draw_field(
    source: &mut String,
    field: &CollectionObjectFieldIdentity,
    expression_route: bool,
) -> Option<()> {
    let name = &field.slot;
    match &field.bounds {
        SymbolicBounds::Sequence {
            minimum_length,
            maximum_length,
            element,
        } => {
            let (ty, conversion, assumption) = match element.as_ref() {
                SymbolicBounds::Boolean => (
                    "bool",
                    "filament_exact::Value::Boolean(item)".to_owned(),
                    String::new(),
                ),
                SymbolicBounds::Integer { minimum, maximum } => (
                    "i64",
                    "filament_exact::Value::Integer(filament_exact::Integer::from(item))"
                        .to_owned(),
                    format!(
                        "kani::assume(item >= {} && item <= {});",
                        i64_literal(*minimum),
                        i64_literal(*maximum)
                    ),
                ),
                SymbolicBounds::Sequence { .. } => return None,
            };
            writeln!(source, "let {name}_len: i64 = kani::any();\nkani::assume({name}_len >= {minimum_length} && {name}_len <= {maximum_length});\nlet {name}_items: [{ty}; {maximum_length}] = kani::any();").ok()?;
            let kind = field.collection_kind?;
            if let (
                true,
                CollectionKindIdentity::Sequence | CollectionKindIdentity::OrderedSet,
                SymbolicBounds::Integer { minimum, maximum },
            ) = (expression_route, kind, element.as_ref())
            {
                if inline_ordered_integer_draw(
                    source,
                    name,
                    *maximum_length,
                    *minimum,
                    *maximum,
                    kind,
                )? {
                    return Some(());
                }
            }
            writeln!(source, "let mut {name}_occurrences = Vec::new();\nfor index in 0..{name}_len {{\nlet item = {name}_items[index as usize];\n{assumption}").ok()?;
            match kind {
                CollectionKindIdentity::Sequence | CollectionKindIdentity::Bag => {}
                CollectionKindIdentity::OrderedSet | CollectionKindIdentity::Set => {
                    writeln!(source, "for prior in 0..index {{ kani::assume(item != {name}_items[prior as usize]); }}").ok()?;
                }
            }
            if expression_route
                && matches!(
                    field.collection_kind,
                    Some(CollectionKindIdentity::Sequence | CollectionKindIdentity::OrderedSet)
                )
            {
                // The draws already establish the full primitive domain, bounds and uniqueness.
                // These ordered kinds retain the admitted occurrence order verbatim.
                writeln!(source, "{name}_occurrences.push({conversion});\n}}\nlet {name} = filament_exact::from_admitted(type_{name}(), {name}_occurrences);").ok()?;
            } else {
                writeln!(source, "{name}_occurrences.push({conversion});\n}}\nlet {name} = match filament_exact::build_typed_prestate(&type_{name}(), {name}_occurrences, &mut meter(), Some(&mut admit_{name})) {{\nOk(filament_exact::Outcome::Completed(value)) => value, _ => panic!(\"the complete admitted prestate must construct\"),\n}};").ok()?;
            }
        }
        bounds => {
            let value = draw_scalar(source, &format!("{name}_input"), bounds)?;
            writeln!(source, "let {name} = {value};").ok()?;
        }
    }
    Some(())
}

/// The element predicate of an operation-clause quantifier. The element `if` has no operation
/// rendering: the reader refuses it before this point.
fn predicate(predicate: &CollectionPredicateIdentity) -> Option<String> {
    Some(match predicate {
        CollectionPredicateIdentity::IntegerGreaterOrEqual { threshold } => format!(
            "integer(item) >= &filament_exact::Integer::from({})",
            i64_literal(*threshold)
        ),
        CollectionPredicateIdentity::IntegerEqual { value } => format!(
            "integer(item) == &filament_exact::Integer::from({})",
            i64_literal(*value)
        ),
        CollectionPredicateIdentity::BooleanNotEqual { value } => {
            format!("boolean(item) != {value}")
        }
        CollectionPredicateIdentity::IntegerIfAtMost { .. } => return None,
    })
}

fn quantifier(
    field: usize,
    operation: &str,
    claim: &CollectionPredicateIdentity,
    state: &str,
) -> Option<String> {
    let method = match operation {
        "filament.op.collection.forall" => "all",
        "filament.op.collection.exists" => "any",
        _ => return None,
    };
    Some(format!(
        "collection(&{state}.field_{field}).elements().iter().{method}(|item| {})",
        predicate(claim)?
    ))
}

fn condition_expression(
    condition: &CollectionOperationConditionIdentity,
    state: &str,
) -> Option<String> {
    match condition {
        CollectionOperationConditionIdentity::Scalar { expression } => {
            Some(expression.as_str().to_owned())
        }
        CollectionOperationConditionIdentity::Expression { expression, .. } => {
            Some(expression.to_owned())
        }
        CollectionOperationConditionIdentity::Quantifier {
            field,
            operation,
            predicate,
        } => quantifier(*field, operation, predicate, state),
        CollectionOperationConditionIdentity::And(left, right) => Some(format!(
            "({}) && ({})",
            condition_expression(left, state)?,
            condition_expression(right, state)?
        )),
    }
}

fn emit(spec: &HarnessSpec, operation: &CollectionOperationSpec) -> Option<String> {
    let path = spec.path();
    let mut source = format!("// SPDX-License-Identifier: MIT OR Apache-2.0\n#[cfg(kani)]\nmod {} {{\nuse super::*;\n#[derive(Clone)]\nstruct CgObjectState {{\n", path.module);
    for field in &operation.identity.fields {
        let ty = if operation
            .enums
            .field(&field.declaring_node_id, &field.field_name)
            .is_some()
        {
            "i64"
        } else {
            "filament_exact::Value"
        };
        writeln!(source, "{}: {ty},", field.slot).ok()?;
    }
    source.push_str("}\nfn integer(value: &filament_exact::Value) -> &filament_exact::Integer { match value { filament_exact::Value::Integer(value) => value, _ => panic!(\"checked integer field\") } }\nfn boolean(value: &filament_exact::Value) -> bool { match value { filament_exact::Value::Boolean(value) => *value, _ => panic!(\"checked Boolean field\") } }\nfn collection(value: &filament_exact::Value) -> &filament_exact::CollectionValue { match value { filament_exact::Value::Collection(value) => value, _ => panic!(\"checked collection field\") } }\nfn meter() -> filament_exact::Meter { filament_exact::Meter::new(filament_exact::ScalarLimits { integer_bits:u64::MAX, decimal_digits:u64::MAX, scale_expansion:u64::MAX, text_input_bytes:u64::MAX, text_scalars:u64::MAX, normalized_scalars:u64::MAX, unit_edges:u64::MAX, value_occurrences:u64::MAX, work_units:u64::MAX, result_units:u64::MAX, projection_bytes:u64::MAX }) }\n");
    for field in &operation.identity.fields {
        collection_schema(&mut source, field)?;
    }
    if !operation.enums.is_empty() {
        writeln!(source, "{}", enum_comparison_helper()).ok()?;
    }
    source.push_str("fn structural_equal(left: &filament_exact::Value, right: &filament_exact::Value) -> bool { match filament_exact::planned_equality(left, right, &mut meter()) { filament_exact::Outcome::Completed(value) => value, _ => panic!(\"the admitted collection equality must complete\") } }\n");
    source.push_str("fn membership_equal(left: &filament_exact::Value, right: &filament_exact::Value) -> bool { match filament_exact::member_equal(left, right, &mut meter()) { filament_exact::Outcome::Completed(value) => value, _ => panic!(\"the admitted Exact member comparison must complete\") } }\n");
    let uses_expressions = |condition: &CollectionOperationConditionIdentity| {
        matches!(
            condition,
            CollectionOperationConditionIdentity::Expression { .. }
        )
    };
    if std::iter::once(&operation.identity.condition)
        .chain(&operation.identity.precondition_bodies)
        .any(uses_expressions)
    {
        source.push_str(include_str!("collection_operation/expressions.rs"));
    }
    let mut oracle_parameters = vec![
        "state: &CgObjectState".to_owned(),
        "pre: &CgObjectState".to_owned(),
    ];
    let mut oracle_arguments = operation
        .identity
        .parameters
        .iter()
        .map(|value| value.binding.clone())
        .collect::<Vec<_>>();
    for value in &operation.identity.parameters {
        oracle_parameters.push(format!(
            "{}: {}",
            value.binding,
            primitive_type(&value.domain)
        ));
    }
    if let Some(value) = &operation.identity.result {
        oracle_parameters.push(format!("subject_result: {}", primitive_type(&value.domain)));
        oracle_arguments.push("subject_result".into());
    }
    let oracle_arguments = if oracle_arguments.is_empty() {
        String::new()
    } else {
        format!(", {}", oracle_arguments.join(", "))
    };
    writeln!(source, "#[allow(dead_code)] enum ClauseEvaluation {{ Completed(bool), Undefined, Refused, Incomplete }}\nfn oracle_clause({}) -> ClauseEvaluation {{", oracle_parameters.join(", ")).ok()?;
    let claim = condition_expression(&operation.identity.condition, "state")?;
    let expression_route = uses_expressions(&operation.identity.condition);
    let evaluation = if uses_expressions(&operation.identity.condition) {
        format!("match (|| Some({claim}))() {{ Some(value) => ClauseEvaluation::Completed(value), None => ClauseEvaluation::Undefined }}")
    } else {
        format!("let claim = {claim};\nClauseEvaluation::Completed(claim)")
    };
    writeln!(
        source,
        "{evaluation}\n}}\n#[kani::proof]\nfn {}() {{",
        path.harness
    )
    .ok()?;
    for field in &operation.identity.fields {
        if operation
            .enums
            .field(&field.declaring_node_id, &field.field_name)
            .is_some()
        {
            draw_scalar(&mut source, &field.slot, &field.bounds)?;
        } else {
            draw_field(&mut source, field, expression_route)?;
        }
    }
    for parameter in &operation.identity.parameters {
        draw_scalar(
            &mut source,
            &parameter.binding,
            &scalar_bounds(&parameter.domain),
        )?;
    }
    source.push_str("let pre = CgObjectState {\n");
    for field in &operation.identity.fields {
        writeln!(source, "{},", field.slot).ok()?;
    }
    source.push_str("};\n");
    if operation.postcondition {
        for condition in &operation.identity.precondition_bodies {
            let expression = condition_expression(condition, "pre")?;
            if uses_expressions(condition) {
                writeln!(
                    source,
                    "kani::assume((|| Some({expression}))() == Some(true));"
                )
                .ok()?;
            } else {
                writeln!(source, "kani::assume({expression});").ok()?;
            }
        }
        let method = operation.method.as_ref()?;
        let initializers = operation
            .identity
            .fields
            .iter()
            .zip(&method.fields)
            .map(|(field, (rust_name, kind))| {
                let slot = &field.slot;
                let value = match kind {
                    CollectionRustType::ExactValue if expression_route => match &field.bounds {
                        SymbolicBounds::Sequence { .. } => format!(
                            "{{ let filament_exact::Value::Collection(items) = &pre.{slot} else {{ unreachable!() }}; filament_exact::Value::Collection(items.clone()) }}"
                        ),
                        SymbolicBounds::Boolean => {
                            format!("filament_exact::Value::Boolean({slot}_input)")
                        }
                        SymbolicBounds::Integer { .. } => format!(
                            "filament_exact::Value::Integer(filament_exact::Integer::from({slot}_input))"
                        ),
                    },
                    CollectionRustType::ExactValue => format!("pre.{slot}.clone()"),
                    CollectionRustType::Boolean | CollectionRustType::Integer(64) => {
                        format!("{slot}_input")
                    }
                    CollectionRustType::Integer(width) => format!("{slot}_input as i{width}"),
                    CollectionRustType::Enum(rust_type) => operation
                        .enums
                        .field(&field.declaring_node_id, &field.field_name)?
                        .rust_value_for_rank(rust_type, &format!("pre.{slot}"))
                        .ok()?,
                };
                Some(format!("{rust_name}: {value}"))
            })
            .collect::<Option<Vec<_>>>()?;
        writeln!(
            source,
            "let mut subject = {} {{ {} }};",
            method.receiver,
            initializers.join(", ")
        )
        .ok()?;
        let mut arguments = vec!["&mut subject".to_owned()];
        for (binding, kind) in &method.parameters {
            arguments.push(match kind {
                CollectionRustType::Boolean | CollectionRustType::Integer(64) => binding.clone(),
                CollectionRustType::Integer(width) => format!("{binding} as i{width}"),
                CollectionRustType::Enum(rust_type) => {
                    let parameter = operation
                        .identity
                        .parameters
                        .iter()
                        .find(|value| &value.binding == binding)?;
                    operation
                        .enums
                        .parameter(&parameter.name)?
                        .rust_value_for_rank(rust_type, binding)
                        .ok()?
                }
                CollectionRustType::ExactValue => return None,
            });
        }
        let result_binding = if operation.identity.result.is_some() {
            "subject_result"
        } else {
            "_"
        };
        writeln!(
            source,
            "let {result_binding} = {}({});",
            method.function,
            arguments.join(", ")
        )
        .ok()?;
        source.push_str("let post = CgObjectState {\n");
        for (field, (rust_name, kind)) in operation.identity.fields.iter().zip(&method.fields) {
            let access = format!("subject.{rust_name}");
            let value = match kind {
                CollectionRustType::ExactValue => access,
                CollectionRustType::Boolean => format!("filament_exact::Value::Boolean({access})"),
                CollectionRustType::Integer(_) => {
                    format!("filament_exact::Value::Integer(filament_exact::Integer::from(i128::from({access})))")
                }
                CollectionRustType::Enum(rust_type) => operation
                    .enums
                    .field(&field.declaring_node_id, &field.field_name)?
                    .rank_for_rust_value(rust_type, &format!("&{access}"))
                    .ok()?,
            };
            writeln!(source, "{}: {value},", field.slot).ok()?;
        }
        source.push_str("};\n");
        for field in &operation.identity.fields {
            if operation
                .enums
                .field(&field.declaring_node_id, &field.field_name)
                .is_some()
            {
                continue;
            }
            match &field.bounds {
                SymbolicBounds::Sequence { element, .. } => {
                    let slot = &field.slot;
                    let already_admitted = if expression_route {
                        format!("same_collection(&pre.{slot}, &post.{slot}) || ")
                    } else {
                        String::new()
                    };
                    let valid = if expression_route
                        && field.collection_kind == Some(CollectionKindIdentity::OrderedSet)
                    {
                        let admits = domain_check("value", element)?;
                        let reader = match element.as_ref() {
                            SymbolicBounds::Boolean => "boolean",
                            SymbolicBounds::Integer { .. } => "integer",
                            _ => return None,
                        };
                        format!("ordered_set_poststate(&retained(type_{slot}()), &post.{slot}, |value| {admits}, |left, right| {reader}(left) == {reader}(right))")
                    } else {
                        format!("matches!(filament_exact::inspect_typed_poststate(&type_{slot}(), &post.{slot}, &mut meter(), Some(&mut admit_{slot})), Ok(filament_exact::Outcome::Completed(_)))")
                    };
                    writeln!(source, "assert!({already_admitted}{valid}, \"every produced collection retains its admitted type and domain\");").ok()?;
                }
                bounds => {
                    writeln!(source, "assert!({}, \"every produced field retains its admitted type and domain\");", domain_check(&format!("&post.{}", field.slot), bounds)?).ok()?;
                }
            }
        }
        if let Some(rust_type) = &method.enum_result {
            let rank = operation
                .enums
                .result()?
                .rank_for_rust_value(rust_type, "subject_result")
                .ok()?;
            writeln!(source, "let subject_result: i64 = {rank};").ok()?;
        } else if let Some(result) = &operation.identity.result {
            if let CollectionElementIdentity::Integer { minimum, maximum } = result.domain {
                writeln!(source, "let subject_result = i128::from(subject_result);\nassert!(subject_result >= {minimum}_i128 && subject_result <= {maximum}_i128, \"the produced result retains its admitted domain\");\nlet subject_result = subject_result as i64;").ok()?;
            }
        }
        writeln!(source, "let outcome = oracle_clause(&post, &pre{oracle_arguments});\nassert!(matches!(outcome, ClauseEvaluation::Completed(true)), \"the produced state satisfies the authored collection postcondition\");").ok()?;
    } else {
        writeln!(
            source,
            "let outcome = oracle_clause(&pre, &pre{oracle_arguments});\n{}",
            crate::kani::identity::collection_precondition_totality_assertion(),
        )
        .ok()?;
    }
    if expression_route {
        source.push_str("std::mem::forget(pre);\n");
        if operation.postcondition {
            source.push_str("std::mem::forget(post);\n");
        }
    }
    writeln!(
        source,
        "kani::cover!({}, \"{}\");",
        spec.cover().condition.as_str(),
        spec.cover().message
    )
    .ok()?;
    source.push_str("}\n}\n");
    Some(source)
}

pub(super) fn render(
    spec: &HarnessSpec,
    operation: &CollectionOperationSpec,
) -> Result<Artifact, UnsupportedObligation> {
    let source = emit(spec, operation).ok_or(UnsupportedObligation::RenderFailed)?;
    if source.len() > MAX_GENERATED_SOURCE_BYTES {
        return Err(UnsupportedObligation::ResourceLimitExceeded {
            bytes: source.len(),
        });
    }
    syn::parse_file(&source).map_err(|error| UnsupportedObligation::InvalidGeneratedSyntax {
        error: error.to_string(),
    })?;
    Ok(Artifact::new(
        format!("src/generated/{}.rs", spec.path().module),
        source,
    ))
}
