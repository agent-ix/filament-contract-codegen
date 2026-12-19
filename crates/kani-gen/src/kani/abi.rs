//! The Kani subject ABI vocabulary: binding roles, primitive types, integer bounds, the solver
//! choice and the adapter option vector.

use filament_contract_model::{IntegerDomain, OverflowPolicy};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};

use crate::oracle::operator_catalog::{OperandOrder, Operator, ScalarKaniOperator};

/// Cargo dependency alias shared by generation and the staged proof runner (FR-017-AC-74).
pub const USER_CRATE_ALIAS: &str = "filament_user_crate";

/// The unwind policy retained with a generated Kani request and identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KaniUnwind {
    /// Pass an explicit bounded unwind count to Kani.
    Explicit(u32),
    /// Let Kani use its toolchain default without passing an unwind option.
    ToolchainDefault,
}

const TOOLCHAIN_DEFAULT_UNWIND_WIRE: &str = "toolchain_default";

impl Serialize for KaniUnwind {
    #[implements("FR-833-AC-29")]
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match self {
            Self::Explicit(bound) => serializer.serialize_u32(*bound),
            Self::ToolchainDefault => serializer.serialize_str(TOOLCHAIN_DEFAULT_UNWIND_WIRE),
        }
    }
}

impl<'de> Deserialize<'de> for KaniUnwind {
    #[implements("FR-833-AC-29")]
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct KaniUnwindVisitor;

        impl serde::de::Visitor<'_> for KaniUnwindVisitor {
            type Value = KaniUnwind;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(
                    formatter,
                    "an explicit unwind integer or {TOOLCHAIN_DEFAULT_UNWIND_WIRE:?}"
                )
            }

            fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                u32::try_from(value)
                    .map(KaniUnwind::Explicit)
                    .map_err(E::custom)
            }

            fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                u32::try_from(value)
                    .map(KaniUnwind::Explicit)
                    .map_err(E::custom)
            }

            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                if value == TOOLCHAIN_DEFAULT_UNWIND_WIRE {
                    Ok(KaniUnwind::ToolchainDefault)
                } else {
                    Err(E::unknown_variant(value, &[TOOLCHAIN_DEFAULT_UNWIND_WIRE]))
                }
            }
        }

        deserializer.deserialize_any(KaniUnwindVisitor)
    }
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
        /// The finite value limits supplied to generated scalar harnesses.
        pub const SCALAR_HARNESS_LIMITS: filament_exact::ValueLimits =
            filament_exact::ValueLimits { $($field: $value),+ };

        pub(crate) fn scalar_limit_fields(
            limits: &filament_exact::ValueLimits,
        ) -> impl Iterator<Item = (&'static str, u64)> {
            let filament_exact::ValueLimits { $($field),+ } = *limits;
            [$( (stringify!($field), $field) ),+].into_iter()
        }
    };
}

scalar_harness_limits! {
    integer_bits: 65_536,
    decimal_digits: 16_384,
    scale_expansion: 4_096,
    text_input_bytes: 1_048_576,
    text_scalars: 1_048_576,
    normalized_scalars: 4_194_304,
    unit_edges: 1_024,
    value_occurrences: 1_048_576,
}

/// Maximum temporary and retained operation bytes for a generated scalar harness.
pub const SCALAR_HARNESS_STORAGE_BYTES: u64 = 16 * 1024 * 1024;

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
    options.extend([
        "--harness".to_owned(),
        harness.to_owned(),
        "--exact".to_owned(),
    ]);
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
        assert!(!default
            .iter()
            .any(|argument| argument == "--default-unwind"));
    }

    #[trace("FR-022-AC-31", "FR-833-AC-29")]
    #[test]
    fn explicit_unwind_keeps_numeric_wire_and_default_has_stable_string_wire() {
        let explicit = serde_json::to_value(KaniUnwind::Explicit(1)).unwrap();
        assert_eq!(explicit, serde_json::json!(1));
        assert_eq!(
            serde_json::from_value::<KaniUnwind>(explicit).unwrap(),
            KaniUnwind::Explicit(1)
        );

        let default = serde_json::to_value(KaniUnwind::ToolchainDefault).unwrap();
        assert_eq!(default, serde_json::json!("toolchain_default"));
        assert_eq!(
            serde_json::from_value::<KaniUnwind>(default).unwrap(),
            KaniUnwind::ToolchainDefault
        );
    }
}

/// `value` as a readable snake-case name component of at most 12 characters.
pub fn readable_component(value: &str) -> String {
    crate::core::naming::readable_name_component(value, 12)
}
