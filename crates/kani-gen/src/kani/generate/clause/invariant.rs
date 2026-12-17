// SPDX-License-Identifier: AGPL-3.0-or-later
//! Funded invariant selection and native lowering over the linked Rust slots.

use filament_canonical::Node;
use filament_contract_model::{
    compare_checked_node_ids, ApplicationOperator, BorrowedTypeInvariantForm, CheckedMemberType,
    CheckedNodeComparisonError, CheckedNodeId, CheckedPackageV2, CheckedReferenceTraversalError,
    CheckedTerm, CheckedTraversalBudget, CheckedTraversalBudgetError, CheckedTraversalCharge,
    CheckedTraversalFootprint, LiteralKind, NativeJoinLocus, NativeJoinLocusSource,
    PackageReadStage,
};
use ix_trace_rs::implements;

use super::{
    application, escape_message_label, native_term, reference, ClauseInput, ClauseInputSide,
    ClauseLeaf, ClauseTerm, NativeBinding, MAX_CONDITION_TERMS,
};
use crate::kani::generate::outcome::{
    TypeInvariantAttribution, TypeInvariantRefusal, TypeInvariantSlot,
};

pub(in crate::kani::generate) type Budget<'a> =
    dyn CheckedTraversalBudget<Error = CheckedTraversalBudgetError> + 'a;

pub(in crate::kani::generate) struct InvariantFacts<'a> {
    package: &'a CheckedPackageV2,
    forms: Vec<BorrowedTypeInvariantForm<'a>>,
}

#[derive(Clone, Debug)]
pub(in crate::kani::generate) struct LinkedInvariant {
    pub(in crate::kani::generate) attribution: TypeInvariantAttribution,
    pub(in crate::kani::generate) condition: String,
}

pub(in crate::kani::generate) struct InvariantField<'a> {
    pub(in crate::kani::generate) declaring: &'a CheckedNodeId,
    pub(in crate::kani::generate) model_name: &'a str,
    pub(in crate::kani::generate) rust_value: String,
    pub(in crate::kani::generate) bounds: Option<(i64, i64)>,
}

impl LinkedInvariant {
    pub(in crate::kani::generate) fn message(&self) -> String {
        let slot = match &self.attribution.slot {
            TypeInvariantSlot::Receiver => "receiver".to_owned(),
            TypeInvariantSlot::Argument(name) => format!("argument {name}"),
            TypeInvariantSlot::Result => "result".to_owned(),
        };
        escape_message_label(&format!(
            "type invariant {} on {slot}",
            self.attribution.clause_identity
        ))
    }
}

pub(in crate::kani::generate) fn member_invariant_type(
    member: &CheckedMemberType,
) -> Option<&CheckedNodeId> {
    match member {
        CheckedMemberType::Record(declaration) | CheckedMemberType::Reference(declaration) => {
            Some(declaration)
        }
        _ => None,
    }
}

impl<'a> InvariantFacts<'a> {
    #[implements("FR-015-AC-175")]
    pub(in crate::kani::generate) fn read(
        package: &'a CheckedPackageV2,
        budget: &mut Budget<'_>,
    ) -> Result<Self, TypeInvariantRefusal> {
        let forms = package
            .type_invariant_forms_with_budget(budget)
            .map_err(|error| match error {
                CheckedReferenceTraversalError::Budget(source) => budget_refusal(source),
                CheckedReferenceTraversalError::Allocation { requested } => {
                    TypeInvariantRefusal::Allocation { bytes: requested }
                }
            })?
            .ok_or(TypeInvariantRefusal::Unavailable)?;
        Ok(Self { package, forms })
    }

    /// An absent field map is a slot whose linked value cannot be represented.
    #[implements("FR-015-AC-175")]
    pub(in crate::kani::generate) fn for_slot(
        &self,
        target: &CheckedNodeId,
        slot: TypeInvariantSlot,
        fields: Option<&[InvariantField<'_>]>,
        budget: &mut Budget<'_>,
    ) -> Result<Vec<LinkedInvariant>, TypeInvariantRefusal> {
        let mut linked = Vec::new();
        for (index, form) in self.forms.iter().enumerate() {
            let locus = NativeJoinLocus {
                source: NativeJoinLocusSource::PackageRead(
                    PackageReadStage::TypeInvariantForms,
                    index,
                ),
                form: "type_invariant_forms",
            };
            work(budget, locus, 1)?;
            let mut applies = false;
            for effective in &form.row.applies_to {
                if equal(effective, target, budget, locus)? {
                    applies = true;
                    break;
                }
            }
            if !applies {
                continue;
            }
            let mut source_map = Vec::new();
            for source in self.package.source_map() {
                if equal(&source.node_id, &form.row.body, budget, locus)? {
                    own(budget, locus, 1 + source.regions.len() as u128)?;
                    source_map.push(source.clone());
                }
            }
            let clause_identity = match form.clause.get("identity").map(|value| value.node()) {
                Some(Node::String(identity)) => identity,
                _ => &form.row.clause,
            };
            own(
                budget,
                locus,
                1 + clause_identity.len() as u128 + form.row.applies_to.len() as u128,
            )?;
            let attribution = TypeInvariantAttribution {
                invariant: form.row.clone(),
                clause_identity: clause_identity.to_owned(),
                source_map,
                slot: slot.clone(),
            };
            let condition = if let Some(fields) = fields {
                let mut read = ExpressionReader {
                    package: self.package,
                    receiver: &form.row.self_parameter,
                    owner: &form.row.owner,
                    fields,
                    visits: 0,
                    budget,
                    locus,
                };
                read.term(form.body, 0)?.and_then(|term| {
                    let bindings = fields
                        .iter()
                        .map(|field| NativeBinding {
                            side: ClauseInputSide::Current,
                            name: field.model_name,
                            leaf: ClauseLeaf::Whole,
                            symbolic: &field.rust_value,
                        })
                        .collect::<Vec<_>>();
                    let mut arithmetic = Vec::new();
                    let boolean = native_term(&term, &bindings, &[], &mut arithmetic, &mut None)?
                        .boolean()?;
                    arithmetic.is_empty().then_some(boolean)
                })
            } else {
                None
            };
            let Some(condition) = condition else {
                return Err(TypeInvariantRefusal::Unsupported(Box::new(attribution)));
            };
            own(budget, locus, 1 + condition.len() as u128)?;
            linked.push(LinkedInvariant {
                attribution,
                condition,
            });
        }
        Ok(linked)
    }
}

struct ExpressionReader<'a, 'field, 'borrow, 'budget> {
    package: &'a CheckedPackageV2,
    receiver: &'a CheckedNodeId,
    owner: &'a CheckedNodeId,
    fields: &'field [InvariantField<'field>],
    visits: usize,
    budget: &'borrow mut Budget<'budget>,
    locus: NativeJoinLocus,
}

impl ExpressionReader<'_, '_, '_, '_> {
    fn term(
        &mut self,
        term: &CheckedTerm,
        depth: usize,
    ) -> Result<Option<ClauseTerm>, TypeInvariantRefusal> {
        work(self.budget, self.locus, 1)?;
        self.visits += 1;
        if depth == 128 || self.visits > MAX_CONDITION_TERMS {
            return Ok(None);
        }
        if let Some(id) = reference(term) {
            work(self.budget, self.locus, node_work(id))?;
            return match self.package.term(id) {
                Some(target) => self.term(target, depth + 1),
                None => Ok(None),
            };
        }
        if let CheckedTerm::Literal {
            value_kind, value, ..
        } = term
        {
            return Ok(match value_kind {
                LiteralKind::Boolean => value.as_bool().map(ClauseTerm::Boolean),
                LiteralKind::Integer => {
                    let Some(text) = value.as_str() else {
                        return Ok(None);
                    };
                    work(self.budget, self.locus, text.len() as u128)?;
                    text.parse::<i128>()
                        .ok()
                        .map(|_| ClauseTerm::Integer(text.to_owned()))
                }
                _ => None,
            });
        }
        let CheckedTerm::Application {
            operation,
            arguments,
            ..
        } = term
        else {
            return Ok(None);
        };
        let Some(identity) = operation.identity() else {
            return Ok(None);
        };
        if identity == "filament.op.record.project" {
            return self.field(term, arguments);
        }
        let arity = match identity {
            "filament.op.boolean.not" => 1,
            "filament.op.boolean.and"
            | "filament.op.boolean.or"
            | "filament.op.boolean.implies"
            | "filament.op.integer.eq"
            | "filament.op.integer.ne"
            | "filament.op.integer.lt"
            | "filament.op.integer.le"
            | "filament.op.integer.gt"
            | "filament.op.integer.ge" => 2,
            _ => return Ok(None),
        };
        if arguments.len() != arity {
            return Ok(None);
        }
        let mut lowered = Vec::new();
        for argument in arguments {
            let Some(value) = self.term(argument, depth + 1)? else {
                return Ok(None);
            };
            lowered.push(value);
        }
        Ok(Some(ClauseTerm::Operation {
            identity: identity.to_owned(),
            arguments: lowered,
            result_bound: None,
        }))
    }

    fn field(
        &mut self,
        term: &CheckedTerm,
        arguments: &[CheckedTerm],
    ) -> Result<Option<ClauseTerm>, TypeInvariantRefusal> {
        let (CheckedTerm::Application { operation, .. }, [subject]) = (term, arguments) else {
            return Ok(None);
        };
        let Ok(Some((declaration, name))) = operation.projection_field() else {
            return Ok(None);
        };
        let Some(id) = reference(subject) else {
            return Ok(None);
        };
        work(
            self.budget,
            self.locus,
            node_work(id).saturating_add(node_work(self.receiver)),
        )?;
        if !equal(id, self.receiver, self.budget, self.locus)? {
            let Some(deref) = self.package.term(id) else {
                return Ok(None);
            };
            let Some([inner]) =
                application(deref, ApplicationOperator::Deref, "filament.op.model.deref")
            else {
                return Ok(None);
            };
            let Some(id) = reference(inner) else {
                return Ok(None);
            };
            if !equal(id, self.receiver, self.budget, self.locus)? {
                return Ok(None);
            }
        }
        for field in self.fields {
            work(
                self.budget,
                self.locus,
                node_work(field.declaring).saturating_add(node_work(declaration))
                    + field.model_name.len() as u128
                    + name.len() as u128,
            )?;
            if field.model_name == name
                && (equal(declaration, self.owner, self.budget, self.locus)?
                    || equal(declaration, field.declaring, self.budget, self.locus)?)
            {
                // A projection can name the owner's view of an inherited field. The slot's
                // field map has already been resolved against the effective linked model.
                let (lower, upper) = field.bounds.unwrap_or((0, 1));
                return Ok(Some(ClauseTerm::Input(ClauseInput {
                    name: name.to_owned(),
                    leaf: ClauseLeaf::Whole,
                    side: ClauseInputSide::Current,
                    declaring_node_id: Some(field.declaring.clone()),
                    boolean: field.bounds.is_none(),
                    lower: lower.into(),
                    upper: upper.into(),
                })));
            }
        }
        Ok(None)
    }
}

fn node_work(id: &CheckedNodeId) -> u128 {
    1 + id.package.len() as u128 + id.path.len() as u128
}

pub(super) fn budget_refusal(source: CheckedTraversalBudgetError) -> TypeInvariantRefusal {
    TypeInvariantRefusal::Budget {
        source: Box::new(source),
    }
}

pub(super) fn comparison_refusal(
    error: CheckedNodeComparisonError<CheckedTraversalBudgetError>,
) -> TypeInvariantRefusal {
    match error {
        CheckedNodeComparisonError::Budget(source) => budget_refusal(source),
        CheckedNodeComparisonError::Allocation { requested, .. } => {
            TypeInvariantRefusal::Allocation { bytes: requested }
        }
    }
}

fn equal(
    left: &CheckedNodeId,
    right: &CheckedNodeId,
    budget: &mut Budget<'_>,
    locus: NativeJoinLocus,
) -> Result<bool, TypeInvariantRefusal> {
    compare_checked_node_ids(left, right, budget, locus)
        .map(|ordering| ordering.is_eq())
        .map_err(comparison_refusal)
}

fn work(
    budget: &mut Budget<'_>,
    locus: NativeJoinLocus,
    units: u128,
) -> Result<(), TypeInvariantRefusal> {
    budget
        .charge(CheckedTraversalCharge::Work { units, locus })
        .map_err(budget_refusal)
}

fn own(
    budget: &mut Budget<'_>,
    locus: NativeJoinLocus,
    logical_units: u128,
) -> Result<(), TypeInvariantRefusal> {
    budget
        .charge(CheckedTraversalCharge::Storage {
            footprint: CheckedTraversalFootprint {
                logical_units,
                owned_bytes: 0,
            },
            locus,
        })
        .map_err(budget_refusal)
}
