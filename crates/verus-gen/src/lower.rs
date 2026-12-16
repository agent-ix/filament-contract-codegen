// SPDX-License-Identifier: AGPL-3.0-or-later

use filament_checked::{
    key::DeclarationKey,
    model::{observation::Observation, state_clause::CheckedStateClause},
    node::{Arithmetic, Connective, ConnectiveOrigin, NodeKind},
    CheckedNode,
};
use filament_exact::{Identifier, Integer, Value, ValueType};
use filament_semantic_value::{
    declaration::{EqualityOperator, EqualitySchedule, FieldRef},
    location::ExpressionLocation,
};
use fsl_foundation::source::provenance::SourceRegion;
use fsl_semantics::check::{ObjectBinding, SourceCheckedGraph};
use ix_trace_rs::implements;

use crate::{UnsupportedPostcondition as Unsupported, VerusItemRefusal};

pub(super) const RESULT: &str = "__filament_result";

/// The complete model domain represented by the concrete Rust field.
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

pub(super) struct Field<'a> {
    pub representation: IntegerRepresentation,
    pub location: &'a ExpressionLocation,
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
    clause: &'a CheckedStateClause,
    owner: &'a SourceCheckedGraph,
    object: &'a ObjectBinding,
    model: &'a str,
    locus: &'a SourceRegion,
    field: Option<Field<'a>>,
    rules: &'a R,
}

impl<'a, R: Rules> Projection<'a, R> {
    pub(super) fn new(
        clause: &'a CheckedStateClause,
        owner: &'a SourceCheckedGraph,
        object: &'a ObjectBinding,
        object_key: &'a DeclarationKey,
        locus: &'a SourceRegion,
        rules: &'a R,
    ) -> Result<Self, VerusItemRefusal> {
        let self_and_result = matches!(clause.parameters(), [(receiver, ValueType::Reference(context)), (result, ValueType::Boolean)]
            if receiver == "self" && context == clause.context() && result == "result");
        if !self_and_result
            || !clause.binds_result()
            || clause.body().root().value_type() != &ValueType::Boolean
        {
            return Err(VerusItemRefusal::Postcondition {
                reason: Unsupported::Clause,
                locus: locus.clone(),
            });
        }
        Ok(Self {
            clause,
            owner,
            object,
            model: &object_key.package,
            locus,
            field: None,
            rules,
        })
    }

    pub(super) fn lower(&mut self, node: CheckedNode<'a>) -> Result<String, VerusItemRefusal> {
        self.term(node, Observation::Post)
    }

    #[implements("FR-059-AC-1", "FR-059-AC-3", "FSpec-FR-350-AC-7")]
    fn term(
        &mut self,
        node: CheckedNode<'a>,
        observation: Observation,
    ) -> Result<String, VerusItemRefusal> {
        let (rule, exact) = match node.kind() {
            NodeKind::Connective(
                op @ (Connective::And | Connective::Implies),
                ConnectiveOrigin::Authored,
                left,
                right,
            ) => {
                let (rule, token) = match op {
                    Connective::And => (Rule::And, "&&"),
                    Connective::Implies => (Rule::Implies, "==>"),
                    Connective::Or => unreachable!(),
                };
                (
                    rule,
                    self.binary(node.at(*left), token, node.at(*right), observation)?,
                )
            }
            NodeKind::Not(operand) => (
                Rule::Not,
                format!("(!{})", self.term(node.at(*operand), observation)?),
            ),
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
            NodeKind::Literal(value)
                if node.value_type() == &ValueType::Integer
                    && matches!(&value.0, Value::Integer(value) if value == &Integer::from(1_i64)) =>
            {
                (Rule::One, "1int".to_owned())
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
    ) -> Result<String, VerusItemRefusal> {
        let left = self.term(left, observation)?;
        let right = self.term(right, observation)?;
        Ok(format!("({left} {token} {right})"))
    }

    #[implements("FR-059-AC-1", "FR-059-AC-2", "FR-059-AC-3", "FSpec-FR-353-AC-6")]
    fn project_field(
        &mut self,
        node: CheckedNode<'a>,
        field: &FieldRef,
        observation: Observation,
    ) -> Result<String, VerusItemRefusal> {
        if &field.owner != self.clause.context()
            || self.clause.read_observations().get(node.location()) != Some(&observation)
        {
            return Err(self.unsupported(node, Unsupported::Observation));
        }
        let ValueType::Int(range) = node.value_type() else {
            return Err(self.unsupported(node, Unsupported::InexactIntegerRepresentation));
        };
        let locus = self
            .owner
            .region(node.location())
            .ok_or(VerusItemRefusal::MissingLocus)?;
        let name = Identifier::new(&field.name).map_err(|_| VerusItemRefusal::MissingLocus)?;
        let mapping =
            self.object
                .fields
                .get(&name)
                .ok_or_else(|| VerusItemRefusal::MissingField {
                    model: self.model.to_owned(),
                    field: field.name.clone(),
                    locus: locus.clone(),
                })?;

        let lower = exact_i64(range.lower())
            .ok_or_else(|| self.unsupported(node, Unsupported::InexactIntegerRepresentation))?;
        let upper = exact_i64(range.upper())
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
            });
        }
        Ok(read(mapping.as_str(), observation))
    }

    fn unsupported(&self, node: CheckedNode<'_>, reason: Unsupported) -> VerusItemRefusal {
        VerusItemRefusal::Postcondition {
            reason,
            locus: self
                .owner
                .region(node.location())
                .unwrap_or_else(|| self.locus.clone()),
        }
    }

    pub(super) fn into_field(self) -> Result<Field<'a>, VerusItemRefusal> {
        self.field.ok_or_else(|| VerusItemRefusal::Postcondition {
            reason: Unsupported::Clause,
            locus: self.locus.clone(),
        })
    }
}

fn exact_i64(value: &Integer) -> Option<i64> {
    value.try_to_decimal_string(20).ok()?.parse().ok()
}

fn integer(ty: &ValueType) -> bool {
    matches!(ty, ValueType::Integer | ValueType::Int(_))
}

pub(super) fn read(field: &str, phase: Observation) -> String {
    match phase {
        Observation::Pre => format!("(::vstd::prelude::old(self).{field} as ::vstd::prelude::int)"),
        Observation::Post => format!("(final(self).{field} as ::vstd::prelude::int)"),
        Observation::Current => unreachable!("only operation observations reach rendering"),
    }
}
