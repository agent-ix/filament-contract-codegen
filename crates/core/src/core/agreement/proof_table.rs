// SPDX-License-Identifier: AGPL-3.0-or-later

/// Representation and operand relationships checked by a machine harness.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Domain {
    /// Completed Boolean operands.
    Bool,
    /// Two inline signed integers.
    I128,
    /// One inline signed integer.
    I128Unary,
    /// An inline integer and target interval.
    Narrow,
    /// Addition with representable output extrema.
    Add,
    /// Subtraction with representable output extrema.
    Sub,
    /// Negation excluding the minimum inline integer.
    Negate,
    /// Signed 64-bit operands and a product representable in signed 64 bits.
    I64Product,
}

/// The public evaluator entry the emitted expression preserves.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExactFunction {
    /// `evaluate_boolean` after the operands have evaluated.
    Boolean,
    /// `evaluate_integer_arithmetic` with its target-domain decision.
    IntegerArithmetic,
    /// `order_numbers` with checked integer operands.
    IntegerOrder,
    /// The FSL scalar equality planner and checked evaluation.
    Equality,
}

/// The evidence connecting a machine expression to Exact.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProofEvidence {
    /// The generated obligation compares the expression with the public entry.
    Direct(ExactFunction),
    /// A separate Exact proof connects the native and public paths.
    Bridge {
        /// The public evaluator entry used by the bridge.
        function: ExactFunction,
        /// Exact's native-to-public proof selector.
        selector: &'static str,
        /// Whether the bridge takes signed 64-bit operands.
        signed_i64: bool,
    },
    /// An outstanding link to the public evaluator.
    Pending,
}

impl ProofEvidence {
    pub(super) fn admits(self, operands: &[(i128, i128)]) -> bool {
        match self {
            Self::Direct(_)
            | Self::Bridge {
                signed_i64: false, ..
            } => true,
            Self::Bridge {
                signed_i64: true, ..
            } => operands
                .iter()
                .all(|&(lo, hi)| i64::try_from(lo).is_ok() && i64::try_from(hi).is_ok()),
            Self::Pending => false,
        }
    }
}

/// A generated machine expression, its operand domain and proof dependencies.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AgreementRow {
    operation: &'static str,
    domain: Domain,
    selector: &'static str,
    control: &'static str,
    evidence: ProofEvidence,
}

impl AgreementRow {
    /// The checked operation and any law encoded by its catalog key.
    pub const fn operation(&self) -> &'static str {
        self.operation
    }

    /// The representation and operand domain used by the proof.
    pub const fn domain(&self) -> Domain {
        self.domain
    }

    pub(super) fn arity(&self) -> usize {
        match self.domain {
            Domain::Negate | Domain::I128Unary => 1,
            Domain::Bool if self.operation == "boolean.not" => 1,
            Domain::Bool
            | Domain::I128
            | Domain::Narrow
            | Domain::Add
            | Domain::Sub
            | Domain::I64Product => 2,
        }
    }

    /// The generated agreement obligation's selector.
    pub const fn selector(&self) -> &'static str {
        self.selector
    }

    /// The selector of its deliberately wrong expression.
    pub const fn control(&self) -> &'static str {
        self.control
    }

    /// Evidence connecting the expression to the public evaluator.
    pub const fn evidence(&self) -> ProofEvidence {
        self.evidence
    }

    /// Render the exact fragment shared by production and qualification.
    /// Qualification can render pending rows. Production must establish an
    /// admitted domain through `encoding` first.
    pub fn render(&self, left: &str, right: &str) -> Option<String> {
        super::super::machine::expression(self.operation, left, right)
    }
}

const fn row(
    operation: &'static str,
    domain: Domain,
    selector: &'static str,
    control: &'static str,
    evidence: ProofEvidence,
) -> AgreementRow {
    AgreementRow {
        operation,
        domain,
        selector,
        control,
        evidence,
    }
}

const fn integer_bridge(function: ExactFunction, selector: &'static str) -> ProofEvidence {
    ProofEvidence::Bridge {
        function,
        selector,
        signed_i64: true,
    }
}

const ORDER: ProofEvidence = integer_bridge(ExactFunction::IntegerOrder, "ordering");
const INT_EQ: ProofEvidence = integer_bridge(ExactFunction::Equality, "integer_equality");
const BOOL_EQ: ProofEvidence = ProofEvidence::Bridge {
    function: ExactFunction::Equality,
    selector: "boolean_equality",
    signed_i64: false,
};
const BOOL: ProofEvidence = ProofEvidence::Direct(ExactFunction::Boolean);

/// Generated machine proof definitions and their public Exact dependencies.
pub const PROOFS: &[AgreementRow] = &[
    row(
        "integer.add",
        Domain::Add,
        "add",
        "bad_add",
        integer_bridge(ExactFunction::IntegerArithmetic, "add"),
    ),
    row(
        "integer.sub",
        Domain::Sub,
        "sub",
        "bad_sub",
        integer_bridge(ExactFunction::IntegerArithmetic, "subtract"),
    ),
    row(
        "integer.negate",
        Domain::Negate,
        "negate",
        "bad_negate",
        integer_bridge(ExactFunction::IntegerArithmetic, "negate"),
    ),
    row(
        "integer.mul",
        Domain::I64Product,
        "mul",
        "bad_mul",
        ProofEvidence::Pending,
    ),
    row("integer.lt", Domain::I128, "lt", "bad_lt", ORDER),
    row("integer.le", Domain::I128, "le", "bad_le", ORDER),
    row("integer.gt", Domain::I128, "gt", "bad_gt", ORDER),
    row("integer.ge", Domain::I128, "ge", "bad_ge", ORDER),
    row("integer.eq", Domain::I128, "eq", "bad_eq", INT_EQ),
    row("integer.ne", Domain::I128, "ne", "bad_ne", INT_EQ),
    row(
        "numeric.convert",
        Domain::I128Unary,
        "convert",
        "bad_convert",
        ProofEvidence::Pending,
    ),
    row(
        "numeric.narrow",
        Domain::Narrow,
        "narrow",
        "bad_narrow",
        ProofEvidence::Pending,
    ),
    row(
        "boolean.eq",
        Domain::Bool,
        "boolean_eq",
        "boolean_bad_eq",
        BOOL_EQ,
    ),
    row(
        "boolean.ne",
        Domain::Bool,
        "boolean_ne",
        "boolean_bad_ne",
        BOOL_EQ,
    ),
    row(
        "boolean.and",
        Domain::Bool,
        "boolean_and",
        "boolean_bad_and",
        BOOL,
    ),
    row(
        "boolean.or",
        Domain::Bool,
        "boolean_or",
        "boolean_bad_or",
        BOOL,
    ),
    row(
        "boolean.not",
        Domain::Bool,
        "boolean_not",
        "boolean_bad_not",
        BOOL,
    ),
    row(
        "boolean.implies",
        Domain::Bool,
        "boolean_implies",
        "boolean_bad_implies",
        BOOL,
    ),
];

/// Agreement proof for composing a proved equality prefix with one additional field.
pub const COMPOSITE_EQUALITY_STEP: &str = "composite_eq_step";

/// Deliberately wrong form for the composite equality step proof.
pub const COMPOSITE_EQUALITY_STEP_CONTROL: &str = "composite_eq_step_drop_last";
