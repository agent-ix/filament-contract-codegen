// SPDX-License-Identifier: AGPL-3.0-or-later
//! Funded invariant selection and native lowering over the linked Rust slots.

use std::{cell::RefCell, mem::size_of};

use filament_canonical::{
    Error as CanonicalError, Limits, Node, NodeRef, Reservation, ReservationDenied,
    ReservationRequest, Sink, encode_with_reservation,
};
use filament_contract_model::{
    ApplicationOperator, BorrowedTypeInvariantForm, CheckedMemberType, CheckedModelOperation,
    CheckedNodeComparisonError, CheckedNodeId, CheckedOccurrence, CheckedOccurrenceRole,
    CheckedPackageV2, CheckedReferenceTraversalError, CheckedTerm, CheckedTraversalBudget,
    CheckedTraversalBudgetError, CheckedTraversalCharge, CheckedTraversalFootprint, LiteralKind,
    NativeJoinLocus, NativeJoinLocusSource, PackageReadStage, TypeInvariantFormRow,
    compare_checked_node_ids,
};
use ix_trace_rs::implements;

use super::{MAX_CONDITION_TERMS, application, escape_message_label, reference};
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
    pub(in crate::kani::generate) occurrence: CheckedOccurrence,
    pub(in crate::kani::generate) condition: String,
    locus: NativeJoinLocus,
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

    pub(in crate::kani::generate) fn clone_attribution(
        &self,
        budget: &mut Budget<'_>,
    ) -> Result<TypeInvariantAttribution, TypeInvariantRefusal> {
        let row = &self.attribution;
        let bytes = size_of::<TypeInvariantAttribution>()
            + row.clause_identity.len()
            + row.clause_origin.as_ref().map_or(0, String::len)
            + row.clause_source_span.as_ref().map_or(0, String::len)
            + slot_bytes(&row.slot)
            + row_bytes(&row.invariant, budget, self.locus)?;
        work(budget, self.locus, bytes as u128)?;
        own(budget, self.locus, bytes)?;
        Ok(row.clone())
    }

    pub(in crate::kani::generate) fn fund_rendering(
        &self,
        budget: &mut Budget<'_>,
        checks: usize,
        asserted: bool,
    ) -> Result<(), TypeInvariantRefusal> {
        let message = if asserted {
            "type invariant  on argument ".len()
                + self.attribution.clause_identity.len()
                + slot_bytes(&self.attribution.slot)
        } else {
            0
        };
        // Each check retains its predicate in the specification and emits it into Rust.
        // Message escaping can expand a byte to a percent escape plus two hex digits.
        let bytes = self.condition.len() * checks * 2 + message * 4;
        work(budget, self.locus, bytes as u128)?;
        own(budget, self.locus, bytes)
    }

    pub(in crate::kani::generate) fn fund_additional_rendering(
        &self,
        budget: &mut Budget<'_>,
        condition_bytes: usize,
    ) -> Result<(), TypeInvariantRefusal> {
        let bytes = condition_bytes.saturating_mul(2);
        work(budget, self.locus, bytes as u128)?;
        own(budget, self.locus, bytes)
    }

    pub(in crate::kani::generate) fn fund_rebinding_scan(
        &self,
        budget: &mut Budget<'_>,
    ) -> Result<(), TypeInvariantRefusal> {
        work(budget, self.locus, self.condition.len() as u128)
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
    pub(in crate::kani::generate) fn is_empty(&self) -> bool {
        self.forms.is_empty()
    }

    #[implements("FR-015-AC-178")]
    pub(in crate::kani::generate) fn refuse_unrendered_operation(
        &self,
        context: &CheckedNodeId,
        operation: &CheckedModelOperation<'_>,
        budget: &mut Budget<'_>,
    ) -> Result<(), TypeInvariantRefusal> {
        self.for_slot(context, TypeInvariantSlot::Receiver, None, budget)?;
        for parameter in operation.parameters() {
            if let Some(target) = parameter.member_type().and_then(member_invariant_type) {
                self.for_slot(
                    target,
                    TypeInvariantSlot::Argument(parameter.name().to_owned()),
                    None,
                    budget,
                )?;
            }
        }
        if let Some(target) = operation.result().flatten().and_then(member_invariant_type) {
            self.for_slot(target, TypeInvariantSlot::Result, None, budget)?;
        }
        Ok(())
    }

    #[implements("FR-015-AC-178")]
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
    #[implements("FR-015-AC-178")]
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
            let clause_identity = match clause_member(form.clause, "identity", budget, locus)?
                .map(|value| value.node())
            {
                Some(Node::String(identity)) => identity,
                _ => &form.row.clause,
            };
            let row_bytes = row_bytes(form.row, budget, locus)?;
            let footprint = size_of::<LinkedInvariant>()
                + row_bytes
                + clause_identity.len()
                + slot_bytes(&slot);
            work(budget, locus, footprint as u128)?;
            own(budget, locus, footprint)?;
            let attribution = TypeInvariantAttribution {
                invariant: form.row.clone(),
                clause_identity: clause_identity.to_owned(),
                clause_origin: clause_provenance(form.clause, "origin", budget, locus)?,
                clause_source_span: clause_provenance(form.clause, "sourceSpan", budget, locus)?,
                slot: slot.clone(),
            };
            let occurrence = expression_occurrence(self.package, &form.row.body)
                .ok_or(TypeInvariantRefusal::Provenance)?;
            let condition = if let Some(fields) = fields {
                let mut read = ExpressionReader {
                    package: self.package,
                    receiver: &form.row.self_parameter,
                    owner: &form.row.owner,
                    fields,
                    visits: 0,
                    budget,
                    locus,
                    output: String::new(),
                };
                (read.term(form.body, 0)? == Some(PredicateType::Boolean)).then_some(read.output)
            } else {
                None
            };
            let Some(condition) = condition else {
                reserve(budget, locus, size_of::<TypeInvariantAttribution>())?;
                return Err(TypeInvariantRefusal::Unsupported(Box::new(attribution)));
            };
            if linked.len() == linked.capacity() {
                let bytes = (linked.len() + 1) * size_of::<LinkedInvariant>();
                reserve(budget, locus, bytes)?;
                linked
                    .try_reserve_exact(1)
                    .map_err(|_| TypeInvariantRefusal::Allocation { bytes })?;
            }
            linked.push(LinkedInvariant {
                attribution,
                occurrence,
                condition,
                locus,
            });
        }
        Ok(linked)
    }
}

fn expression_occurrence(
    package: &CheckedPackageV2,
    node: &CheckedNodeId,
) -> Option<CheckedOccurrence> {
    let semantic = package
        .resolved_graph()
        .nodes
        .iter()
        .find(|candidate| &candidate.node_id == node)?;
    let mut occurrences = semantic
        .occurrences
        .iter()
        .filter(|occurrence| occurrence.role == CheckedOccurrenceRole::Expression);
    let occurrence = occurrences.next()?.clone();
    occurrences.next().is_none().then_some(occurrence)
}

struct ExpressionReader<'a, 'field, 'borrow, 'budget> {
    package: &'a CheckedPackageV2,
    receiver: &'a CheckedNodeId,
    owner: &'a CheckedNodeId,
    fields: &'field [InvariantField<'field>],
    visits: usize,
    budget: &'borrow mut Budget<'budget>,
    locus: NativeJoinLocus,
    output: String,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum PredicateType {
    Boolean,
    Integer,
}

impl ExpressionReader<'_, '_, '_, '_> {
    fn term(
        &mut self,
        term: &CheckedTerm,
        depth: usize,
    ) -> Result<Option<PredicateType>, TypeInvariantRefusal> {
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
                LiteralKind::Boolean => {
                    let Some(value) = value.as_bool() else {
                        return Ok(None);
                    };
                    self.push(if value { "true" } else { "false" })?;
                    Some(PredicateType::Boolean)
                }
                LiteralKind::Integer => {
                    let Some(text) = value.as_str() else {
                        return Ok(None);
                    };
                    work(self.budget, self.locus, text.len() as u128)?;
                    let Ok(value) = text.parse::<i128>() else {
                        return Ok(None);
                    };
                    let scratch = size_of::<i128>() * 3 + 12;
                    own(self.budget, self.locus, scratch)?;
                    self.push(&crate::core::rust_literal::i128_literal(value))?;
                    Some(PredicateType::Integer)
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
        use PredicateType::{Boolean, Integer};
        if let ("filament.op.boolean.not", [argument]) = (identity, arguments.as_slice()) {
            self.push("(!")?;
            let accepted = self.term(argument, depth + 1)? == Some(Boolean);
            self.push(")")?;
            return Ok(accepted.then_some(Boolean));
        }
        let (prefix, operator, operand) = match identity {
            "filament.op.boolean.and" => ("(", " && ", Boolean),
            "filament.op.boolean.or" => ("(", " || ", Boolean),
            "filament.op.boolean.implies" => ("(!", " || ", Boolean),
            "filament.op.integer.eq" => ("(", " == ", Integer),
            "filament.op.integer.ne" => ("(", " != ", Integer),
            "filament.op.integer.lt" => ("(", " < ", Integer),
            "filament.op.integer.le" => ("(", " <= ", Integer),
            "filament.op.integer.gt" => ("(", " > ", Integer),
            "filament.op.integer.ge" => ("(", " >= ", Integer),
            _ => return Ok(None),
        };
        let [left, right] = arguments.as_slice() else {
            return Ok(None);
        };
        self.push(prefix)?;
        if self.term(left, depth + 1)? != Some(operand) {
            return Ok(None);
        }
        self.push(operator)?;
        if self.term(right, depth + 1)? != Some(operand) {
            return Ok(None);
        }
        self.push(")")?;
        Ok(Some(Boolean))
    }

    fn field(
        &mut self,
        term: &CheckedTerm,
        arguments: &[CheckedTerm],
    ) -> Result<Option<PredicateType>, TypeInvariantRefusal> {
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
                if field.bounds.is_some() {
                    self.push("i128::from(")?;
                    self.push(&field.rust_value)?;
                    self.push(")")?;
                    return Ok(Some(PredicateType::Integer));
                }
                self.push(&field.rust_value)?;
                return Ok(Some(PredicateType::Boolean));
            }
        }
        Ok(None)
    }

    fn push(&mut self, text: &str) -> Result<(), TypeInvariantRefusal> {
        append(self.budget, self.locus, &mut self.output, text)
    }
}

fn node_work(id: &CheckedNodeId) -> u128 {
    1 + id.package.len() as u128 + id.path.len() as u128
}

fn row_bytes(
    row: &TypeInvariantFormRow,
    budget: &mut Budget<'_>,
    locus: NativeJoinLocus,
) -> Result<usize, TypeInvariantRefusal> {
    let mut bytes = row.clause.len() + std::mem::size_of_val(row.applies_to.as_slice());
    for node in [&row.owner, &row.body, &row.self_parameter]
        .into_iter()
        .chain(&row.applies_to)
    {
        work(budget, locus, 1)?;
        // Path buffers are cloned. Their Arc-backed spellings and operands stay shared.
        bytes += std::mem::size_of_val(node.path.as_slice());
    }
    Ok(bytes)
}

fn slot_bytes(slot: &TypeInvariantSlot) -> usize {
    match slot {
        TypeInvariantSlot::Argument(name) => name.len(),
        TypeInvariantSlot::Receiver | TypeInvariantSlot::Result => 0,
    }
}

fn clause_member<'a>(
    clause: NodeRef<'a>,
    name: &str,
    budget: &mut Budget<'_>,
    locus: NativeJoinLocus,
) -> Result<Option<NodeRef<'a>>, TypeInvariantRefusal> {
    if let Node::Object(members) = clause.node() {
        for (key, value) in members {
            work(budget, locus, 1 + key.len() as u128 + name.len() as u128)?;
            if key == name {
                return Ok(Some(value));
            }
        }
    }
    Ok(None)
}

fn clause_provenance(
    clause: NodeRef<'_>,
    name: &str,
    budget: &mut Budget<'_>,
    locus: NativeJoinLocus,
) -> Result<Option<String>, TypeInvariantRefusal> {
    let Some(value) = clause_member(clause, name, budget, locus)? else {
        return Ok(None);
    };
    let funding = RefCell::new(ProvenanceFunding {
        budget,
        locus,
        refusal: None,
    });
    let mut output = ProvenanceOutput {
        bytes: Vec::new(),
        funding: &funding,
    };
    let mut writer = ProvenanceReservation(&funding);
    let encoded = encode_with_reservation(
        &mut output,
        &value,
        Limits::new(crate::core::artifact::MAX_GENERATED_SOURCE_BYTES as u64),
        &mut writer,
    );
    if let Some(refusal) = funding.borrow_mut().refusal.take() {
        return Err(refusal);
    }
    match encoded {
        Ok(_) => String::from_utf8(output.bytes)
            .map(Some)
            .map_err(|_| TypeInvariantRefusal::Provenance),
        Err(CanonicalError::Allocation { requested }) => {
            Err(TypeInvariantRefusal::Allocation { bytes: requested })
        }
        Err(_) => Err(TypeInvariantRefusal::Provenance),
    }
}

struct ProvenanceFunding<'a, 'b> {
    budget: &'a mut Budget<'b>,
    locus: NativeJoinLocus,
    refusal: Option<TypeInvariantRefusal>,
}

struct ProvenanceReservation<'a, 'b, 'c>(&'a RefCell<ProvenanceFunding<'b, 'c>>);

impl Reservation for ProvenanceReservation<'_, '_, '_> {
    fn reserve(&mut self, bytes: usize) -> Result<(), ReservationDenied> {
        self.request(ReservationRequest::Capacity { bytes })
    }

    fn request(&mut self, request: ReservationRequest) -> Result<(), ReservationDenied> {
        let mut held = self.0.borrow_mut();
        let locus = held.locus;
        let result = match request {
            ReservationRequest::Capacity { bytes } => reserve(held.budget, locus, bytes),
            ReservationRequest::Work { units, .. } => work(held.budget, locus, units as u128),
            ReservationRequest::Initialized { bytes, .. } => own(held.budget, locus, bytes),
            _ => Err(TypeInvariantRefusal::Provenance),
        };
        result.map_err(|refusal| {
            held.refusal = Some(refusal);
            ReservationDenied
        })
    }
}

struct ProvenanceOutput<'a, 'b, 'c> {
    bytes: Vec<u8>,
    funding: &'a RefCell<ProvenanceFunding<'b, 'c>>,
}

impl Sink for ProvenanceOutput<'_, '_, '_> {
    fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), CanonicalError> {
        let mut held = self.funding.borrow_mut();
        let locus = held.locus;
        let needed = self.bytes.len() + bytes.len();
        let result = own(held.budget, locus, bytes.len()).and_then(|()| {
            if needed > self.bytes.capacity() {
                reserve(held.budget, locus, needed)?;
                self.bytes
                    .try_reserve_exact(bytes.len())
                    .map_err(|_| TypeInvariantRefusal::Allocation { bytes: needed })?;
            }
            Ok(())
        });
        result.map_err(|refusal| {
            held.refusal = Some(refusal);
            CanonicalError::ReservationDenied { requested: needed }
        })?;
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }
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

pub(in crate::kani::generate) fn work(
    budget: &mut Budget<'_>,
    locus: NativeJoinLocus,
    units: u128,
) -> Result<(), TypeInvariantRefusal> {
    budget
        .charge(CheckedTraversalCharge::Work { units, locus })
        .map_err(budget_refusal)
}

pub(in crate::kani::generate) fn own(
    budget: &mut Budget<'_>,
    locus: NativeJoinLocus,
    bytes: usize,
) -> Result<(), TypeInvariantRefusal> {
    budget
        .charge(CheckedTraversalCharge::Storage {
            footprint: CheckedTraversalFootprint {
                logical_units: bytes as u128,
                owned_bytes: bytes as u128,
            },
            locus,
        })
        .map_err(budget_refusal)
}

pub(in crate::kani::generate) fn reserve(
    budget: &mut Budget<'_>,
    locus: NativeJoinLocus,
    bytes: usize,
) -> Result<(), TypeInvariantRefusal> {
    budget
        .charge(CheckedTraversalCharge::AllocationReservation { bytes, locus })
        .map_err(budget_refusal)
}

fn append(
    budget: &mut Budget<'_>,
    locus: NativeJoinLocus,
    output: &mut String,
    text: &str,
) -> Result<(), TypeInvariantRefusal> {
    work(budget, locus, text.len() as u128)?;
    own(budget, locus, text.len())?;
    let needed = output.len() + text.len();
    if needed > output.capacity() {
        reserve(budget, locus, needed)?;
        output
            .try_reserve_exact(text.len())
            .map_err(|_| TypeInvariantRefusal::Allocation { bytes: needed })?;
    }
    output.push_str(text);
    Ok(())
}
