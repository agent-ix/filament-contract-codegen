// SPDX-License-Identifier: AGPL-3.0-or-later

use std::{collections::BTreeMap, fmt::Write};

use filament_codegen_rule_function::{
    record_layout, union_layout, ResolvedAggregate, ResolvedUnion,
};
use fsl_semantics::check::ValueView;

use super::{
    json_string, refusal, rust_ident, rust_literal, rust_path, scalar_matches, scalar_type,
    ConcreteValue, FunctionRunError, InputValue,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct ValueAdapter {
    pub(super) rust_path: String,
    members: Members,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Members {
    Record(Vec<Field>),
    Union(BTreeMap<String, Variant>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Field {
    model: String,
    rust: String,
    rust_type: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Variant {
    rust: String,
    payload: Vec<String>,
}

impl ValueAdapter {
    pub(super) fn prepare(
        name: &str,
        view: Option<&ValueView>,
        record: Option<&ResolvedAggregate>,
        union: Option<&ResolvedUnion>,
    ) -> Result<Option<Self>, FunctionRunError> {
        let invalid = || {
            refusal(
                name,
                "checked value view has no matching finite Rust adapter",
            )
        };
        let invalid_member = |member: &str| {
            refusal(
                &format!("{name}.{member}"),
                "checked member has no matching finite Rust adapter",
            )
        };
        let (path, members) = match (record, union) {
            (Some(record), None) => {
                let fields =
                    record_layout(record, view).map_err(|error| invalid_member(&error.member))?;
                let fields = fields
                    .into_iter()
                    .map(|(model, field)| {
                        let rust =
                            rust_ident(&field.rust_name).ok_or_else(|| invalid_member(model))?;
                        if !scalar_type(&field.rust_type) {
                            return Err(invalid_member(model));
                        }
                        Ok(Field {
                            model: model.to_owned(),
                            rust,
                            rust_type: field.rust_type.clone(),
                        })
                    })
                    .collect::<Result<_, _>>()?;
                (&record.path, Members::Record(fields))
            }
            (None, Some(union)) => {
                let variants =
                    union_layout(union, view).map_err(|error| invalid_member(&error.member))?;
                let variants = variants
                    .into_iter()
                    .map(|(tag, variant)| {
                        let rust =
                            rust_ident(variant.rust_name).ok_or_else(|| invalid_member(tag))?;
                        if !variant.payload.iter().all(|ty| scalar_type(ty)) {
                            return Err(invalid_member(tag));
                        }
                        Ok((
                            tag.to_owned(),
                            Variant {
                                rust,
                                payload: variant.payload.to_vec(),
                            },
                        ))
                    })
                    .collect::<Result<_, _>>()?;
                (&union.path, Members::Union(variants))
            }
            (None, None) if !view.is_some_and(|view| !view.members.is_empty()) => return Ok(None),
            _ => return Err(invalid()),
        };
        let path = rust_path(path).ok_or_else(invalid)?;
        Ok(Some(Self {
            rust_path: format!("::replay_user_crate::{path}"),
            members,
        }))
    }

    pub(super) fn construct(
        &self,
        name: &str,
        value: &InputValue,
    ) -> Result<String, FunctionRunError> {
        match (&self.members, value) {
            (Members::Record(fields), InputValue::Record(input)) if fields.len() == input.len() => {
                let parts = fields
                    .iter()
                    .map(|field| {
                        let member = format!("{name}.{}", field.model);
                        let value = input.get(&field.model).ok_or_else(|| {
                            refusal(&member, "proof input is missing the record field")
                        })?;
                        let literal = rust_literal(&field.rust_type, value, &member)?;
                        Ok(format!("{}: {literal}", field.rust))
                    })
                    .collect::<Result<Vec<_>, FunctionRunError>>()?;
                Ok(format!("{} {{ {} }}", self.rust_path, parts.join(", ")))
            }
            (Members::Union(variants), InputValue::Union { tag, payload }) => {
                let variant = variants
                    .get(tag)
                    .ok_or_else(|| refusal(&format!("{name}.{tag}"), "unknown model union tag"))?;
                if payload.len() != variant.payload.len() {
                    return Err(refusal(
                        &format!("{name}.{tag}"),
                        "proof input has the wrong union payload arity",
                    ));
                }
                let rust = format!("{}::{}", self.rust_path, variant.rust);
                if payload.is_empty() {
                    return Ok(rust);
                }
                let parts = payload
                    .iter()
                    .zip(&variant.payload)
                    .enumerate()
                    .map(|(index, (value, ty))| {
                        rust_literal(ty, value, &format!("{name}.{tag}.{index}"))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(format!("{rust}({})", parts.join(", ")))
            }
            _ => Err(refusal(
                name,
                "proof input does not match the checked value layout",
            )),
        }
    }

    pub(super) fn observes(&self, value: &ConcreteValue) -> bool {
        match (&self.members, value) {
            (Members::Record(fields), ConcreteValue::Record(observed)) => {
                fields.len() == observed.len()
                    && fields.iter().zip(observed).all(|(field, observed)| {
                        field.model == observed.name
                            && field.rust_type == observed.rust_type
                            && scalar_matches(&observed.value, &field.rust_type)
                    })
            }
            (Members::Union(variants), ConcreteValue::Union { tag, payload }) => {
                variants.get(tag).is_some_and(|variant| {
                    variant.payload.len() == payload.len()
                        && variant
                            .payload
                            .iter()
                            .zip(payload)
                            .all(|(ty, value)| scalar_matches(value, ty))
                })
            }
            _ => false,
        }
    }

    pub(super) fn write_value(&self, output: &str, value: &str) -> String {
        match &self.members {
            Members::Record(fields) => {
                let mut source = push(output, r#"{"kind":"record","value":["#);
                for (index, field) in fields.iter().enumerate() {
                    if index != 0 {
                        source.push_str(&push(output, ","));
                    }
                    let expression = format!("{value}.{}", field.rust);
                    let body = write_scalar(output, &expression, &field.rust_type);
                    source.push_str(&write_named(output, &field.model, &field.rust_type, &body));
                }
                source.push_str(&push(output, "]}"));
                source
            }
            Members::Union(variants) => {
                let mut source = format!("match &{value} {{");
                for (tag, variant) in variants {
                    let mut pattern = format!("{}::{}", self.rust_path, variant.rust);
                    if !variant.payload.is_empty() {
                        let parts = (0..variant.payload.len())
                            .map(|index| format!("payload_{index}"))
                            .collect::<Vec<_>>();
                        let _ = write!(pattern, "({})", parts.join(", "));
                    }
                    let tag = json_string(tag);
                    let start = format!(r#"{{"kind":"union","value":{{"tag":{tag},"payload":["#);
                    let _ = write!(source, "{pattern} => {{ {}", push(output, &start));
                    for (index, ty) in variant.payload.iter().enumerate() {
                        if index != 0 {
                            source.push_str(&push(output, ","));
                        }
                        source.push_str(&write_scalar(output, &format!("payload_{index}"), ty));
                    }
                    let _ = write!(source, "{} }},", push(output, "]}}"));
                }
                source.push('}');
                source
            }
        }
    }
}

pub(super) fn write_named(output: &str, name: &str, ty: &str, body: &str) -> String {
    let prefix = format!(
        r#"{{"name":{},"rust_type":{},"value":"#,
        json_string(name),
        json_string(ty)
    );
    format!("{}{body}{}", push(output, &prefix), push(output, "}"))
}

pub(super) fn write_scalar(output: &str, expression: &str, ty: &str) -> String {
    let (kind, value) = match ty {
        "()" => ("unit", String::from(r#""""#)),
        "bool" => ("boolean", format!("&({expression}).to_string()")),
        _ => ("integer", format!("&({expression}).to_string()")),
    };
    format!("push_value(&mut {output}, {kind:?}, {value});")
}

fn push(output: &str, text: &str) -> String {
    format!("{output}.push_str({});", json_string(text))
}
