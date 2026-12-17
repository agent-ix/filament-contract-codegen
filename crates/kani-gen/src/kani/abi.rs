//! The Kani subject ABI vocabulary: binding roles, primitive types, integer bounds, the solver
//! choice and the adapter option vector.

use filament_contract_model::{IntegerDomain, OverflowPolicy};
use serde::{Deserialize, Serialize};

use crate::oracle::operator_catalog::{OperandOrder, Operator, ScalarKaniOperator};

/// Cargo dependency alias shared by generation and the staged proof runner (FR-017-AC-74).
pub const USER_CRATE_ALIAS: &str = "filament_user_crate";

/// The unwind policy retained with a generated Kani request and identity.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "bound", rename_all = "snake_case")]
pub enum KaniUnwind {
    /// Pass an explicit bounded unwind count to Kani.
    Explicit(u32),
    /// Let Kani use its toolchain default without passing an unwind option.
    ToolchainDefault,
}

impl KaniUnwind {
    /// Return the explicit bound, if the request selected one.
    pub const fn explicit_bound(self) -> Option<u32> {
        match self {
            Self::Explicit(bound) => Some(bound),
            Self::ToolchainDefault => None,
        }
    }

    /// Whether an explicit bound falls within the supported range.
    pub const fn is_valid(self, maximum: u32) -> bool {
        match self {
            Self::Explicit(bound) => bound > 0 && bound <= maximum,
            Self::ToolchainDefault => true,
        }
    }
}

impl From<u32> for KaniUnwind {
    fn from(bound: u32) -> Self {
        Self::Explicit(bound)
    }
}

impl std::fmt::Display for KaniUnwind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Explicit(bound) => write!(formatter, "explicit({bound})"),
            Self::ToolchainDefault => formatter.write_str("toolchain-default"),
        }
    }
}

// Construct and destructure the Exact type exhaustively so an added field must be rendered.
macro_rules! scalar_harness_limits {
    ($($field:ident: $value:expr),+ $(,)?) => {
        /// The accounting limits supplied to every generated scalar harness meter.
        pub const SCALAR_HARNESS_LIMITS: filament_exact::ScalarLimits =
            filament_exact::ScalarLimits { $($field: $value),+ };

        pub(crate) fn scalar_limit_fields(
            limits: &filament_exact::ScalarLimits,
        ) -> impl Iterator<Item = (&'static str, u64)> {
            let filament_exact::ScalarLimits { $($field),+ } = *limits;
            [$( (stringify!($field), $field) ),+].into_iter()
        }
    };
}

scalar_harness_limits! {
    integer_bits: u64::MAX,
    decimal_digits: u64::MAX,
    scale_expansion: u64::MAX,
    text_input_bytes: u64::MAX,
    text_scalars: u64::MAX,
    normalized_scalars: u64::MAX,
    unit_edges: u64::MAX,
    value_occurrences: u64::MAX,
    work_units: u64::MAX,
    result_units: u64::MAX,
    projection_bytes: u64::MAX,
}

/// Operand count for the catalog's integer scalar Kani profile.
///
/// The catalog owns both operation admission and operand order. The exhaustive typed profile
/// match prevents adding a catalog projection from silently expanding scalar replay support.
pub fn integer_scalar_operand_count(identity: &str) -> Option<usize> {
    let entry = Operator::from_identity(identity)?.entry();
    match entry.scalar_kani? {
        ScalarKaniOperator::Add
        | ScalarKaniOperator::Subtract
        | ScalarKaniOperator::Multiply
        | ScalarKaniOperator::Negate
        | ScalarKaniOperator::Divide
        | ScalarKaniOperator::Remainder
        | ScalarKaniOperator::Modulo => {}
    }
    Some(match entry.operands {
        OperandOrder::Unary => 1,
        OperandOrder::LeftThenRight => 2,
    })
}

/// Position of one primitive dependency in the generated subject ABI.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KaniBindingRole {
    /// A copied current/pre value passed to the customer subject.
    Argument,
    /// A copied post-state value returned by the customer subject.
    Result,
}

/// Rust primitive used for one generated Kani subject binding.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KaniPrimitiveType {
    /// Rust `bool`.
    Boolean,
    /// Rust `i64`.
    I64,
}

impl KaniPrimitiveType {
    pub const fn source_name(self) -> &'static str {
        match self {
            Self::Boolean => "bool",
            Self::I64 => "i64",
        }
    }
}

/// Exact checked IR domain retained for one bounded-integer binding.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct KaniIntegerBounds {
    /// Signed or unsigned checked IR domain.
    pub domain: IntegerDomain,
    /// Inclusive checked minimum.
    pub minimum: i64,
    /// Inclusive checked maximum.
    pub maximum: i64,
    /// Checked overflow policy; generation never replaces it.
    pub overflow: OverflowPolicy,
}

/// Supported solver choice for the Kani adapter.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KaniSolver {
    /// Kani's CaDiCaL SAT solver.
    Cadical,
}

impl KaniSolver {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cadical => "cadical",
        }
    }
}

pub fn i64_literal(value: i64) -> String {
    match value {
        i64::MIN => "i64::MIN".to_owned(),
        i64::MAX => "i64::MAX".to_owned(),
        _ => format!("{value}_i64"),
    }
}

/// The proof option vector of a harness: function contracts, the exact harness, the explicit unwind
/// and solver, and the regular output format, with no concrete-playback option, so the backend
/// keeps its formula slicing.
pub fn adapter_options(
    harness: &str,
    unwind: impl Into<KaniUnwind>,
    solver: KaniSolver,
    uses_stubbing: bool,
) -> Vec<String> {
    let unwind = unwind.into();
    let mut options = vec!["-Z".to_owned(), "function-contracts".to_owned()];
    if uses_stubbing {
        options.extend(["-Z".to_owned(), "stubbing".to_owned()]);
    }
    options.extend(["--harness".to_owned(), harness.to_owned(), "--exact".to_owned()]);
    if let KaniUnwind::Explicit(bound) = unwind {
        options.extend(["--unwind".to_owned(), bound.to_string()]);
    }
    options.extend([
        "--solver".to_owned(),
        solver.as_str().to_owned(),
        "--output-format".to_owned(),
        "regular".to_owned(),
    ]);
    options
}

/// The witness option vector of a harness: the proof vector with `-Z concrete-playback` inserted
/// immediately before `--harness` and `--concrete-playback print` appended last.
pub fn witness_options(
    harness: &str,
    unwind: impl Into<KaniUnwind>,
    solver: KaniSolver,
    uses_stubbing: bool,
) -> Vec<String> {
    let mut options = adapter_options(harness, unwind, solver, uses_stubbing);
    let at = options
        .iter()
        .position(|option| option == "--harness")
        .unwrap_or(options.len());
    options.splice(at..at, ["-Z".to_owned(), "concrete-playback".to_owned()]);
    options.extend(["--concrete-playback".to_owned(), "print".to_owned()]);
    options
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;

    #[trace("FR-833-AC-29")]
    #[test]
    fn explicit_and_default_policies_have_distinct_cli_vectors() {
        let explicit = adapter_options(
            "controls::check",
            KaniUnwind::Explicit(7),
            KaniSolver::Cadical,
            false,
        );
        assert!(explicit.windows(2).any(|pair| pair == ["--unwind", "7"]));

        let default = adapter_options(
            "controls::check",
            KaniUnwind::ToolchainDefault,
            KaniSolver::Cadical,
            false,
        );
        assert!(!default.iter().any(|argument| argument == "--unwind"));
        assert!(!default.iter().any(|argument| argument == "--default-unwind"));
    }
}

/// `value` as a readable snake-case name component of at most 12 characters.
pub fn readable_component(value: &str) -> String {
    crate::core::naming::readable_name_component(value, 12)
}
