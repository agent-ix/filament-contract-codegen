// SPDX-License-Identifier: AGPL-3.0-or-later
//! Emission of whole exact-value model states and typed collection operation calls.

use super::super::{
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
        SymbolicBounds::Integer { minimum, maximum } => Some(format!("filament_exact::ValueType::Int(filament_exact::IntegerInterval::construct(filament_exact::Integer::from({}), filament_exact::Integer::from({}), &execution.bounds, &execution.storage)?)", i64_literal(*minimum), i64_literal(*maximum))),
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
    let kind = match field.collection_kind? {
        CollectionKindIdentity::Sequence => "Sequence",
        CollectionKindIdentity::OrderedSet => "OrderedSet",
        CollectionKindIdentity::Set => "Set",
        CollectionKindIdentity::Bag => "Bag",
    };
    writeln!(source, "fn type_{}(execution: &Execution) -> Result<filament_exact::CollectionType, filament_exact::Stop> {{ Ok(filament_exact::CollectionType::new(filament_exact::CollectionKind::{kind}, {ty}, Some(filament_exact::CardinalityBound::new({minimum_length}, {maximum_length}).map_err(|_| invalid_value())?))) }}", field.slot).ok()?;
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
    writeln!(rendered, "let {name} = completed(filament_exact::from_admitted_small_ints(type_{name}(&execution).expect(\"checked collection type\"), &{name}_items[..{name}_len as usize], &execution.bounds, &execution.storage)).expect(\"the admitted integer collection must construct\");").ok()?;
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
            writeln!(source, "let mut {name}_occurrences = ValueBuffer::new(&execution, {name}_len as usize).expect(\"collection builder admission\");\nfor index in 0..{name}_len {{\nexecution.bounds.poll().expect(\"proof collection cancellation\");\nlet item = {name}_items[index as usize];\n{assumption}").ok()?;
            match kind {
                CollectionKindIdentity::Sequence | CollectionKindIdentity::Bag => {}
                CollectionKindIdentity::OrderedSet | CollectionKindIdentity::Set => {
                    writeln!(source, "for prior in 0..index {{ execution.bounds.poll().expect(\"proof comparison cancellation\"); kani::assume(item != {name}_items[prior as usize]); }}").ok()?;
                }
            }
            // The emitted element type carries the whole element domain (Boolean, or a bounded
            // integer), which the kernel checks before asking the admission authority.
            writeln!(source, "{name}_occurrences.values.push({conversion});\n}}\nlet {name} = completed(filament_exact::build_typed_prestate(&type_{name}(&execution).expect(\"checked collection type\"), {name}_occurrences.values, &execution.bounds, &execution.storage, Some(&mut |_: &filament_exact::ValueType, _: &filament_exact::Value| Ok(())))).expect(\"the complete admitted prestate must construct\");").ok()?;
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
    let universal = match operation {
        "filament.op.collection.forall" => true,
        "filament.op.collection.exists" => false,
        _ => return None,
    };
    Some(format!(
        "{{ let mut answer = {universal}; for item in collection(&{state}.field_{field}).elements() {{ execution.bounds.poll()?; if ({}) != {universal} {{ answer = !{universal}; break; }} }} answer }}",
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
    let mut source = format!("// SPDX-License-Identifier: MIT OR Apache-2.0\n#[cfg(kani)]\nmod {} {{\nuse super::*;\nstruct CgObjectState {{\n", path.module);
    for field in &operation.identity.fields {
        writeln!(source, "{}: filament_exact::Value,", field.slot).ok()?;
    }
    source.push_str("}\nfn integer(value: &filament_exact::Value) -> &filament_exact::Integer { match value { filament_exact::Value::Integer(value) => value, _ => panic!(\"checked integer field\") } }\nfn boolean(value: &filament_exact::Value) -> bool { match value { filament_exact::Value::Boolean(value) => *value, _ => panic!(\"checked Boolean field\") } }\nfn collection(value: &filament_exact::Value) -> &filament_exact::CollectionValue { match value { filament_exact::Value::Collection(value) => value, _ => panic!(\"checked collection field\") } }\n");
    source.push_str(include_str!("collection_operation/execution.rs"));
    for field in &operation.identity.fields {
        collection_schema(&mut source, field)?;
    }
    source.push_str("fn structural_equal(execution: &Execution, left: &filament_exact::Value, right: &filament_exact::Value) -> Result<bool, filament_exact::Stop> { completed(filament_exact::planned_equality(left, right, &execution.bounds, &execution.storage)) }\n");
    source.push_str("fn membership_equal(execution: &Execution, left: &filament_exact::Value, right: &filament_exact::Value) -> Result<bool, filament_exact::Stop> { completed(filament_exact::member_equal(left, right, &execution.bounds, &execution.storage)) }\n");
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
        "execution: &Execution".to_owned(),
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
    writeln!(source, "#[allow(dead_code)] enum ClauseEvaluation {{ Completed(bool), Stopped(filament_exact::Stop) }}\nfn oracle_clause({}) -> ClauseEvaluation {{", oracle_parameters.join(", ")).ok()?;
    let claim = condition_expression(&operation.identity.condition, "state")?;
    let expression_route = uses_expressions(&operation.identity.condition);
    let evaluation = format!("match (|| -> Result<bool, filament_exact::Stop> {{ execution.bounds.poll()?; Ok({claim}) }})() {{ Ok(value) => ClauseEvaluation::Completed(value), Err(stop) => ClauseEvaluation::Stopped(stop) }}");
    writeln!(
        source,
        "{evaluation}\n}}\n#[kani::proof]\nfn {}() {{",
        path.harness
    )
    .ok()?;
    let limits = crate::kani::abi::scalar_limit_fields(&crate::kani::abi::SCALAR_HARNESS_LIMITS)
        .map(|(name, value)| format!("{name}: {value},"))
        .collect::<Vec<_>>()
        .join(" ");
    let storage_bytes = crate::kani::abi::SCALAR_HARNESS_STORAGE_BYTES;
    writeln!(source, "let execution = Execution {{ bounds: filament_exact::Bounds::new(filament_exact::ValueLimits {{ {limits} }}, filament_exact::Cancel::new()), storage: filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, {storage_bytes}), builder: filament_exact::StorageBudget::new(filament_exact::StorageClass::Builder, {storage_bytes}) }};").ok()?;
    for field in &operation.identity.fields {
        draw_field(&mut source, field, expression_route)?;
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
            writeln!(source, "let precondition = (|| -> Result<bool, filament_exact::Stop> {{ let execution = &execution; execution.bounds.poll()?; Ok({expression}) }})();\nkani::assume(precondition.expect(\"precondition evaluation stopped\"));").ok()?;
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
                            "pre.{slot}.checked_copy(&execution.bounds, &execution.storage).expect(\"subject collection copy\")"
                        ),
                        SymbolicBounds::Boolean => {
                            format!("filament_exact::Value::Boolean({slot}_input)")
                        }
                        SymbolicBounds::Integer { .. } => format!(
                            "filament_exact::Value::Integer(filament_exact::Integer::from({slot}_input))"
                        ),
                    },
                    CollectionRustType::ExactValue => format!("pre.{slot}.checked_copy(&execution.bounds, &execution.storage).expect(\"subject state copy\")"),
                    CollectionRustType::Boolean | CollectionRustType::Integer(64) => {
                        format!("{slot}_input")
                    }
                    CollectionRustType::Integer(width) => format!("{slot}_input as i{width}"),
                };
                format!("{rust_name}: {value}")
            })
            .collect::<Vec<_>>();
        writeln!(
            source,
            "let mut subject = {} {{ {} }};",
            method.receiver,
            initializers.join(", ")
        )
        .ok()?;
        let mut arguments = vec!["&mut subject".to_owned()];
        arguments.extend(
            method
                .parameters
                .iter()
                .map(|(parameter, width)| match width {
                    None | Some(64) => parameter.clone(),
                    Some(width) => format!("{parameter} as i{width}"),
                }),
        );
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
            };
            writeln!(source, "{}: {value},", field.slot).ok()?;
        }
        source.push_str("};\n");
        for field in &operation.identity.fields {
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
                        format!("ordered_set_poststate(&execution, &retained(type_{slot}(&execution).expect(\"checked collection type\")), &post.{slot}, |value| {admits}, |left, right| {reader}(left) == {reader}(right)).expect(\"ordered set inspection stopped\")")
                    } else {
                        format!("matches!(filament_exact::inspect_typed_poststate(&type_{slot}(&execution).expect(\"checked collection type\"), &post.{slot}, &execution.bounds, &execution.storage, Some(&mut |_: &filament_exact::ValueType, _: &filament_exact::Value| Ok(()))), filament_exact::Outcome::Completed(_))")
                    };
                    writeln!(source, "assert!({already_admitted}{valid}, \"every produced collection retains its admitted type and domain\");").ok()?;
                }
                bounds => {
                    writeln!(source, "assert!({}, \"every produced field retains its admitted type and domain\");", domain_check(&format!("&post.{}", field.slot), bounds)?).ok()?;
                }
            }
        }
        if let Some(result) = &operation.identity.result {
            if let CollectionElementIdentity::Integer { minimum, maximum } = result.domain {
                writeln!(source, "let subject_result = i128::from(subject_result);\nassert!(subject_result >= {minimum}_i128 && subject_result <= {maximum}_i128, \"the produced result retains its admitted domain\");\nlet subject_result = subject_result as i64;").ok()?;
            }
        }
        writeln!(source, "let outcome = oracle_clause(&execution, &post, &pre{oracle_arguments});\nassert!(matches!(outcome, ClauseEvaluation::Completed(true)), \"the produced state satisfies the authored collection postcondition\");").ok()?;
    } else {
        writeln!(
            source,
            "let outcome = oracle_clause(&execution, &pre, &pre{oracle_arguments});\n{}",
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
