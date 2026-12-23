// SPDX-License-Identifier: AGPL-3.0-or-later
//! Render finite state transitions, observing safety before the constraint cutoff.

use crate::core::artifact::{Artifact, MAX_GENERATED_SOURCE_BYTES};
use crate::core::ir::clause::ClauseInputSide;
use crate::kani::generate::{
    outcome::constrained::ConstrainedMethodRefusal,
    spec::{ConstrainedConditionSpec, ConstrainedConditionsSpec},
};
use crate::kani::identity::{constrained::*, SymbolicBounds};
use ix_trace_rs::implements;
use std::fmt::Write;

fn literal(
    value: &serde_json::Value,
    domain: &SymbolicBounds,
) -> Result<String, ConstrainedMethodRefusal> {
    use ConstrainedMethodRefusal as R;
    match domain {
        SymbolicBounds::Boolean => value["boolean"]
            .as_bool()
            .map(|value| value.to_string())
            .ok_or(R::InitialState),
        SymbolicBounds::Integer { minimum, maximum } => {
            let text = value["integer"].as_str().ok_or(R::InitialState)?;
            let integer = text.parse::<i64>().map_err(|_| R::InitialState)?;
            if integer < *minimum || integer > *maximum || integer.to_string() != text {
                return Err(R::InitialState);
            }
            Ok(crate::kani::abi::i64_literal(integer))
        }
        SymbolicBounds::Sequence {
            minimum_length,
            maximum_length,
            element,
        } => {
            let values = value
                .get("sequence")
                .or_else(|| value.get("ordered-set"))
                .and_then(serde_json::Value::as_array)
                .ok_or(R::InitialState)?;
            let count = i64::try_from(values.len()).map_err(|_| R::InitialState)?;
            if count < *minimum_length || count > *maximum_length {
                return Err(R::InitialState);
            }
            let values = values
                .iter()
                .map(|value| literal(value, element))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(format!("vec![{}]", values.join(",")))
        }
    }
}

pub(in crate::kani::generate) fn initial(
    field: &ConstrainedFieldIdentity,
) -> Result<String, ConstrainedMethodRefusal> {
    let value = field
        .initial
        .to_json()
        .map_err(|_| ConstrainedMethodRefusal::InitialState)?;
    if let SymbolicBounds::Sequence { .. } = &field.domain {
        let key = if field.unique {
            "ordered-set"
        } else {
            "sequence"
        };
        let values = value
            .get(key)
            .and_then(serde_json::Value::as_array)
            .ok_or(ConstrainedMethodRefusal::InitialState)?;
        if field.unique {
            for (index, value) in values.iter().enumerate() {
                if values[..index].contains(value) {
                    return Err(ConstrainedMethodRefusal::InitialState);
                }
            }
        }
    }
    literal(&value, &field.domain)
}

pub(in crate::kani::generate) fn ty(domain: &SymbolicBounds) -> String {
    match domain {
        SymbolicBounds::Boolean => "bool".into(),
        SymbolicBounds::Integer { .. } => "i64".into(),
        SymbolicBounds::Sequence { element, .. } => format!("Vec<{}>", ty(element)),
    }
}
fn check(value: &str, domain: &SymbolicBounds, unique: bool) -> String {
    match domain {
        SymbolicBounds::Boolean => "true".into(),
        SymbolicBounds::Integer { minimum, maximum } => format!(
            "({value} >= {} && {value} <= {})",
            crate::kani::abi::i64_literal(*minimum),
            crate::kani::abi::i64_literal(*maximum)
        ),
        SymbolicBounds::Sequence {
            minimum_length,
            maximum_length,
            element,
        } => {
            let inner = check("*item", element, false);
            format!("({value}.len() >= {minimum_length}usize && {value}.len() <= {maximum_length}usize && {value}.iter().all(|item| {inner}) {})",if unique {format!("&& {value}.iter().enumerate().all(|(index,item)| !{value}[..index].contains(item))")} else {String::new()})
        }
    }
}

fn rust_input(value: &str, width: Option<u32>) -> String {
    match width {
        None | Some(64) => value.to_owned(),
        Some(width) => format!("{value} as i{width}"),
    }
}

fn rust_output_check(value: &str, domain: &SymbolicBounds, unique: bool) -> String {
    match domain {
        SymbolicBounds::Integer { minimum, maximum } => {
            format!("({value} >= {minimum}_i128 && {value} <= {maximum}_i128)")
        }
        _ => check(value, domain, unique),
    }
}
fn draw(
    source: &mut String,
    name: &str,
    domain: &SymbolicBounds,
) -> Result<(), ConstrainedMethodRefusal> {
    match domain {
        SymbolicBounds::Boolean=>writeln!(source,"let {name}: bool = kani::any();"),
        SymbolicBounds::Integer{..}=>writeln!(source,"let {name}: i64 = kani::any();\nkani::assume({});",check(name,domain,false)),
        SymbolicBounds::Sequence{minimum_length,maximum_length,element}=>{
            writeln!(source,"let {name}_length: usize = kani::any();\nkani::assume({name}_length >= {minimum_length}usize && {name}_length <= {maximum_length}usize);\nlet mut {name}: {} = Vec::new();\nfor _ in 0..{name}_length {{\nbounds.poll().expect(\"proof collection cancellation\");",ty(domain)).map_err(|_|ConstrainedMethodRefusal::Render)?;
            draw(source,"item",element)?;
            writeln!(source,"{name}.push(item);\n}}")
        }
    }.map_err(|_|ConstrainedMethodRefusal::Render)
}

fn oracle(
    source: &mut String,
    name: &str,
    condition: &ConstrainedConditionSpec,
    identity: &ConstrainedMethodIdentity,
    operation: Option<&ConstrainedOperationIdentity>,
) -> Result<(), ConstrainedMethodRefusal> {
    use ConstrainedMethodRefusal as R;
    writeln!(source, "mod {name} {{ {} }}", condition.oracle.source).map_err(|_| R::Render)?;
    let mut arguments = Vec::new();
    for input in &condition.inputs {
        let value = match input.side {
            ClauseInputSide::Current => {
                let index = identity
                    .fields
                    .iter()
                    .position(|field| {
                        field.name == input.name
                            && matches!(
                                field.domain,
                                SymbolicBounds::Integer { .. } | SymbolicBounds::Boolean
                            )
                    })
                    .ok_or(R::Condition)?;
                format!("state.{index}")
            }
            ClauseInputSide::Parameter => {
                let index = operation
                    .ok_or(R::Condition)?
                    .parameters
                    .iter()
                    .position(|(name, domain)| {
                        name == &input.name
                            && matches!(
                                domain.bounds,
                                SymbolicBounds::Integer { .. } | SymbolicBounds::Boolean
                            )
                    })
                    .ok_or(R::Condition)?;
                format!("*parameter_{index}")
            }
            ClauseInputSide::Pre | ClauseInputSide::Result => return Err(R::Condition),
        };
        arguments.push(if input.boolean {
            value
        } else if condition.oracle.native_integer_selection.is_some() {
            format!("&filament_exact::NativeInteger::new(i128::from({value}))")
        } else {
            format!("&filament_exact::Integer::from({value})")
        });
    }
    if !condition.oracle.descriptor.operation_identities.is_empty() {
        arguments.push("bounds".into());
        arguments.push("storage".into());
    }
    let state_type = tuple_type(identity);
    let parameters = operation
        .map(|operation| {
            operation
                .parameters
                .iter()
                .enumerate()
                .map(|(index, (_, domain))| format!(", parameter_{index}: &{}", ty(&domain.bounds)))
                .collect::<String>()
        })
        .unwrap_or_default();
    // Exact-kernel outcomes are retained rather than coerced to a Boolean predicate.
    let result = if condition.oracle.descriptor.operation_identities.is_empty() {
        "bool".to_owned()
    } else if condition.oracle.native_integer_selection.is_some() {
        format!("Result<bool, {name}::ClauseStop>")
    } else {
        format!("Result<filament_exact::Outcome<bool>, {name}::ClauseStop>")
    };
    writeln!(source,"fn evaluate_{name}(state: &{state_type}{parameters}, bounds: &filament_exact::Bounds, storage: &filament_exact::StorageBudget) -> {result} {{ {name}::oracle_clause({}) }}",arguments.join(",")).map_err(|_|R::Render)
}

/// The Boolean arms of a condition's evaluation. The native oracle returns a plain
/// `Result<bool, ClauseStop>`; the general one retains the full runtime outcome.
fn completed_arms(condition: &ConstrainedConditionSpec, on_false: &str, on_true: &str) -> String {
    if condition.oracle.native_integer_selection.is_some() {
        format!("Ok(false) => {on_false},\nOk(true) => {on_true},")
    } else {
        format!("Ok(filament_exact::Outcome::Completed(false)) => {on_false},\nOk(filament_exact::Outcome::Completed(true)) => {on_true},")
    }
}

/// The arms for a condition evaluation that did not complete.
fn stop_arms(condition: &ConstrainedConditionSpec, module: &str, label: &str) -> String {
    if condition.oracle.native_integer_selection.is_some() {
        // The native oracle's stop is a payload-free kind (FR-015-AC-145): every kind panics.
        format!(
            "Err({module}::ClauseStop::Undefined) => panic!(\"undefined {label} evaluation\"),\nErr({module}::ClauseStop::IntegerOutOfDomain | {module}::ClauseStop::Refused) => panic!(\"refused {label} evaluation\"),\nErr({module}::ClauseStop::Incomplete) => panic!(\"incomplete {label} evaluation\"),\nErr(_) => panic!(\"owner call failure\"),"
        )
    } else {
        format!(
            "Ok(filament_exact::Outcome::Stopped(stop)) => panic!(\"stopped {label} evaluation: {{:?}}\", stop),\nErr(_) => panic!(\"owner call failure\"),"
        )
    }
}

fn tuple_type(identity: &ConstrainedMethodIdentity) -> String {
    if identity.fields.is_empty() {
        "()".into()
    } else {
        format!(
            "({},)",
            identity
                .fields
                .iter()
                .map(|field| ty(&field.domain))
                .collect::<Vec<_>>()
                .join(",")
        )
    }
}

#[implements("FR-015-AC-179", "FR-015-AC-180")]
pub(super) fn render(
    identity: &ConstrainedMethodIdentity,
    prepared: &ConstrainedConditionsSpec,
) -> Result<Artifact, ConstrainedMethodRefusal> {
    use ConstrainedMethodRefusal as R;
    let mut source = format!(
        "// @generated by filament-contract-codegen.\nmod {} {{\n",
        identity.module_symbol
    );
    let names = [
        "integer_bits",
        "decimal_digits",
        "scale_expansion",
        "text_input_bytes",
        "text_scalars",
        "normalized_scalars",
        "unit_edges",
        "value_occurrences",
    ];
    writeln!(
        source,
        "fn value_bounds() -> filament_exact::Bounds {{ filament_exact::Bounds::new(filament_exact::ValueLimits {{ {} }}, filament_exact::Cancel::new()) }}",
        names
            .iter()
            .zip(identity.evaluator_limits)
            .map(|(name, value)| format!("{name}: {value}u64"))
            .collect::<Vec<_>>()
            .join(",")
    )
    .map_err(|_| R::Render)?;
    oracle(&mut source, "safety", &prepared.safety, identity, None)?;
    if let Some(constraint) = &prepared.constraint {
        oracle(&mut source, "constraint", constraint, identity, None)?;
    }
    for (index, (operation, conditions)) in identity
        .operations
        .iter()
        .zip(&prepared.preconditions)
        .enumerate()
    {
        for (condition_index, condition) in conditions.iter().enumerate() {
            oracle(
                &mut source,
                &format!("pre_{index}_{condition_index}"),
                condition,
                identity,
                Some(operation),
            )?;
        }
    }
    let initial = if identity.fields.is_empty() {
        "()".to_owned()
    } else {
        format!(
            "({},)",
            identity
                .fields
                .iter()
                .map(initial)
                .collect::<Result<Vec<_>, _>>()?
                .join(",")
        )
    };
    writeln!(
        source,
        "#[kani::proof]\nfn search() {{\nlet bounds = value_bounds();\nlet storage = filament_exact::StorageBudget::new(filament_exact::StorageClass::Workspace, {});\nlet mut state: {} = {};",
        identity.ceilings.memory_bytes.get(),
        tuple_type(identity),
        initial
    )
    .map_err(|_| R::Render)?;
    if prepared.constraint.is_some() {
        source.push_str("let mut boundary = false;\n");
    }
    writeln!(
        source,
        "let mut method_reached = {};\nfor depth in 0..={}u32 {{\nbounds.poll().expect(\"proof loop cancellation\");",
        identity.maximum_steps == 0 || identity.operations.is_empty(),
        identity.maximum_steps
    )
    .map_err(|_| R::Render)?;
    if prepared
        .safety
        .oracle
        .descriptor
        .operation_identities
        .is_empty()
    {
        source.push_str(
            "assert!(evaluate_safety(&state, &bounds, &storage), \"safety violation\");\n",
        );
    } else {
        let completed = if prepared.safety.oracle.native_integer_selection.is_some() {
            "Ok(value) => assert!(value, \"safety violation\"),"
        } else {
            "Ok(filament_exact::Outcome::Completed(value)) => assert!(value, \"safety violation\"),"
        };
        writeln!(
            source,
            "match evaluate_safety(&state, &bounds, &storage) {{\n{completed}\n{}\n}}",
            stop_arms(&prepared.safety, "safety", "safety")
        )
        .map_err(|_| R::Render)?;
    }
    if let Some(constraint) = &prepared.constraint {
        if constraint.oracle.descriptor.operation_identities.is_empty() {
            source.push_str(
                "if !evaluate_constraint(&state, &bounds, &storage) { boundary = true; break; }\n",
            );
        } else {
            writeln!(
                source,
                "match evaluate_constraint(&state, &bounds, &storage) {{\n{}\n{}\n}}",
                completed_arms(constraint, "{ boundary = true; break; }", "{}"),
                stop_arms(constraint, "constraint", "constraint")
            )
            .map_err(|_| R::Render)?;
        }
    }
    writeln!(
        source,
        "if depth == {}u32 {{ break; }}",
        identity.maximum_steps
    )
    .map_err(|_| R::Render)?;
    if identity.operations.is_empty() {
        source.push_str("break;\n");
    } else {
        writeln!(source,"let operation: usize = kani::any();\nkani::assume(operation < {}usize);\nmatch operation {{",identity.operations.len()).map_err(|_|R::Render)?;
        for (index, operation) in identity.operations.iter().enumerate() {
            writeln!(source, "{} => {{", operation.choice).map_err(|_| R::Render)?;
            for (parameter, (_, domain)) in operation.parameters.iter().enumerate() {
                draw(
                    &mut source,
                    &format!("parameter_{parameter}"),
                    &domain.bounds,
                )?;
                if domain.collection_kind
                    == Some(crate::kani::identity::CollectionKindIdentity::OrderedSet)
                {
                    writeln!(
                        source,
                        "kani::assume({});",
                        check(&format!("parameter_{parameter}"), &domain.bounds, true)
                    )
                    .map_err(|_| R::Render)?;
                }
            }
            let parameters = (0..operation.parameters.len())
                .map(|parameter| format!(", &parameter_{parameter}"))
                .collect::<String>();
            for (condition, precondition) in prepared.preconditions[index].iter().enumerate() {
                if precondition
                    .oracle
                    .descriptor
                    .operation_identities
                    .is_empty()
                {
                    writeln!(
                        source,
                        "if !evaluate_pre_{index}_{condition}(&state{parameters}, &bounds, &storage) {{ break; }}"
                    )
                    .map_err(|_| R::Render)?;
                } else {
                    writeln!(
                        source,
                        "match evaluate_pre_{index}_{condition}(&state{parameters}, &bounds, &storage) {{\n{}\n{}\n}}",
                        completed_arms(precondition, "break", "{}"),
                        stop_arms(
                            precondition,
                            &format!("pre_{index}_{condition}"),
                            "precondition"
                        )
                    )
                    .map_err(|_| R::Render)?;
                }
            }
            let members = operation
                .rust_fields
                .iter()
                .enumerate()
                .map(|(index, (name, width))| {
                    format!("{name}: {}", rust_input(&format!("state.{index}"), *width))
                })
                .collect::<Vec<_>>();
            writeln!(
                source,
                "let mut subject = {} {{ {} }};",
                operation.rust_receiver,
                members.join(","),
            )
            .map_err(|_| R::Render)?;
            let invariants = prepared.type_invariants.get(index).ok_or(R::Render)?;
            for invariant in invariants {
                writeln!(source, "if !({}) {{ break; }}", invariant.condition)
                    .map_err(|_| R::Render)?;
            }
            let mut arguments = vec!["&mut subject".to_owned()];
            arguments.extend(
                operation.rust_parameters.iter().map(|(parameter, width)| {
                    rust_input(&format!("parameter_{parameter}"), *width)
                }),
            );
            writeln!(
                source,
                "let result = {}({});",
                operation.subject_path,
                arguments.join(",")
            )
            .map_err(|_| R::Render)?;
            source.push_str("method_reached = true;\n");
            if let Some(domain) = &operation.result {
                let result = if operation.rust_integer_result {
                    "i128::from(result)"
                } else {
                    "result"
                };
                writeln!(
                    source,
                    "assert!({}, \"operation result outside admitted domain\");",
                    rust_output_check(
                        result,
                        &domain.bounds,
                        domain.collection_kind
                            == Some(crate::kani::identity::CollectionKindIdentity::OrderedSet)
                    )
                )
                .map_err(|_| R::Render)?;
            } else {
                source.push_str("let _ = result;\n");
            }
            for (index, (field, (name, width))) in identity
                .fields
                .iter()
                .zip(&operation.rust_fields)
                .enumerate()
            {
                if width.is_some() {
                    let field_access = format!("i128::from(subject.{name})");
                    writeln!(source,
                        "assert!({}, \"operation state outside admitted domain\");\nstate.{index} = {field_access} as i64;",
                        rust_output_check(&field_access, &field.domain, field.unique),
                    ).map_err(|_| R::Render)?;
                } else {
                    if matches!(field.domain, SymbolicBounds::Sequence { .. }) {
                        writeln!(
                            source,
                            "assert!({}, \"operation state outside admitted domain\");",
                            rust_output_check(
                                &format!("subject.{name}"),
                                &field.domain,
                                field.unique
                            ),
                        )
                        .map_err(|_| R::Render)?;
                    }
                    writeln!(source, "state.{index} = subject.{name};").map_err(|_| R::Render)?;
                }
            }
            for invariant in invariants {
                writeln!(
                    source,
                    "assert!({}, {:?});",
                    invariant.condition,
                    invariant.message()
                )
                .map_err(|_| R::Render)?;
            }
            source.push_str("},\n");
        }
        source.push_str("_ => unreachable!(),\n}\n");
    }
    source.push_str("}\n");
    source.push_str("kani::cover!(method_reached, \"constrained ordinary nonvacuity\");");
    source.push('\n');
    if prepared.constraint.is_some() {
        source.push_str("kani::cover!(boundary, \"constrained boundary reachability\");");
        source.push('\n');
    }
    source.push_str("}\n}\n");
    if source.len() > MAX_GENERATED_SOURCE_BYTES {
        return Err(R::Render);
    }
    let rust = Artifact::new(
        format!("src/generated/{}.rs", identity.module_symbol),
        source,
    );
    Ok(rust)
}

/// Attribute the renderer's own assertion and distinct covers, never backend text.
pub(in crate::kani::generate) fn observation_lines(
    rust: &Artifact,
    constrained: bool,
) -> Result<(u32, u32, Option<u32>), ConstrainedMethodRefusal> {
    use ConstrainedMethodRefusal as R;
    let mut safety = rust.contents.lines().enumerate().filter(|(_, line)| {
        line.trim_start()
            .starts_with("Ok(filament_exact::Outcome::Completed(value)) => assert!(value,")
            || line.trim_start().starts_with("Ok(value) => assert!(value,")
            || line
                .trim_start()
                .starts_with("assert!(evaluate_safety(&state, &bounds, &storage),")
    });
    let (index, _) = safety.next().ok_or(R::Render)?;
    if safety.next().is_some() {
        return Err(R::Render);
    }
    let safety = u32::try_from(index + 1).map_err(|_| R::Render)?;
    let rows = rust
        .contents
        .lines()
        .enumerate()
        .filter(|(_, line)| line.trim_start().starts_with("kani::cover!("))
        .map(|(index, _)| u32::try_from(index + 1))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| R::Render)?;
    match rows.as_slice() {
        [ordinary, boundary] if constrained => Ok((safety, *ordinary, Some(*boundary))),
        [ordinary] if !constrained => Ok((safety, *ordinary, None)),
        _ => Err(R::Render),
    }
}
