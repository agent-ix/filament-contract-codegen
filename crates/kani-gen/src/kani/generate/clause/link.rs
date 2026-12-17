//! Checked model domains and the shared Rust implementation link for a clause call.

use filament_codegen_rule_function::{IntegerRange, RangeFacts, ResolveCode};
use filament_contract_model::{CheckedMemberType, CheckedNodeId, CheckedPackageV2};
use ix_trace_rs::implements;

use super::{
    binding, expression, Init, KaniPrimitiveType, LetBinding, LetType, LoweredV2Clause,
    MachineScalar, StateRead, Statement, UnsupportedObligation, V2ClauseObligationClaim,
    V2ClauseStateField,
};
use crate::kani::{
    generate::rule_function::{
        check_declaring_object, check_receiver_object, crate_path, fits_width, link_error,
        RuleFunctionLink,
    },
    identity::ObligationKind,
};

pub(super) struct LinkedClause {
    pub(super) function: String,
    receiver: String,
    fields: Vec<Field>,
    parameters: Vec<(String, String)>,
}

struct Field {
    declaring: CheckedNodeId,
    model: String,
    rust: String,
    range: IntegerRange,
    width: Option<u32>,
}

fn refuse(code: ResolveCode, name: &str) -> UnsupportedObligation {
    UnsupportedObligation::RuleFunction {
        source: link_error(code, name),
    }
}

impl LoweredV2Clause {
    #[implements("FR-015-AC-174")]
    pub(in crate::kani::generate) fn bind_link(
        &mut self,
        package: &CheckedPackageV2,
        claim: &V2ClauseObligationClaim,
        link: Option<RuleFunctionLink<'_>>,
    ) -> Result<(), UnsupportedObligation> {
        if self.kind != ObligationKind::Postcondition {
            return Ok(());
        }
        let signature = self.result_postcondition.as_ref().ok_or_else(|| {
            refuse(
                ResolveCode::InvalidFunction,
                &super::super::outcome::node_label(&self.node_id).to_string(),
            )
        })?;
        let link = link.ok_or_else(|| refuse(ResolveCode::MissingBinding, &signature.operation))?;
        let model_fields = package
            .model_object_fields(&signature.context)
            .map_err(|_| refuse(ResolveCode::InvalidReceiver, &signature.operation))?;
        let mut facts = RangeFacts::default();
        for field in model_fields.fields() {
            if let Some(CheckedMemberType::IntRange { lower, upper }) = field.member_type() {
                let (Ok(lower), Ok(upper)) = (i64::try_from(*lower), i64::try_from(*upper)) else {
                    return Err(refuse(ResolveCode::InvalidDomain, field.name()));
                };
                facts
                    .fields
                    .insert(field.name().to_owned(), IntegerRange { lower, upper });
            }
        }
        for parameter in &signature.parameters {
            if let MachineScalar::Integer { minimum, maximum } = parameter.scalar {
                facts.parameters.insert(
                    parameter.name.clone(),
                    IntegerRange {
                        lower: minimum,
                        upper: maximum,
                    },
                );
            }
        }
        let wrap = |source| UnsupportedObligation::RuleFunction { source };
        let resolved = link
            .resolve_for_occurrence(package, &claim.record.occurrence, &facts)
            .map_err(wrap)?;
        check_declaring_object(package, &signature.declaring, &resolved).map_err(wrap)?;
        check_receiver_object(package, &signature.context, &resolved).map_err(wrap)?;
        if resolved.model_operation != signature.operation {
            return Err(refuse(
                ResolveCode::WrongSelection,
                &resolved.model_operation,
            ));
        }
        let receiver = crate_path(&resolved.receiver);
        if resolved.receiver_field_count != model_fields.fields().len() {
            return Err(refuse(ResolveCode::InvalidReceiver, &receiver));
        }
        let fields = model_fields
            .fields()
            .iter()
            .map(|field| {
                let rust = resolved
                    .fields
                    .iter()
                    .find(|rust| rust.model_name == field.name())
                    .ok_or_else(|| refuse(ResolveCode::InvalidField, field.name()))?;
                let range = match (field.member_type(), rust.rust_width, rust.model_range) {
                    (Some(CheckedMemberType::Boolean), None, _) if rust.rust_type == "bool" => {
                        IntegerRange { lower: 0, upper: 1 }
                    }
                    (Some(CheckedMemberType::IntRange { .. }), Some(width), Some(range))
                        if fits_width(range, width) =>
                    {
                        range
                    }
                    _ => return Err(refuse(ResolveCode::InvalidDomain, field.name())),
                };
                Ok(Field {
                    declaring: field.declaring_node_id().clone(),
                    model: field.name().to_owned(),
                    rust: rust.rust_name.clone(),
                    range,
                    width: rust.rust_width,
                })
            })
            .collect::<Result<Vec<_>, UnsupportedObligation>>()?;
        let mut ordered = resolved.parameters.iter().collect::<Vec<_>>();
        ordered.sort_by_key(|parameter| parameter.rust_position);
        if ordered.len() != signature.parameters.len() {
            return Err(refuse(ResolveCode::InvalidFunction, &signature.operation));
        }
        let parameters = ordered
            .into_iter()
            .map(|rust| {
                let parameter = signature
                    .parameters
                    .iter()
                    .find(|parameter| parameter.name == rust.model_name)
                    .ok_or_else(|| refuse(ResolveCode::InvalidFunction, &rust.model_name))?;
                let valid = match &parameter.scalar {
                    MachineScalar::Boolean => rust.rust_type == "bool",
                    MachineScalar::Integer { .. } => rust
                        .model_range
                        .zip(rust.rust_width)
                        .is_some_and(|(range, width)| fits_width(range, width)),
                    MachineScalar::Option { leaves } => {
                        let [leaf] = leaves.as_slice() else {
                            return Err(refuse(ResolveCode::InvalidDomain, &parameter.name));
                        };
                        leaf.path.is_empty()
                            && match rust.rust_type.as_str() {
                                "Option<bool>" => leaf.boolean,
                                rust => rust
                                    .strip_prefix("Option<i")
                                    .and_then(|tail| tail.strip_suffix('>'))
                                    .and_then(|width| width.parse::<u32>().ok())
                                    .zip(
                                        i64::try_from(leaf.lower)
                                            .ok()
                                            .zip(i64::try_from(leaf.upper).ok()),
                                    )
                                    .is_some_and(|(width, (lower, upper))| {
                                        !leaf.boolean
                                            && fits_width(IntegerRange { lower, upper }, width)
                                    }),
                            }
                    }
                };
                if !valid {
                    return Err(refuse(ResolveCode::InvalidDomain, &parameter.name));
                }
                Ok((parameter.name.clone(), rust.rust_type.clone()))
            })
            .collect::<Result<Vec<_>, UnsupportedObligation>>()?;
        match (&signature.result, resolved.return_type.as_deref()) {
            (None, None) | (Some(MachineScalar::Boolean), Some("bool")) => {}
            (Some(MachineScalar::Integer { .. }), Some("i8" | "i16" | "i32" | "i64" | "i128")) => {}
            _ => return Err(refuse(ResolveCode::InvalidFunction, &signature.operation)),
        }
        self.linked = Some(LinkedClause {
            function: crate_path(&resolved.function),
            receiver,
            fields,
            parameters,
        });
        Ok(())
    }

    pub(super) fn linked(&self) -> Result<&LinkedClause, UnsupportedObligation> {
        if let Some(refusal) = &self.link_refusal {
            return Err(refusal.clone());
        }
        self.linked.as_ref().ok_or_else(|| {
            refuse(
                ResolveCode::MissingBinding,
                &super::super::outcome::node_label(&self.node_id).to_string(),
            )
        })
    }
}

impl LinkedClause {
    pub(super) fn draw_fields(
        &self,
        body: &mut Vec<Statement>,
        reads: &[StateRead],
    ) -> Vec<V2ClauseStateField> {
        self.fields
            .iter()
            .enumerate()
            .map(|(index, field)| {
                let name = reads
                    .iter()
                    .find(|read| {
                        read.declaring_node_id == field.declaring && read.field_name == field.model
                    })
                    .map_or_else(|| format!("linked_field_{index}"), |read| read.pre.clone());
                body.push(Statement::Input {
                    name: name.clone(),
                    ty: KaniPrimitiveType::I64,
                    domain: (i128::from(field.range.lower), i128::from(field.range.upper)),
                    then: Vec::new(),
                });
                V2ClauseStateField {
                    declaring_node_id: field.declaring.clone(),
                    field_name: field.model.clone(),
                    identifier: name,
                    minimum: field.range.lower,
                    maximum: field.range.upper,
                }
            })
            .collect()
    }

    pub(super) fn init_receiver(
        &self,
        body: &mut Vec<Statement>,
        draws: &[V2ClauseStateField],
    ) -> Result<(), UnsupportedObligation> {
        let fields = self
            .fields
            .iter()
            .zip(draws)
            .map(|(field, draw)| {
                let value = &draw.identifier;
                let native = match field.width {
                    None => format!("{value} != 0"),
                    Some(64) => value.clone(),
                    Some(width) => format!("{value} as i{width}"),
                };
                format!("{}: {native}", field.rust)
            })
            .collect::<Vec<_>>()
            .join(", ");
        body.push(binding(
            "linked_state",
            Init::Expression(expression(format!("{} {{ {fields} }}", self.receiver))?),
            true,
        ));
        Ok(())
    }

    pub(super) fn call(
        &self,
        argument: impl Fn(&str) -> Option<String>,
    ) -> Result<String, UnsupportedObligation> {
        let mut arguments = vec!["&mut linked_state".to_owned()];
        for (model, rust_type) in &self.parameters {
            if let Some(payload) = rust_type
                .strip_prefix("Option<")
                .and_then(|tail| tail.strip_suffix('>'))
            {
                let value = cast_argument(format!("parameter_{model}_value_current"), payload);
                arguments.push(format!(
                    "parameter_{model}_present_current.then_some({value})"
                ));
                continue;
            }
            let name =
                argument(model).ok_or_else(|| refuse(ResolveCode::InvalidFunction, model))?;
            arguments.push(cast_argument(name, rust_type));
        }
        Ok(format!("{}({})", self.function, arguments.join(", ")))
    }

    pub(super) fn post_fields(
        &self,
        body: &mut Vec<Statement>,
        reads: &[StateRead],
    ) -> Result<(), UnsupportedObligation> {
        for field in &self.fields {
            if field.width.is_none() {
                continue;
            }
            let value = format!("i128::from(linked_state.{})", field.rust);
            body.push(Statement::ProducedResultDomainAssert {
                condition: expression(format!(
                    "{value} >= {}_i128 && {value} <= {}_i128",
                    field.range.lower, field.range.upper
                ))?,
                message: "the produced V2 state field lies in its admitted domain".to_owned(),
            });
            if let Some(read) = reads.iter().find(|read| {
                read.declaring_node_id == field.declaring && read.field_name == field.model
            }) {
                body.push(Statement::Let(LetBinding {
                    name: read.post.clone(),
                    ty: Some(LetType::I64),
                    mutable: false,
                    init: Init::Expression(expression(format!("{value} as i64"))?),
                }));
            }
        }
        Ok(())
    }
}

fn cast_argument(name: String, rust_type: &str) -> String {
    match rust_type {
        "bool" | "i64" => name,
        _ => format!("{name} as {rust_type}"),
    }
}
