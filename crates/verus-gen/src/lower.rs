// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_checked::{
    key::DeclarationKey,
    model::{observation::Observation, state_clause::CheckedStateClause},
    node::{Arithmetic, Connective, ConnectiveOrigin, NodeKind, OrderedKind},
    CheckedNode,
};
use filament_exact::{
    Bounds, Identifier, Integer, OrderingOperator, Stop, StorageBudget, Value, ValueType,
};
use filament_semantic_value::provenance::OccurrenceKey;
use filament_semantic_value::{
    declaration::{EqualityOperator, EqualitySchedule, FieldRef},
    location::ExpressionLocation,
};
use fsl_foundation::source::provenance::SourceRegion;
use fsl_semantics::check::{FrameBinding, ObjectBinding, SourceCheckedGraph};
use ix_trace_rs::implements;

use crate::{
    UnsupportedPostcondition as Unsupported, UnsupportedPrecondition, VerusGenerationError,
    VerusItemRefusal,
};

pub(super) const RESULT: &str = "__filament_result";

/// The complete, explicitly scoped model interval represented by the concrete
/// Rust field. A generated Verus contract proves only for this interval; it
/// does not establish a claim over mathematical integers outside it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IntegerRepresentation {
    pub model: String,
    pub model_field: String,
    pub rust_field: String,
    pub lower: i64,
    pub upper: i64,
    pub locus: SourceRegion,
}

/// A constructible receiver and its exact model entry integer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReceiverInhabitant {
    pub initializer: String,
    pub model_value: i64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IntegerParameter {
    pub model: String,
    pub name: String,
    pub rust_name: String,
    pub lower: i64,
    pub upper: i64,
    pub locus: SourceRegion,
}

impl IntegerParameter {
    /// Whether the retained `0` argument witness lies in the checked domain.
    pub(super) fn admits_zero(&self) -> bool {
        (self.lower..=self.upper).contains(&0)
    }
}

pub(super) struct Field<'a> {
    pub representation: IntegerRepresentation,
    pub location: &'a ExpressionLocation,
    pub parameter: Option<IntegerParameter>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Rule {
    And,
    Implies,
    Not,
    Result,
    Equal,
    Add,
    One,
    Convert,
    Pre,
    Field(Observation),
    EntryRange,
    ExitRange,
    LessThan,
    LessOrEqual,
    Subtract,
    Literal,
    Parameter,
}

pub(super) trait Rules {
    fn apply(&self, rule: Rule, exact: String) -> String;
}

pub(super) struct ExactRules;

impl Rules for ExactRules {
    fn apply(&self, _: Rule, exact: String) -> String {
        exact
    }
}

pub(super) struct Projection<'a, R> {
    bounds: &'a Bounds,
    storage: &'a StorageBudget,
    clause: &'a CheckedStateClause,
    owner: &'a SourceCheckedGraph,
    object: &'a ObjectBinding,
    model: &'a str,
    locus: &'a SourceRegion,
    field: Option<Field<'a>>,
    precondition: Option<OccurrenceKey>,
    precondition_holds_for_zero: Option<bool>,
    rules: &'a R,
    parameter: Option<(usize, String, i64, i64)>,
}

pub(super) struct LoweredPrecondition {
    pub field: IntegerRepresentation,
    pub location: ExpressionLocation,
    pub condition: String,
    pub holds_for_zero: bool,
    pub parameter: Option<IntegerParameter>,
}

impl<'a, R: Rules> Projection<'a, R> {
    pub(super) fn new(
        clause: &'a CheckedStateClause,
        owner: &'a SourceCheckedGraph,
        object: &'a ObjectBinding,
        object_key: &'a DeclarationKey,
        bounds: &'a Bounds,
        storage: &'a StorageBudget,
        locus: &'a SourceRegion,
        rules: &'a R,
    ) -> Result<Self, VerusGenerationError> {
        let self_and_result = matches!(clause.parameters(), [(receiver, ValueType::Reference(context)), (result, ValueType::Boolean)]
            if receiver == "self" && context == clause.context() && result == "result");
        if !self_and_result
            || !clause.binds_result()
            || clause.body().root().value_type() != &ValueType::Boolean
        {
            return Err(VerusItemRefusal::Postcondition {
                reason: Unsupported::Clause,
                locus: locus.clone(),
            }
            .into());
        }
        Ok(Self {
            bounds,
            storage,
            clause,
            owner,
            object,
            model: &object_key.package,
            locus,
            field: None,
            precondition: None,
            precondition_holds_for_zero: None,
            rules,
            parameter: None,
        })
    }

    /// Construct the narrow Unit-operation path from its checked declaration and frame export.
    #[implements("FR-059-AC-8", "FSpec-FR-350-AC-12")]
    pub(super) fn new_unit(
        clause: &'a CheckedStateClause,
        owner: &'a SourceCheckedGraph,
        object: &'a ObjectBinding,
        object_key: &'a DeclarationKey,
        bounds: &'a Bounds,
        storage: &'a StorageBudget,
        frame: &FrameBinding,
        occurrence: &OccurrenceKey,
        locus: &'a SourceRegion,
        rules: &'a R,
    ) -> Result<Self, VerusGenerationError> {
        let operation = clause.operation().ok_or_else(|| {
            unit_clause_refusal(
                clause,
                occurrence,
                UnsupportedPrecondition::Clause,
                Unsupported::Clause,
                locus.clone(),
            )
        })?;
        let declaration = operation.declaration();
        let parameters = declaration.parameters();
        if parameters
            .iter()
            .any(|(_, value_type)| matches!(value_type, ValueType::Integer))
        {
            return Err(unit_clause_refusal(
                clause,
                occurrence,
                UnsupportedPrecondition::MathematicalIntegerReceiptRequired,
                Unsupported::MathematicalIntegerReceiptRequired,
                locus.clone(),
            )
            .into());
        }
        if declaration.result().is_some()
            || !declaration.clock_parameters().is_empty()
            || declaration.clock_result()
            || declaration.required_arity() != 1
            || parameters.len() != 1
            || clause.parameters().len() != 2
            || clause.binds_result()
            || clause.parameters()[0].0 != "self"
            || clause.parameters()[0].1 != ValueType::Reference(clause.context().clone())
            || clause.parameters()[1].0 != parameters[0].0
            || !matches!(clause.parameters()[1].1, ValueType::Int(_))
            || clause.parameters()[1].1 != parameters[0].1
        {
            return Err(unit_clause_refusal(
                clause,
                occurrence,
                UnsupportedPrecondition::Clause,
                Unsupported::Clause,
                locus.clone(),
            )
            .into());
        }
        let ValueType::Int(range) = &parameters[0].1 else {
            return Err(unit_clause_refusal(
                clause,
                occurrence,
                UnsupportedPrecondition::Clause,
                Unsupported::Clause,
                locus.clone(),
            )
            .into());
        };
        let lower = exact_i64(range.lower(), bounds, storage)?.ok_or_else(|| {
            unit_clause_refusal(
                clause,
                occurrence,
                UnsupportedPrecondition::InexactIntegerRepresentation,
                Unsupported::InexactIntegerRepresentation,
                locus.clone(),
            )
        })?;
        let upper = exact_i64(range.upper(), bounds, storage)?.ok_or_else(|| {
            unit_clause_refusal(
                clause,
                occurrence,
                UnsupportedPrecondition::InexactIntegerRepresentation,
                Unsupported::InexactIntegerRepresentation,
                locus.clone(),
            )
        })?;
        let name = Identifier::construct(parameters[0].0.clone(), bounds, storage)?;
        let rust_name = frame
            .parameters
            .get(&name)
            .ok_or_else(|| {
                unit_clause_refusal(
                    clause,
                    occurrence,
                    UnsupportedPrecondition::Clause,
                    Unsupported::Clause,
                    locus.clone(),
                )
            })?
            .as_str()
            .to_owned();
        Ok(Self {
            bounds,
            storage,
            clause,
            owner,
            object,
            model: &object_key.package,
            locus,
            field: None,
            precondition: (clause.kind()
                == filament_semantic_value::temporal::StateClauseKind::Precondition)
                .then(|| occurrence.clone()),
            precondition_holds_for_zero: None,
            rules,
            parameter: Some((1, rust_name, lower, upper)),
        })
    }

    #[implements("FR-059-AC-7")]
    pub(super) fn new_precondition(
        clause: &'a CheckedStateClause,
        owner: &'a SourceCheckedGraph,
        object: &'a ObjectBinding,
        object_key: &'a DeclarationKey,
        bounds: &'a Bounds,
        storage: &'a StorageBudget,
        occurrence: &OccurrenceKey,
        locus: &'a SourceRegion,
        rules: &'a R,
    ) -> Result<Self, VerusGenerationError> {
        let valid_parameters = matches!(
            clause.parameters(),
            [(receiver, ValueType::Reference(context))]
                if receiver == "self" && context == clause.context()
        );
        let root = clause.body().root();
        let body_is_supported = matches!(
            root.kind(),
            NodeKind::Order(OrderingOperator::Less, OrderedKind::Integers, _, _)
        );
        if clause.kind() != filament_semantic_value::temporal::StateClauseKind::Precondition
            || !valid_parameters
            || clause.binds_result()
            || clause.body().root().value_type() != &ValueType::Boolean
            || !body_is_supported
        {
            return Err(precondition_refusal(
                occurrence,
                UnsupportedPrecondition::Clause,
                locus.clone(),
            )
            .into());
        }
        Ok(Self {
            bounds,
            storage,
            clause,
            owner,
            object,
            model: &object_key.package,
            locus,
            field: None,
            precondition: Some(occurrence.clone()),
            precondition_holds_for_zero: None,
            rules,
            parameter: None,
        })
    }

    pub(super) fn lower(&mut self, node: CheckedNode<'a>) -> Result<String, VerusGenerationError> {
        self.term(node, Observation::Post)
    }

    #[implements("FR-059-AC-7", "FR-059-AC-8")]
    pub(super) fn lower_precondition(
        mut self,
        node: CheckedNode<'a>,
    ) -> Result<LoweredPrecondition, VerusGenerationError> {
        let root_location = node.location().clone();
        let Some(occurrence) = self.precondition.clone() else {
            return Err(self.unsupported(node, Unsupported::Clause));
        };
        let condition = self.term(node, Observation::Pre)?;
        let root_locus = self
            .owner
            .region(&root_location)
            .unwrap_or_else(|| self.locus.clone());
        let holds_for_zero = self.precondition_holds_for_zero;
        let field = self.into_field()?;
        let Some(holds_for_zero) = holds_for_zero else {
            return Err(precondition_refusal(
                &occurrence,
                UnsupportedPrecondition::Clause,
                root_locus,
            )
            .into());
        };
        Ok(LoweredPrecondition {
            field: field.representation,
            location: field.location.clone(),
            condition,
            holds_for_zero: holds_for_zero
                && field.parameter.iter().all(IntegerParameter::admits_zero),
            parameter: field.parameter,
        })
    }

    #[implements(
        "FR-059-AC-1",
        "FR-059-AC-3",
        "FR-059-AC-7",
        "FR-059-AC-8",
        "FSpec-FR-350-AC-7"
    )]
    fn term(
        &mut self,
        node: CheckedNode<'a>,
        observation: Observation,
    ) -> Result<String, VerusGenerationError> {
        let (rule, exact) = match node.kind() {
            NodeKind::Connective(Connective::And, ConnectiveOrigin::Authored, left, right) => (
                Rule::And,
                self.binary(node.at(*left), "&&", node.at(*right), observation)?,
            ),
            NodeKind::Connective(Connective::Implies, ConnectiveOrigin::Authored, left, right) => (
                Rule::Implies,
                self.binary(node.at(*left), "==>", node.at(*right), observation)?,
            ),
            NodeKind::Not(operand) => (
                Rule::Not,
                format!("(!{})", self.term(node.at(*operand), observation)?),
            ),
            NodeKind::Order(OrderingOperator::Less, OrderedKind::Integers, left, right)
                if self.precondition.is_some()
                    && observation == Observation::Pre
                    && node.value_type() == &ValueType::Boolean
                    && integer(node.at(*left).value_type())
                    && integer(node.at(*right).value_type()) =>
            {
                if !matches!(
                    node.at(*left).kind(),
                    NodeKind::Attribute {
                        reference,
                        optional: false,
                        derefed: false,
                        ..
                    } if matches!(node.at(*reference).kind(), NodeKind::Local(0))
                ) {
                    return Err(self.unsupported(node, Unsupported::Term));
                }
                let right_value = integer_literal(node.at(*right), self.bounds, self.storage)?
                    .ok_or_else(|| self.unsupported(node, Unsupported::Term))?;
                let left = self.term(node.at(*left), observation)?;
                self.precondition_holds_for_zero = Some(0_i64 < right_value);
                (Rule::LessThan, format!("({left} < {right_value}int)"))
            }
            NodeKind::Order(OrderingOperator::LessOrEqual, OrderedKind::Integers, left, right)
                if self.parameter.is_some()
                    && observation == Observation::Pre
                    && integer(node.at(*left).value_type())
                    && integer(node.at(*right).value_type()) =>
            {
                let Some(parameter_index) = self.parameter.as_ref().map(|(index, ..)| *index)
                else {
                    return Err(self.unsupported(node, Unsupported::Term));
                };
                if !is_local_parameter(node.at(*left), parameter_index)
                    || !matches!(node.at(*right).kind(), NodeKind::Attribute { reference, optional: false, derefed: false, .. }
                        if matches!(node.at(*reference).kind(), NodeKind::Local(0)))
                {
                    return Err(self.unsupported(node, Unsupported::Term));
                }
                // `amount <= balance` holds at the zero witness.
                self.precondition_holds_for_zero = Some(true);
                let left = self.term(node.at(*left), observation)?;
                let right = self.term(node.at(*right), observation)?;
                (Rule::LessOrEqual, format!("({left} <= {right})"))
            }
            NodeKind::Equality(EqualityOperator::Equal, decision, left, right)
                if decision.schedule() == EqualitySchedule::Plan
                    && integer(node.at(*left).value_type())
                    && integer(node.at(*right).value_type()) =>
            {
                (
                    Rule::Equal,
                    self.binary(node.at(*left), "==", node.at(*right), observation)?,
                )
            }
            NodeKind::Arithmetic(Arithmetic::Add, left, right)
                if node.value_type() == &ValueType::Integer
                    && integer(node.at(*left).value_type())
                    && integer(node.at(*right).value_type()) =>
            {
                (
                    Rule::Add,
                    self.binary(node.at(*left), "+", node.at(*right), observation)?,
                )
            }
            NodeKind::Arithmetic(Arithmetic::Subtract, left, right)
                if self.parameter.is_some()
                    && node.value_type() == &ValueType::Integer
                    && integer(node.at(*left).value_type())
                    && integer(node.at(*right).value_type()) =>
            {
                (
                    Rule::Subtract,
                    self.binary(node.at(*left), "-", node.at(*right), observation)?,
                )
            }
            NodeKind::Literal(value)
                if node.value_type() == &ValueType::Integer
                    && (self.parameter.is_some()
                        || matches!(&value.0, Value::Integer(value) if value == &Integer::from(1_i64))) =>
            {
                let Value::Integer(value) = &value.0 else {
                    return Err(self.unsupported(node, Unsupported::Term));
                };
                let exact = exact_i64(value, self.bounds, self.storage)?
                    .ok_or_else(|| self.unsupported(node, Unsupported::Term))?;
                if exact == 1 && self.parameter.is_none() {
                    (Rule::One, "1int".to_owned())
                } else {
                    (Rule::Literal, format!("{exact}int"))
                }
            }
            NodeKind::Local(index) if self.parameter.is_some() && integer(node.value_type()) => {
                let Some((parameter_index, rust_name, _, _)) = self.parameter.as_ref() else {
                    return Err(self.unsupported(node, Unsupported::Term));
                };
                if index != parameter_index {
                    return Err(self.unsupported(node, Unsupported::Term));
                }
                (
                    Rule::Parameter,
                    format!("({rust_name} as ::vstd::prelude::int)"),
                )
            }
            NodeKind::Local(1)
                if node.value_type() == &ValueType::Boolean && observation == Observation::Post =>
            {
                (Rule::Result, RESULT.to_owned())
            }
            NodeKind::ConvertScalar(conversion, operand)
                if conversion.target() == Some(&ValueType::Integer)
                    && node.value_type() == &ValueType::Integer
                    && matches!(node.at(*operand).value_type(), ValueType::Int(_)) =>
            {
                // Projection already widens the concrete i64 before any model operation.
                (Rule::Convert, self.term(node.at(*operand), observation)?)
            }
            NodeKind::Coerce(operand, _)
                if self.parameter.is_some()
                    && integer(node.value_type())
                    && integer(node.at(*operand).value_type()) =>
            {
                (Rule::Convert, self.term(node.at(*operand), observation)?)
            }
            NodeKind::Pre(operand)
                if observation == Observation::Post
                    && matches!(node.at(*operand).kind(), NodeKind::Attribute { .. }) =>
            {
                (Rule::Pre, self.term(node.at(*operand), Observation::Pre)?)
            }
            NodeKind::Attribute {
                reference,
                field,
                optional: false,
                derefed: false,
            } if matches!(node.at(*reference).kind(), NodeKind::Local(0))
                && node.at(*reference).value_type()
                    == &ValueType::Reference(self.clause.context().clone()) =>
            {
                (
                    Rule::Field(observation),
                    self.project_field(node, field, observation)?,
                )
            }
            _ => return Err(self.unsupported(node, Unsupported::Term)),
        };
        Ok(self.rules.apply(rule, exact))
    }

    fn binary(
        &mut self,
        left: CheckedNode<'a>,
        token: &str,
        right: CheckedNode<'a>,
        observation: Observation,
    ) -> Result<String, VerusGenerationError> {
        let left = self.term(left, observation)?;
        let right = self.term(right, observation)?;
        Ok(format!("({left} {token} {right})"))
    }

    #[implements(
        "FR-059-AC-1",
        "FR-059-AC-2",
        "FR-059-AC-3",
        "FR-059-AC-7",
        "FSpec-FR-353-AC-6",
        "FSpec-FR-350-AC-12"
    )]
    fn project_field(
        &mut self,
        node: CheckedNode<'a>,
        field: &FieldRef,
        observation: Observation,
    ) -> Result<String, VerusGenerationError> {
        if &field.owner != self.clause.context()
            || self.clause.read_observations().get(node.location()) != Some(&observation)
        {
            return Err(self.unsupported(node, Unsupported::Observation));
        }
        let range = match node.value_type() {
            ValueType::Int(range) => range,
            ValueType::Integer => {
                return Err(self.unsupported(node, Unsupported::MathematicalIntegerReceiptRequired));
            }
            _ => return Err(self.unsupported(node, Unsupported::InexactIntegerRepresentation)),
        };
        let locus = self
            .owner
            .region(node.location())
            .ok_or(VerusItemRefusal::MissingLocus)?;
        let name = Identifier::construct(field.name.clone(), self.bounds, self.storage)?;
        let mapping =
            self.object
                .fields
                .get(&name)
                .ok_or_else(|| VerusItemRefusal::MissingField {
                    model: self.model.to_owned(),
                    field: field.name.clone(),
                    locus: locus.clone(),
                })?;

        let lower = exact_i64(range.lower(), self.bounds, self.storage)?
            .ok_or_else(|| self.unsupported(node, Unsupported::InexactIntegerRepresentation))?;
        let upper = exact_i64(range.upper(), self.bounds, self.storage)?
            .ok_or_else(|| self.unsupported(node, Unsupported::InexactIntegerRepresentation))?;
        if let Some(first) = &self.field {
            let existing = &first.representation;
            if existing.model_field != field.name
                || existing.lower != lower
                || existing.upper != upper
            {
                return Err(self.unsupported(node, Unsupported::Term));
            }
        } else {
            self.field = Some(Field {
                representation: IntegerRepresentation {
                    model: self.model.to_owned(),
                    model_field: field.name.clone(),
                    rust_field: mapping.as_str().to_owned(),
                    lower,
                    upper,
                    locus,
                },
                location: node.location(),
                parameter: None,
            });
        }
        match observation {
            Observation::Pre => Ok(read_entry(mapping.as_str())),
            Observation::Post => Ok(read_exit(mapping.as_str())),
            Observation::Current => Err(self.unsupported(node, Unsupported::Observation)),
        }
    }

    fn unsupported(&self, node: CheckedNode<'_>, reason: Unsupported) -> VerusGenerationError {
        let locus = self
            .owner
            .region(node.location())
            .unwrap_or_else(|| self.locus.clone());
        if let Some(occurrence) = &self.precondition {
            precondition_refusal(occurrence, precondition_reason(reason), locus).into()
        } else {
            VerusItemRefusal::Postcondition { reason, locus }.into()
        }
    }

    pub(super) fn into_field(self) -> Result<Field<'a>, VerusGenerationError> {
        let mut field = self.field.ok_or_else(|| {
            if let Some(occurrence) = &self.precondition {
                precondition_refusal(
                    occurrence,
                    UnsupportedPrecondition::Clause,
                    self.locus.clone(),
                )
            } else {
                VerusItemRefusal::Postcondition {
                    reason: Unsupported::Clause,
                    locus: self.locus.clone(),
                }
            }
        })?;
        field.parameter =
            self.parameter
                .as_ref()
                .map(|(_, rust_name, lower, upper)| IntegerParameter {
                    model: self.model.to_owned(),
                    name: self
                        .clause
                        .parameters()
                        .get(1)
                        .map(|item| item.0.clone())
                        .unwrap_or_default(),
                    rust_name: rust_name.clone(),
                    lower: *lower,
                    upper: *upper,
                    locus: self.locus.clone(),
                });
        Ok(field)
    }
}

fn exact_i64(
    value: &Integer,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Option<i64>, Stop> {
    let text = value.to_decimal_text(bounds, storage)?;
    Ok(text.as_str().parse().ok())
}

fn integer_literal(
    node: CheckedNode<'_>,
    bounds: &Bounds,
    storage: &StorageBudget,
) -> Result<Option<i64>, Stop> {
    let NodeKind::Literal(value) = node.kind() else {
        return Ok(None);
    };
    if !integer(node.value_type()) {
        return Ok(None);
    }
    let Value::Integer(value) = &value.0 else {
        return Ok(None);
    };
    exact_i64(value, bounds, storage)
}

fn is_local_parameter(node: CheckedNode<'_>, expected: usize) -> bool {
    match node.kind() {
        NodeKind::Local(index) => *index == expected,
        NodeKind::Coerce(operand, _) | NodeKind::ConvertScalar(_, operand) => {
            is_local_parameter(node.at(*operand), expected)
        }
        _ => false,
    }
}

#[implements("FR-059-AC-7")]
fn precondition_refusal(
    occurrence: &OccurrenceKey,
    reason: UnsupportedPrecondition,
    locus: SourceRegion,
) -> VerusItemRefusal {
    VerusItemRefusal::Precondition {
        occurrence: occurrence.clone(),
        reason,
        locus,
    }
}

fn unit_clause_refusal(
    clause: &CheckedStateClause,
    occurrence: &OccurrenceKey,
    pre_reason: UnsupportedPrecondition,
    post_reason: Unsupported,
    locus: SourceRegion,
) -> VerusItemRefusal {
    if clause.kind() == filament_semantic_value::temporal::StateClauseKind::Precondition {
        precondition_refusal(occurrence, pre_reason, locus)
    } else {
        VerusItemRefusal::Postcondition {
            reason: post_reason,
            locus,
        }
    }
}

#[implements("FR-059-AC-7", "FSpec-FR-350-AC-12")]
fn precondition_reason(reason: Unsupported) -> UnsupportedPrecondition {
    match reason {
        Unsupported::Clause => UnsupportedPrecondition::Clause,
        Unsupported::Term => UnsupportedPrecondition::Term,
        Unsupported::Observation => UnsupportedPrecondition::Observation,
        Unsupported::InexactIntegerRepresentation => {
            UnsupportedPrecondition::InexactIntegerRepresentation
        }
        Unsupported::MathematicalIntegerReceiptRequired => {
            UnsupportedPrecondition::MathematicalIntegerReceiptRequired
        }
        Unsupported::ReceiverInhabitant => UnsupportedPrecondition::ReceiverInhabitant,
        Unsupported::RustStorage => UnsupportedPrecondition::InexactIntegerRepresentation,
    }
}

fn integer(ty: &ValueType) -> bool {
    matches!(ty, ValueType::Integer | ValueType::Int(_))
}

pub(super) fn read_entry(field: &str) -> String {
    format!("(::vstd::prelude::old(self).{field} as ::vstd::prelude::int)")
}

pub(super) fn read_exit(field: &str) -> String {
    format!("(final(self).{field} as ::vstd::prelude::int)")
}
