//! Checked model domains and the shared Rust implementation link for a clause call.

use filament_codegen_rule_function::{
    AggregatePassing, IntegerRange, RangeFacts, ResolveCode, ResolveError, ResolvedAggregate,
    ResolvedPreservationFunction,
};
use filament_contract_model::{
    CheckedMemberType, CheckedMemberTypeView, CheckedModelFieldReadError,
    CheckedNativeTraversalBudget, CheckedNodeId, CheckedPackageV2, NativeJoinBudget,
    NativeJoinLocus, NativeJoinLocusSource,
};
use filament_exact::Cancel;
use ix_trace_rs::implements;

use super::invariant::{self, Budget, InvariantFacts, InvariantField, LinkedInvariant};
use super::union::{self, NominalUnion};
use super::{
    binding, expression, Init, KaniPrimitiveType, LetBinding, LetType, LoweredV2Clause,
    MachineScalar, ResultPostcondition, ScalarObligationArgument, StateRead, Statement,
    UnsupportedObligation, V2ClauseObligationClaim, V2ClauseStateField,
};
use crate::kani::identity::{SymbolicBounds, V2ClauseArgumentGroup, V2ClauseOptionLeaf};
use crate::kani::{
    generate::outcome::{TypeInvariantAttribution, TypeInvariantRefusal, TypeInvariantSlot},
    generate::rule_function::{
        check_declaring_object, check_receiver_object, crate_path, fits_width, link_error,
        RuleFunctionLink,
    },
    identity::{InvariantPreservationInput, KaniAssumption, ObligationKind},
};

pub(super) struct LinkedClause {
    pub(super) function: String,
    pub(super) fallible: bool,
    pub(super) resolved: std::sync::Arc<ResolvedPreservationFunction>,
    receiver: String,
    fields: Vec<Field>,
    parameters: Vec<Parameter>,
    result: Option<Aggregate>,
    result_union: Option<NominalUnion>,
    argument_invariants: Vec<ArgumentInvariants>,
    receiver_invariants: Vec<LinkedInvariant>,
    result_invariants: Vec<LinkedInvariant>,
    argument_groups: Vec<V2ClauseArgumentGroup>,
}

struct ArgumentInvariants {
    forms: Vec<LinkedInvariant>,
    mutable: bool,
}

struct Parameter {
    model: String,
    checked_position: usize,
    rust_type: String,
    aggregate: Option<Aggregate>,
    optional_record: Option<Aggregate>,
    optional_tuple: bool,
    union: Option<NominalUnion>,
}

struct Aggregate {
    path: String,
    passing: AggregatePassing,
    fields: Vec<Field>,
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
    #[implements("FR-015-AC-174", "FR-015-AC-178", "FR-054-AC-8")]
    pub(in crate::kani::generate) fn bind_link_with_budget(
        &mut self,
        package: &CheckedPackageV2,
        claim: &V2ClauseObligationClaim,
        link: Option<RuleFunctionLink<'_>>,
        budget: &mut NativeJoinBudget,
        cancel: &Cancel,
    ) -> Result<(), UnsupportedObligation> {
        let linked_precondition = self.kind == ObligationKind::Precondition
            && self.result_postcondition.is_some()
            && link.is_some();
        if self.kind != ObligationKind::Postcondition && !linked_precondition {
            return Ok(());
        }
        let budget = &mut CheckedNativeTraversalBudget::new(budget, cancel);
        let signature = self.result_postcondition.as_ref().ok_or_else(|| {
            refuse(
                ResolveCode::InvalidFunction,
                &super::super::outcome::node_label(&self.node_id).to_string(),
            )
        })?;
        let link = link.ok_or_else(|| refuse(ResolveCode::MissingBinding, &signature.operation))?;
        self.linked = Some(LinkedClause::bind(
            package,
            signature,
            (&self.argument_groups, self.result_union.as_ref()),
            budget,
            |facts| {
                link.resolve_for_occurrence(package, &claim.record.occurrence, facts)
                    .map(|function| ResolvedPreservationFunction {
                        function,
                        error_type: None,
                    })
            },
        )?);
        Ok(())
    }
}

impl LinkedClause {
    pub(super) fn bind(
        package: &CheckedPackageV2,
        signature: &ResultPostcondition,
        (union_parameters, union_result): (
            &[V2ClauseArgumentGroup],
            Option<&V2ClauseArgumentGroup>,
        ),
        budget: &mut Budget<'_>,
        resolve: impl FnOnce(&RangeFacts) -> Result<ResolvedPreservationFunction, ResolveError>,
    ) -> Result<Self, UnsupportedObligation> {
        let invariant_refused = |reason| UnsupportedObligation::TypeInvariant {
            operation: signature.operation.clone(),
            reason,
        };
        let invariant_facts = InvariantFacts::read(package, budget).map_err(invariant_refused)?;
        let model_fields = package
            .model_object_fields(&signature.context)
            .map_err(|_| refuse(ResolveCode::InvalidReceiver, &signature.operation))?;
        let mut facts = RangeFacts {
            nominal_union_abi: !union_parameters.is_empty() || union_result.is_some(),
            ..Default::default()
        };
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
        let selection = match resolve(&facts) {
            Ok(resolved) => resolved,
            Err(source) => {
                let refused_slot = match source.code {
                    ResolveCode::UnsupportedParameterAbi => signature
                        .parameters
                        .iter()
                        .find(|parameter| parameter.name == source.element)
                        .map(|parameter| {
                            (
                                &parameter.scalar,
                                TypeInvariantSlot::Argument(parameter.name.clone()),
                            )
                        }),
                    ResolveCode::UnsupportedResultAbi => signature
                        .result
                        .as_ref()
                        .map(|result| (result, TypeInvariantSlot::Result)),
                    _ => None,
                };
                if let Some((MachineScalar::Aggregate { declaration, .. }, slot)) = refused_slot {
                    invariant_facts
                        .for_slot(declaration, slot, None, budget)
                        .map_err(invariant_refused)?;
                }
                return Err(wrap(source));
            }
        };
        let resolved = &selection.function;
        check_declaring_object(package, &signature.declaring, resolved).map_err(wrap)?;
        check_receiver_object(package, &signature.context, resolved).map_err(wrap)?;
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
        if ordered.len() != signature.parameters.len()
            || ordered
                .iter()
                .enumerate()
                .any(|(position, parameter)| parameter.rust_position != position)
        {
            return Err(refuse(ResolveCode::InvalidFunction, &signature.operation));
        }
        let parameters = ordered
            .into_iter()
            .map(|rust| {
                let (slot, parameter) = signature
                    .parameters
                    .iter()
                    .enumerate()
                    .find(|(_, parameter)| parameter.name == rust.model_name)
                    .ok_or_else(|| refuse(ResolveCode::InvalidFunction, &rust.model_name))?;
                let union_group = union_parameters.iter().find(|group| {
                    matches!(group, V2ClauseArgumentGroup::Union {
                        parameter_node_id: Some(id), parameter_slot: Some(checked_slot), ..
                    } if Some(id) == parameter.node_id.as_ref() && *checked_slot == slot)
                });
                let union = match (union_group, rust.union.as_ref()) {
                    (Some(group), Some(rust_union)) => {
                        Some(NominalUnion::bind(group, rust_union).ok_or_else(|| {
                            refuse(ResolveCode::UnsupportedParameterAbi, &parameter.name)
                        })?)
                    }
                    (None, None) => None,
                    _ => {
                        return Err(refuse(
                            ResolveCode::UnsupportedParameterAbi,
                            &parameter.name,
                        ));
                    }
                };
                let aggregate = match &parameter.scalar {
                    MachineScalar::Aggregate {
                        declaration,
                        reference,
                    } => {
                        let slot = TypeInvariantSlot::Argument(parameter.name.clone());
                        link_aggregate(
                            package,
                            declaration,
                            *reference,
                            rust.aggregate.as_ref(),
                            &invariant_facts,
                            slot,
                            budget,
                        )
                        .map_err(invariant_refused)?
                    }
                    _ => None,
                };
                let optional_record = match &parameter.scalar {
                    MachineScalar::Option {
                        record: Some(declaration),
                        ..
                    } => {
                        let slot = TypeInvariantSlot::Argument(parameter.name.clone());
                        invariant_facts
                            .for_slot(declaration, slot.clone(), None, budget)
                            .map_err(invariant_refused)?;
                        link_aggregate(
                            package,
                            declaration,
                            false,
                            rust.aggregate.as_ref(),
                            &invariant_facts,
                            slot,
                            budget,
                        )
                        .map_err(invariant_refused)?
                    }
                    _ => None,
                };
                let optional_tuple = matches!(
                    &parameter.scalar,
                    MachineScalar::Option { tuple: Some(_), .. }
                );
                let valid = match &parameter.scalar {
                    MachineScalar::Aggregate { .. } => aggregate.is_some(),
                    MachineScalar::Boolean => rust.rust_type == "bool",
                    MachineScalar::Integer { .. } if parameter.union.is_some() => {
                        union.is_some() || rust.rust_type == "i64"
                    }
                    MachineScalar::Integer { .. } => rust
                        .model_range
                        .zip(rust.rust_width)
                        .is_some_and(|(range, width)| fits_width(range, width)),
                    MachineScalar::Option {
                        record: Some(_), ..
                    } => optional_record.is_some() && rust.rust_type.starts_with("Option<"),
                    MachineScalar::Option {
                        leaves,
                        tuple: Some(_),
                        ..
                    } => option_tuple_types(&rust.rust_type).is_some_and(|types| {
                        types.len() == leaves.len()
                            && leaves.iter().zip(types).all(|(leaf, ty)| {
                                if leaf.boolean {
                                    ty == "bool"
                                } else {
                                    ty.strip_prefix('i')
                                        .and_then(|width| width.parse::<u32>().ok())
                                        .is_some_and(|width| {
                                            i64::try_from(leaf.lower)
                                                .ok()
                                                .zip(i64::try_from(leaf.upper).ok())
                                                .is_some_and(|(lower, upper)| {
                                                    fits_width(IntegerRange { lower, upper }, width)
                                                })
                                        })
                                }
                            })
                    }),
                    MachineScalar::Option {
                        leaves,
                        record: None,
                        tuple: None,
                        ..
                    } => {
                        let [leaf] = leaves.as_ref() else {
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
                    MachineScalar::Union { .. } => false,
                };
                if !valid {
                    return Err(refuse(ResolveCode::InvalidDomain, &parameter.name));
                }
                Ok(Parameter {
                    model: parameter.name.clone(),
                    checked_position: slot,
                    rust_type: rust.rust_type.clone(),
                    aggregate,
                    optional_record,
                    optional_tuple,
                    union,
                })
            })
            .collect::<Result<Vec<_>, UnsupportedObligation>>()?;
        let result_union = match (union_result, resolved.return_union.as_ref()) {
            (Some(group), Some(rust_union)) if selection.error_type.is_none() => {
                Some(NominalUnion::bind(group, rust_union).ok_or_else(|| {
                    refuse(ResolveCode::UnsupportedResultAbi, &signature.operation)
                })?)
            }
            (None, None) => None,
            _ => {
                return Err(refuse(
                    ResolveCode::UnsupportedResultAbi,
                    &signature.operation,
                ));
            }
        };
        let result = match (&signature.abi_result, resolved.return_type.as_deref()) {
            (None, None) | (Some(MachineScalar::Boolean), Some("bool")) => None,
            (Some(MachineScalar::Integer { .. }), Some("i8" | "i16" | "i32" | "i64" | "i128")) => {
                None
            }
            (Some(MachineScalar::Union { .. }), Some(_)) if result_union.is_some() => None,
            (
                Some(MachineScalar::Aggregate {
                    declaration,
                    reference,
                }),
                _,
            ) => {
                let result = link_aggregate(
                    package,
                    declaration,
                    *reference,
                    resolved.return_aggregate.as_ref(),
                    &invariant_facts,
                    TypeInvariantSlot::Result,
                    budget,
                )
                .map_err(invariant_refused)?;
                if result.is_none() {
                    return Err(refuse(ResolveCode::InvalidDomain, &signature.operation));
                }
                result
            }
            _ => return Err(refuse(ResolveCode::InvalidFunction, &signature.operation)),
        };
        let mut argument_invariants = Vec::new();
        let mut result_invariants = Vec::new();
        let select = |target, slot, fields: &[Field], value: &str, budget: &mut Budget<'_>| {
            if invariant_facts.is_empty() {
                return Ok(Vec::new());
            }
            let fields = invariant_fields(fields, value, budget).map_err(invariant_refused)?;
            invariant_facts
                .for_slot(target, slot, Some(&fields), budget)
                .map_err(invariant_refused)
        };
        let receiver_invariants = select(
            &signature.context,
            TypeInvariantSlot::Receiver,
            &fields,
            "linked_state",
            budget,
        )?;
        for invariant in &receiver_invariants {
            invariant
                .fund_rendering(budget, 2, true)
                .map_err(invariant_refused)?;
        }
        for (index, parameter) in parameters.iter().enumerate() {
            let Some(aggregate) = &parameter.aggregate else {
                continue;
            };
            let declaration = signature
                .parameters
                .iter()
                .find_map(|candidate| match &candidate.scalar {
                    MachineScalar::Aggregate { declaration, .. }
                        if candidate.name == parameter.model =>
                    {
                        Some(declaration)
                    }
                    _ => None,
                })
                .ok_or_else(|| refuse(ResolveCode::InvalidFunction, &parameter.model))?;
            let value = format!("linked_argument_{index}");
            let slot = TypeInvariantSlot::Argument(parameter.model.clone());
            let mutable = aggregate.passing == AggregatePassing::Mutable;
            let forms = select(declaration, slot, &aggregate.fields, &value, budget)?;
            for invariant in &forms {
                invariant
                    .fund_rendering(budget, 1 + usize::from(mutable), mutable)
                    .map_err(invariant_refused)?;
            }
            argument_invariants.push(ArgumentInvariants { forms, mutable });
        }
        if let (Some(aggregate), Some(MachineScalar::Aggregate { declaration, .. })) =
            (&result, &signature.result)
        {
            result_invariants = select(
                declaration,
                TypeInvariantSlot::Result,
                &aggregate.fields,
                "subject_result",
                budget,
            )?;
            for invariant in &result_invariants {
                invariant
                    .fund_rendering(budget, 1, true)
                    .map_err(invariant_refused)?;
            }
        }
        let argument_groups = signature
            .parameters
            .iter()
            .map(|parameter| {
                let name = &parameter.name;
                let linked = parameters
                    .iter()
                    .find(|linked| &linked.model == name)
                    .ok_or_else(|| refuse(ResolveCode::InvalidFunction, name))?;
                if let Some((declaration, members)) = &parameter.union {
                    if let Some(group) = union_parameters.iter().find(|group| {
                        matches!(group, V2ClauseArgumentGroup::Union { parameter, .. } if parameter == name)
                    }) {
                        return Ok(Some(group.clone()));
                    }
                    let declaration = package
                        .structural_key(declaration)
                        .ok_or_else(|| refuse(ResolveCode::InvalidDomain, name))?
                        .clone();
                    return Ok(Some(V2ClauseArgumentGroup::Union {
                        parameter: name.clone(),
                        draw: format!("parameter_{name}_current"),
                        declaration,
                        members: members.clone(),
                        parameter_node_id: None,
                        parameter_slot: None,
                        payloads: None,
                    }));
                }
                let MachineScalar::Option {
                    leaves,
                    record,
                    tuple,
                } = &parameter.scalar
                else {
                    return Ok(None);
                };
                let presence = format!("parameter_{name}_present_current");
                let by_path = |path: &str| -> Result<V2ClauseOptionLeaf, UnsupportedObligation> {
                    let refused = || refuse(ResolveCode::InvalidDomain, name);
                    let leaf = leaves
                        .iter()
                        .find(|leaf| leaf.path == path)
                        .ok_or_else(refused)?;
                    let domain = if leaf.boolean {
                        SymbolicBounds::Boolean
                    } else {
                        SymbolicBounds::Integer {
                            minimum: i64::try_from(leaf.lower).map_err(|_| refused())?,
                            maximum: i64::try_from(leaf.upper).map_err(|_| refused())?,
                        }
                    };
                    let draw = if path.is_empty() {
                        format!("parameter_{name}_value_current")
                    } else {
                        format!("parameter_{name}_value_{path}_current")
                    };
                    Ok(V2ClauseOptionLeaf {
                        path: path.to_owned(),
                        draw,
                        domain,
                    })
                };
                let (record, tuple, payload) = match (record, tuple, &linked.optional_record) {
                    (None, None, None) => (None, None, vec![by_path("")?]),
                    (Some(record), None, Some(linked)) => {
                        let record = package
                            .structural_key(record)
                            .ok_or_else(|| refuse(ResolveCode::InvalidDomain, name))?
                            .clone();
                        let payload = linked
                            .fields
                            .iter()
                            .map(|field| by_path(&field.model))
                            .collect::<Result<Vec<_>, _>>()?;
                        (Some(record), None, payload)
                    }
                    (None, Some(tuple), None) => {
                        let tuple = package
                            .structural_key(tuple)
                            .ok_or_else(|| refuse(ResolveCode::InvalidDomain, name))?
                            .clone();
                        let payload = leaves
                            .iter()
                            .map(|leaf| by_path(&leaf.path))
                            .collect::<Result<Vec<_>, _>>()?;
                        (None, Some(tuple), payload)
                    }
                    _ => return Err(refuse(ResolveCode::InvalidDomain, name)),
                };
                Ok(Some(V2ClauseArgumentGroup::Option {
                    parameter: name.clone(),
                    presence,
                    record,
                    tuple,
                    payload,
                    canonical_absent: true,
                }))
            })
            .collect::<Result<Vec<_>, UnsupportedObligation>>()?
            .into_iter()
            .flatten()
            .collect();
        Ok(Self {
            function: crate_path(&resolved.function),
            fallible: selection.error_type.is_some(),
            receiver,
            fields,
            parameters,
            result,
            result_union,
            argument_invariants,
            receiver_invariants,
            result_invariants,
            argument_groups,
            resolved: std::sync::Arc::new(selection),
        })
    }
}

impl LoweredV2Clause {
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
    #[implements("FR-054-AC-18", "FR-025-AC-19")]
    pub(super) fn argument_metadata(
        &self,
        body: &[Statement],
    ) -> (Vec<V2ClauseArgumentGroup>, Vec<String>) {
        if self.argument_groups.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let booleans = body
            .iter()
            .filter_map(|statement| match statement {
                Statement::Input {
                    name,
                    ty: KaniPrimitiveType::Boolean,
                    ..
                }
                | Statement::BoundInput {
                    name,
                    ty: KaniPrimitiveType::Boolean,
                    ..
                } => Some(name.clone()),
                Statement::BoundConditionalInput {
                    name,
                    ty: KaniPrimitiveType::Boolean,
                    ..
                } => Some(name.clone()),
                _ => None,
            })
            .collect();
        (self.argument_groups.clone(), booleans)
    }

    pub(super) fn draw_union_argument(
        &self,
        name: &str,
        body: &mut Vec<Statement>,
        arguments: &mut Vec<ScalarObligationArgument>,
    ) -> Result<bool, UnsupportedObligation> {
        let group = self.argument_groups.iter().find(|group| {
            matches!(group, V2ClauseArgumentGroup::Union { parameter, payloads: Some(_), .. } if parameter == name)
        });
        if let Some(group) = group {
            union::draw_argument(group, body, arguments)?;
        }
        Ok(group.is_some())
    }

    pub(super) fn draw_option_argument(
        &self,
        name: &str,
        body: &mut Vec<Statement>,
        arguments: &mut Vec<ScalarObligationArgument>,
    ) -> Result<bool, UnsupportedObligation> {
        let Some(V2ClauseArgumentGroup::Option { presence, payload, .. }) = self
            .argument_groups
            .iter()
            .find(|group| matches!(group, V2ClauseArgumentGroup::Option { parameter, .. } if parameter == name))
        else {
            return Ok(false);
        };
        let position = self
            .parameters
            .iter()
            .find(|parameter| parameter.model == name)
            .map(|parameter| parameter.checked_position)
            .ok_or(UnsupportedObligation::RenderFailed)?;
        body.push(Statement::Input {
            name: presence.clone(),
            ty: KaniPrimitiveType::Boolean,
            domain: (0, 1),
            then: Vec::new(),
        });
        for leaf in payload {
            match leaf.domain {
                crate::kani::identity::SymbolicBounds::Boolean => {
                    body.push(Statement::BoundConditionalInput {
                        name: leaf.draw.clone(),
                        ty: KaniPrimitiveType::Boolean,
                        domain: (0, 1),
                        condition: expression(presence.clone())?,
                        assumption: None,
                    })
                }
                crate::kani::identity::SymbolicBounds::Integer { minimum, maximum } => {
                    body.push(Statement::BoundConditionalInput {
                        name: leaf.draw.clone(),
                        ty: KaniPrimitiveType::I64,
                        domain: (i128::from(minimum), i128::from(maximum)),
                        condition: expression(presence.clone())?,
                        assumption: Some(KaniAssumption::EffectiveRange {
                            operation_identity: self.resolved.function.model_operation.clone(),
                            parameter_ordinal: Some(u32::try_from(position).map_err(|_| {
                                UnsupportedObligation::TypeInvariant {
                                    operation: self.resolved.function.model_operation.clone(),
                                    reason: TypeInvariantRefusal::Provenance,
                                }
                            })?),
                            declaring_node_id: None,
                            member_path: leaf.path.split('.').map(str::to_owned).collect(),
                            lower: minimum,
                            upper: maximum,
                        }),
                    });
                    arguments.push(ScalarObligationArgument {
                        identifier: leaf.draw.clone(),
                        minimum,
                        maximum,
                    });
                }
                crate::kani::identity::SymbolicBounds::Sequence { .. } => {
                    return Err(UnsupportedObligation::RenderFailed);
                }
            }
        }
        Ok(true)
    }

    pub(super) fn bind_union_result(
        &self,
        body: &mut Vec<Statement>,
    ) -> Result<(), UnsupportedObligation> {
        if let Some(result) = &self.result_union {
            result.bind_result(body)?;
        }
        Ok(())
    }

    #[implements("FR-015-AC-180")]
    pub(super) fn record(
        &self,
        module: &str,
        identity: &super::V2ClauseObligationIdentity,
        rust: &crate::core::artifact::Artifact,
    ) -> Result<crate::core::artifact::Artifact, UnsupportedObligation> {
        #[derive(serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        struct LinkedIdentity<'a> {
            #[serde(flatten)]
            clause: &'a super::V2ClauseObligationIdentity,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            assumed_type_invariants: Vec<&'a TypeInvariantAttribution>,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            asserted_type_invariants: Vec<&'a TypeInvariantAttribution>,
        }
        super::record(
            module,
            &LinkedIdentity {
                clause: identity,
                assumed_type_invariants: self
                    .input_invariants()
                    .map(|invariant| &invariant.attribution)
                    .collect(),
                asserted_type_invariants: self
                    .output_invariants()
                    .map(|invariant| &invariant.attribution)
                    .collect(),
            },
            rust,
        )
    }

    #[implements("FR-015-AC-179")]
    pub(super) fn assume_type_invariants(
        &self,
        body: &mut Vec<Statement>,
        arguments: &mut Vec<ScalarObligationArgument>,
    ) -> Result<(), UnsupportedObligation> {
        for (index, parameter) in self.parameters.iter().enumerate() {
            let Some(aggregate) = &parameter.aggregate else {
                continue;
            };
            let prefix = format!("linked_argument_{index}");
            let mut members = Vec::new();
            for (field_index, field) in aggregate.fields.iter().enumerate() {
                let name = format!("{prefix}_field_{field_index}");
                let domain = (field.range.lower.into(), field.range.upper.into());
                body.push(Statement::BoundInput {
                    name: name.clone(),
                    ty: if field.width.is_some() {
                        KaniPrimitiveType::I64
                    } else {
                        KaniPrimitiveType::Boolean
                    },
                    domain,
                    then: Vec::new(),
                    assumption: KaniAssumption::EffectiveRange {
                        operation_identity: self.resolved.function.model_operation.clone(),
                        parameter_ordinal: Some(
                            u32::try_from(parameter.checked_position).map_err(|_| {
                                UnsupportedObligation::TypeInvariant {
                                    operation: self.resolved.function.model_operation.clone(),
                                    reason: TypeInvariantRefusal::Provenance,
                                }
                            })?,
                        ),
                        declaring_node_id: None,
                        member_path: vec![field.model.clone()],
                        lower: field.range.lower,
                        upper: field.range.upper,
                    },
                });
                let value = field.width.map_or_else(
                    || name.clone(),
                    |width| cast_argument(name.clone(), &format!("i{width}")),
                );
                members.push(format!("{}: {value}", field.rust));
                arguments.push(ScalarObligationArgument {
                    identifier: name,
                    minimum: field.range.lower,
                    maximum: field.range.upper,
                });
            }
            body.push(binding(
                &prefix,
                Init::Expression(expression(format!(
                    "{} {{ {} }}",
                    aggregate.path,
                    members.join(", ")
                ))?),
                aggregate.passing == AggregatePassing::Mutable,
            ));
        }
        for invariant in self.input_invariants() {
            let parameter_ordinal = match &invariant.attribution.slot {
                TypeInvariantSlot::Receiver => None,
                TypeInvariantSlot::Argument(name) => Some(
                    u32::try_from(
                        self.parameters
                            .iter()
                            .find(|parameter| &parameter.model == name)
                            .map(|parameter| parameter.checked_position)
                            .ok_or_else(|| UnsupportedObligation::TypeInvariant {
                                operation: self.resolved.function.model_operation.clone(),
                                reason: TypeInvariantRefusal::Unsupported(Box::new(
                                    invariant.attribution.clone(),
                                )),
                            })?,
                    )
                    .map_err(|_| UnsupportedObligation::TypeInvariant {
                        operation: self.resolved.function.model_operation.clone(),
                        reason: TypeInvariantRefusal::Unsupported(Box::new(
                            invariant.attribution.clone(),
                        )),
                    })?,
                ),
                TypeInvariantSlot::Result => {
                    return Err(UnsupportedObligation::TypeInvariant {
                        operation: self.resolved.function.model_operation.clone(),
                        reason: TypeInvariantRefusal::Unsupported(Box::new(
                            invariant.attribution.clone(),
                        )),
                    });
                }
            };
            body.push(Statement::BoundAssume {
                condition: expression(&invariant.condition)?,
                assumption: KaniAssumption::TypeInvariant {
                    operation_identity: self.resolved.function.model_operation.clone(),
                    occurrence: invariant.occurrence.clone(),
                    parameter_ordinal,
                    member_path: Vec::new(),
                    object: matches!(&invariant.attribution.slot, TypeInvariantSlot::Receiver)
                        .then_some(crate::kani::identity::InvariantPreservationObject::Receiver),
                },
            });
        }
        Ok(())
    }

    #[implements("FR-015-AC-179", "FR-015-AC-180")]
    pub(super) fn assert_type_invariants(
        &self,
        body: &mut Vec<Statement>,
    ) -> Result<(), UnsupportedObligation> {
        if self.has_type_invariants() {
            body.push(binding(
                "linked_operation_reached",
                Init::Expression(expression("true")?),
                false,
            ));
        }
        if let Some(result) = &self.result {
            result.assert_domains(body, "subject_result", self.fallible)?;
        }
        for (index, parameter) in self.parameters.iter().enumerate() {
            if let Some(aggregate) = &parameter.aggregate {
                if aggregate.passing == AggregatePassing::Mutable {
                    aggregate.assert_domains(body, &format!("linked_argument_{index}"), false)?;
                }
            }
        }
        for invariant in self.output_invariants() {
            body.push(Statement::ProducedResultDomainAssert {
                condition: expression(
                    if invariant.attribution.slot == TypeInvariantSlot::Result {
                        self.result_predicate(&invariant.condition)
                    } else {
                        invariant.condition.clone()
                    },
                )?,
                message: invariant.message(),
            });
        }
        Ok(())
    }

    pub(super) fn assume_receiver_type_invariants(
        &self,
        body: &mut Vec<Statement>,
        object: crate::kani::identity::InvariantPreservationObject,
    ) -> Result<(), UnsupportedObligation> {
        for invariant in &self.receiver_invariants {
            body.push(Statement::BoundAssume {
                condition: expression(&invariant.condition)?,
                assumption: KaniAssumption::TypeInvariant {
                    operation_identity: self.resolved.function.model_operation.clone(),
                    occurrence: invariant.occurrence.clone(),
                    parameter_ordinal: None,
                    member_path: Vec::new(),
                    object: Some(object),
                },
            });
        }
        Ok(())
    }

    pub(super) fn has_type_invariants(&self) -> bool {
        !self.receiver_invariants.is_empty()
            || !self.result_invariants.is_empty()
            || self
                .argument_invariants
                .iter()
                .any(|argument| !argument.forms.is_empty())
    }

    pub(super) fn result_predicate(&self, condition: &str) -> String {
        result_predicate(condition, self.fallible)
    }

    #[implements("FR-196-AC-8")]
    pub(super) fn field_access(
        &self,
        object: &str,
        declaring: &CheckedNodeId,
        name: &str,
        boolean: bool,
    ) -> Option<String> {
        let field = self.fields.iter().find(|field| {
            &field.declaring == declaring && field.model == name && field.width.is_none() == boolean
        })?;
        Some(format!("{object}.{}", field.rust))
    }

    #[implements("FR-015-AC-179", "FR-196-AC-8")]
    pub(super) fn assume_receiver_type_invariants_for(
        &self,
        body: &mut Vec<Statement>,
        object: &str,
        budget: &mut Budget<'_>,
    ) -> Result<(), UnsupportedObligation> {
        for invariant in &self.receiver_invariants {
            invariant.fund_rebinding_scan(budget).map_err(|reason| {
                UnsupportedObligation::TypeInvariant {
                    operation: self.resolved.function.model_operation.clone(),
                    reason,
                }
            })?;
            let condition_bytes = linked_state_rebound_len(&invariant.condition, object);
            invariant
                .fund_additional_rendering(budget, condition_bytes)
                .map_err(|reason| UnsupportedObligation::TypeInvariant {
                    operation: self.resolved.function.model_operation.clone(),
                    reason,
                })?;
            let condition = rebind_linked_state_root(&invariant.condition, object);
            body.push(Statement::BoundAssume {
                condition: expression(condition)?,
                assumption: KaniAssumption::TypeInvariant {
                    operation_identity: self.resolved.function.model_operation.clone(),
                    occurrence: invariant.occurrence.clone(),
                    parameter_ordinal: None,
                    member_path: Vec::new(),
                    object: Some(crate::kani::identity::InvariantPreservationObject::Other),
                },
            });
        }
        Ok(())
    }

    pub(super) fn preservation_input_fields(&self) -> Vec<InvariantPreservationInput> {
        self.preservation_input_fields_for(
            crate::kani::identity::InvariantPreservationObject::Receiver,
        )
    }

    #[implements("FR-196-AC-8")]
    pub(super) fn preservation_input_fields_for(
        &self,
        object: crate::kani::identity::InvariantPreservationObject,
    ) -> Vec<InvariantPreservationInput> {
        self.fields
            .iter()
            .map(|field| InvariantPreservationInput {
                name: field.model.clone(),
                field: None,
                receiver: object == crate::kani::identity::InvariantPreservationObject::Receiver,
                object: Some(object),
                primitive: KaniPrimitiveType::I64,
                boolean: field.width.is_none(),
                bounds: (field.range.lower, field.range.upper),
            })
            .collect()
    }

    pub(super) fn preservation_aggregate_inputs(
        &self,
    ) -> impl Iterator<Item = InvariantPreservationInput> + '_ {
        self.parameters.iter().flat_map(|parameter| {
            parameter
                .aggregate
                .iter()
                .flat_map(|aggregate| &aggregate.fields)
                .map(|field| {
                    let boolean = field.width.is_none();
                    InvariantPreservationInput {
                        name: parameter.model.clone(),
                        field: Some(field.model.clone()),
                        receiver: false,
                        object: None,
                        primitive: if boolean {
                            KaniPrimitiveType::Boolean
                        } else {
                            KaniPrimitiveType::I64
                        },
                        boolean,
                        bounds: (field.range.lower, field.range.upper),
                    }
                })
        })
    }

    fn input_invariants(&self) -> impl Iterator<Item = &LinkedInvariant> {
        self.receiver_invariants
            .iter()
            .chain(self.argument_invariants.iter().flat_map(|arg| &arg.forms))
    }

    fn output_invariants(&self) -> impl Iterator<Item = &LinkedInvariant> {
        self.receiver_invariants
            .iter()
            .chain(&self.result_invariants)
            .chain(
                self.argument_invariants
                    .iter()
                    .filter(|arg| arg.mutable)
                    .flat_map(|arg| &arg.forms),
            )
    }

    pub(super) fn draw_fields(
        &self,
        body: &mut Vec<Statement>,
        reads: &[StateRead],
    ) -> Vec<V2ClauseStateField> {
        self.draw_fields_with_prefix(body, reads, "linked_field")
    }

    #[implements("FR-196-AC-8")]
    pub(super) fn draw_fields_with_prefix(
        &self,
        body: &mut Vec<Statement>,
        reads: &[StateRead],
        prefix: &str,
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
                    .map_or_else(|| format!("{prefix}_{index}"), |read| read.pre.clone());
                body.push(Statement::BoundInput {
                    name: name.clone(),
                    ty: KaniPrimitiveType::I64,
                    domain: (i128::from(field.range.lower), i128::from(field.range.upper)),
                    then: Vec::new(),
                    assumption: KaniAssumption::EffectiveRange {
                        operation_identity: self.resolved.function.model_operation.clone(),
                        parameter_ordinal: None,
                        declaring_node_id: Some(field.declaring.clone()),
                        member_path: vec![field.model.clone()],
                        lower: field.range.lower,
                        upper: field.range.upper,
                    },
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
        self.init_object(body, draws, "linked_state")
    }

    #[implements("FR-196-AC-8")]
    pub(super) fn init_object(
        &self,
        body: &mut Vec<Statement>,
        draws: &[V2ClauseStateField],
        object: &str,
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
            object,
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
        for (index, parameter) in self.parameters.iter().enumerate() {
            let Parameter {
                model,
                rust_type,
                aggregate,
                optional_record,
                optional_tuple,
                union,
                ..
            } = parameter;
            if let Some(union) = union {
                arguments.push(union.argument()?);
                continue;
            }
            if let Some(aggregate) = aggregate {
                let borrow = match aggregate.passing {
                    AggregatePassing::Value => "",
                    AggregatePassing::Shared => "&",
                    AggregatePassing::Mutable => "&mut ",
                };
                arguments.push(format!("{borrow}linked_argument_{index}"));
                continue;
            }
            if let Some(record) = optional_record {
                let members = record
                    .fields
                    .iter()
                    .map(|field| {
                        let draw = format!("parameter_{model}_value_{}_current", field.model);
                        let value = match field.width {
                            None => canonical_option_value(
                                &format!("parameter_{model}_present_current"),
                                &draw,
                                "bool",
                            ),
                            Some(width) => {
                                let ty = format!("i{width}");
                                let draw = cast_argument(draw, &ty);
                                canonical_option_value(
                                    &format!("parameter_{model}_present_current"),
                                    &draw,
                                    &ty,
                                )
                            }
                        };
                        format!("{}: {value}", field.rust)
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                arguments.push(format!(
                    "parameter_{model}_present_current.then_some({} {{ {members} }})",
                    record.path,
                ));
                continue;
            }
            if *optional_tuple {
                let Some(types) = option_tuple_types(rust_type) else {
                    return Err(refuse(ResolveCode::InvalidDomain, model));
                };
                let values = types
                    .iter()
                    .enumerate()
                    .map(|(position, ty)| {
                        let draw = format!("parameter_{model}_value_{position}_current");
                        if *ty == "bool" {
                            canonical_option_value(
                                &format!("parameter_{model}_present_current"),
                                &draw,
                                ty,
                            )
                        } else {
                            let draw = cast_argument(draw, ty);
                            canonical_option_value(
                                &format!("parameter_{model}_present_current"),
                                &draw,
                                ty,
                            )
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                let tuple = if types.len() == 1 {
                    format!("({values},)")
                } else {
                    format!("({values})")
                };
                arguments.push(format!(
                    "parameter_{model}_present_current.then_some({tuple})"
                ));
                continue;
            }
            if let Some(payload) = rust_type
                .strip_prefix("Option<")
                .and_then(|tail| tail.strip_suffix('>'))
            {
                let value = cast_argument(format!("parameter_{model}_value_current"), payload);
                let value = canonical_option_value(
                    &format!("parameter_{model}_present_current"),
                    &value,
                    payload,
                );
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

fn canonical_option_value(presence: &str, payload: &str, rust_type: &str) -> String {
    if rust_type == "bool" {
        format!("({presence} && {payload})")
    } else {
        format!("(({presence} as {rust_type}) * {payload})")
    }
}

fn rebind_linked_state_root(condition: &str, object: &str) -> String {
    let mut rebound = String::with_capacity(condition.len());
    let mut start = 0;
    for (index, _) in condition.match_indices("linked_state") {
        if !is_linked_state_root(condition, index) {
            continue;
        }
        let after = index + "linked_state".len();
        rebound.push_str(&condition[start..index]);
        rebound.push_str(object);
        start = after;
    }
    if start == 0 {
        return condition.to_owned();
    }
    rebound.push_str(&condition[start..]);
    rebound
}

fn linked_state_rebound_len(condition: &str, object: &str) -> usize {
    let replacements = condition
        .match_indices("linked_state")
        .filter(|(index, _)| is_linked_state_root(condition, *index))
        .count();
    let additional = object
        .len()
        .saturating_sub("linked_state".len())
        .saturating_mul(replacements);
    condition.len().saturating_add(additional)
}

fn is_linked_state_root(condition: &str, index: usize) -> bool {
    let preceding = condition[..index].chars().next_back();
    let after = index + "linked_state".len();
    !preceding.is_some_and(|character| {
        character == '.' || character.is_ascii_alphanumeric() || character == '_'
    }) && condition.as_bytes().get(after) == Some(&b'.')
}

#[cfg(test)]
mod linked_state_rebinding_tests {
    use super::rebind_linked_state_root;
    use crate::kani::identity::KaniAssumption;
    use ix_trace_rs::trace;

    #[trace("FR-196-AC-8")]
    #[test]
    fn rebinding_changes_only_the_object_root() {
        assert_eq!(
            rebind_linked_state_root(
                "linked_state.linked_state >= 0 && linked_state.balance <= 5",
                "preservation_other_state"
            ),
            "preservation_other_state.linked_state >= 0 && preservation_other_state.balance <= 5"
        );
    }

    #[test]
    fn effective_ranges_keep_same_named_parameters_separate_by_checked_operation_and_position() {
        let range = |operation: &str, ordinal| KaniAssumption::EffectiveRange {
            operation_identity: operation.to_owned(),
            parameter_ordinal: Some(ordinal),
            declaring_node_id: None,
            member_path: vec!["amount".to_owned(), "minor".to_owned()],
            lower: 0,
            upper: 5,
        };
        let first = range("checked.deposit", 0);
        let second = range("checked.withdraw", 1);
        assert_ne!(first, second);
        assert!(matches!(
            first,
            KaniAssumption::EffectiveRange {
                operation_identity,
                parameter_ordinal: Some(0),
                member_path,
                ..
            } if operation_identity == "checked.deposit" && member_path == ["amount", "minor"]
        ));
        assert!(matches!(
            second,
            KaniAssumption::EffectiveRange {
                operation_identity,
                parameter_ordinal: Some(1),
                member_path,
                ..
            } if operation_identity == "checked.withdraw" && member_path == ["amount", "minor"]
        ));
    }

    #[test]
    fn option_payloads_canonicalize_absence_without_a_predicate_assumption() {
        assert_eq!(
            super::canonical_option_value("present", "payload", "i64"),
            "((present as i64) * payload)"
        );
        assert_eq!(
            super::canonical_option_value("present", "flag", "bool"),
            "(present && flag)"
        );
    }
}

fn option_tuple_types(rust_type: &str) -> Option<Vec<&str>> {
    let tuple = rust_type.strip_prefix("Option<(")?.strip_suffix(")>")?;
    let mut types = tuple.split(',').map(str::trim).collect::<Vec<_>>();
    if types.last() == Some(&"") {
        types.pop();
    }
    (!types.is_empty()).then_some(types)
}

impl Aggregate {
    fn assert_domains(
        &self,
        body: &mut Vec<Statement>,
        value: &str,
        fallible: bool,
    ) -> Result<(), UnsupportedObligation> {
        for field in &self.fields {
            if field.width.is_some() {
                let observed = format!("i128::from({value}.{})", field.rust);
                body.push(Statement::ProducedResultDomainAssert {
                    condition: expression(result_predicate(
                        &format!(
                            "{observed} >= {}_i128 && {observed} <= {}_i128",
                            field.range.lower, field.range.upper,
                        ),
                        fallible,
                    ))?,
                    message: "the produced V2 aggregate field lies in its admitted domain"
                        .to_owned(),
                });
            }
        }
        Ok(())
    }
}

fn result_predicate(condition: &str, fallible: bool) -> String {
    if fallible {
        format!("match &subject_result {{ Ok(subject_result) => {condition}, Err(_) => true }}")
    } else {
        condition.to_owned()
    }
}

fn invariant_fields<'a>(
    fields: &'a [Field],
    value: &str,
    budget: &mut Budget<'_>,
) -> Result<Vec<InvariantField<'a>>, TypeInvariantRefusal> {
    let locus = NativeJoinLocus {
        source: NativeJoinLocusSource::Package,
        form: "kani_invariant_field_bindings",
    };
    let bytes = fields.len() * std::mem::size_of::<InvariantField<'_>>();
    invariant::own(budget, locus, bytes)?;
    invariant::reserve(budget, locus, bytes)?;
    let mut linked = Vec::new();
    linked
        .try_reserve_exact(fields.len())
        .map_err(|_| TypeInvariantRefusal::Allocation { bytes })?;
    for field in fields {
        invariant::own(budget, locus, value.len() + 1 + field.rust.len())?;
        linked.push(InvariantField {
            declaring: &field.declaring,
            model_name: &field.model,
            rust_value: format!("{value}.{}", field.rust),
            bounds: field.width.map(|_| (field.range.lower, field.range.upper)),
        });
    }
    Ok(linked)
}

fn link_aggregate(
    package: &CheckedPackageV2,
    declaration: &CheckedNodeId,
    reference: bool,
    rust: Option<&ResolvedAggregate>,
    invariants: &InvariantFacts<'_>,
    slot: TypeInvariantSlot,
    budget: &mut Budget<'_>,
) -> Result<Option<Aggregate>, TypeInvariantRefusal> {
    if let Some(rust) = rust.filter(|rust| reference == (rust.passing != AggregatePassing::Value)) {
        if let Some(fields) = aggregate_fields(package, declaration, reference, rust, budget)? {
            return Ok(Some(Aggregate {
                path: crate_path(&rust.path),
                passing: rust.passing,
                fields,
            }));
        }
    }
    // An unsupported representation still needs the original applicable clause by name.
    invariants.for_slot(declaration, slot, None, budget)?;
    Ok(None)
}

fn aggregate_fields(
    package: &CheckedPackageV2,
    declaration: &CheckedNodeId,
    reference: bool,
    rust: &ResolvedAggregate,
    budget: &mut Budget<'_>,
) -> Result<Option<Vec<Field>>, TypeInvariantRefusal> {
    let locus = NativeJoinLocus {
        source: NativeJoinLocusSource::Package,
        form: "kani_linked_aggregate_fields",
    };
    let object;
    let record;
    let model: Vec<_> = if reference {
        object = match package.model_object_fields_with_budget(declaration, budget, locus) {
            Ok(fields) => fields,
            Err(error) => return field_read_refusal(error),
        };
        object
            .fields()
            .iter()
            .map(|field| {
                (
                    field.declaring_node_id(),
                    field.name(),
                    field.member_type(),
                    false,
                )
            })
            .collect()
    } else {
        record = match package.model_record_fields_with_budget(declaration, budget, locus) {
            Ok(fields) => fields,
            Err(error) => return field_read_refusal(error),
        };
        record
            .fields()
            .iter()
            .map(|field| {
                (
                    declaration,
                    field.name(),
                    field.member_type(),
                    field.optional(),
                )
            })
            .collect()
    };
    if model.len() != rust.fields.len() {
        return Ok(None);
    }
    let mut fields = Vec::new();
    for (declaring, name, member, optional) in model {
        let Some(member) = member.filter(|_| !optional) else {
            return Ok(None);
        };
        let mut selected = None;
        for field in &rust.fields {
            budget
                .charge(filament_contract_model::CheckedTraversalCharge::Work {
                    units: 1 + name.len() as u128 + field.rust_name.len() as u128,
                    locus,
                })
                .map_err(invariant::budget_refusal)?;
            if field.rust_name == name {
                selected = Some(field);
                break;
            }
        }
        let Some(rust_field) = selected else {
            return Ok(None);
        };
        let range = match (
            member
                .read(budget, locus)
                .map_err(invariant::budget_refusal)?,
            rust_field.rust_width,
        ) {
            (CheckedMemberTypeView::Boolean, None) if rust_field.rust_type == "bool" => {
                IntegerRange { lower: 0, upper: 1 }
            }
            (CheckedMemberTypeView::IntRange { lower, upper }, Some(width)) => {
                let (Ok(lower), Ok(upper)) = (i64::try_from(lower), i64::try_from(upper)) else {
                    return Ok(None);
                };
                let range = IntegerRange { lower, upper };
                if !fits_width(range, width) {
                    return Ok(None);
                }
                range
            }
            _ => return Ok(None),
        };
        fields.push(Field {
            declaring: declaring.clone(),
            model: name.to_owned(),
            rust: rust_field.rust_name.clone(),
            range,
            width: rust_field.rust_width,
        });
    }
    Ok(Some(fields))
}

fn field_read_refusal<T>(
    error: CheckedModelFieldReadError<filament_contract_model::CheckedTraversalBudgetError>,
) -> Result<Option<T>, TypeInvariantRefusal> {
    match error {
        CheckedModelFieldReadError::Budget(source) => Err(invariant::budget_refusal(source)),
        CheckedModelFieldReadError::Compare(source) => Err(invariant::comparison_refusal(source)),
        CheckedModelFieldReadError::Allocation { requested } => {
            Err(TypeInvariantRefusal::Allocation { bytes: requested })
        }
        CheckedModelFieldReadError::Object(_) | CheckedModelFieldReadError::Record(_) => Ok(None),
    }
}

fn cast_argument(name: String, rust_type: &str) -> String {
    match rust_type {
        "bool" | "i64" => name,
        _ => format!("{name} as {rust_type}"),
    }
}
