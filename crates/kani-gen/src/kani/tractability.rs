//! The tractability decider and its measured table (FR-056).
//!
//! The decision sits behind one narrow interface, [`TractabilityDecider`], whose only input is
//! the [`ClauseFeatures`] value. The measured-table lookup is its one production implementation.
//! The table is data loaded from a file; no operation is named in code.

use std::{
    fmt,
    path::{Path, PathBuf},
};

use ix_trace_rs::implements;
use serde::{Deserialize, Deserializer, Serialize};

/// CG's generator version: the version of this crate.
pub const GENERATOR_VERSION: &str = env!("CARGO_PKG_VERSION");

/// CG's kernel version: the linked `filament-exact` crate's `KERNEL_VERSION`.
pub const KERNEL_VERSION: u32 = filament_exact::KERNEL_VERSION;

fn generator_version() -> String {
    GENERATOR_VERSION.to_owned()
}

const fn kernel_version() -> u32 {
    KERNEL_VERSION
}

/// Which integer encoding a negotiation selects. It is also the tractability route (FR-056): the
/// `general` and `native` keys of the measured table and the clause features.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IntegerRoute {
    /// `negotiate_kani_obligations`: the general encoding.
    General,
    /// `negotiate_kani_native_obligations`: the kernel-admitted native encoding.
    Native,
}

/// The law a division or remainder operation implements.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IntegerDivisionProfile {
    /// Quotient truncated toward zero; remainder follows the dividend's sign.
    Truncating,
    /// Quotient rounded down; remainder follows the divisor's sign.
    Floor,
    /// Remainder is non-negative and below the divisor's magnitude.
    Euclidean,
}

/// One operation of a clause and its width after range propagation.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OperationWidth {
    /// The catalog operation id.
    pub operation_id: String,
    /// The largest bit width, over its operands, of the interval range propagation yields.
    /// `None` when the operation has no integer operand or an operand's interval is unknown
    /// (it exceeds `i128`); such an operation never matches a row.
    #[serde(default)]
    pub bits: Option<u32>,
    /// Whether an integer division or modulo operation has a singleton divisor range. `None`
    /// means this operation is not a division-family operation, or its divisor range is unknown.
    #[serde(default)]
    pub divisor_constant: Option<bool>,
    /// The division/remainder law. `None` for non-division operations and unknown laws.
    #[serde(default)]
    pub division_profile: Option<IntegerDivisionProfile>,
}

/// An input's inclusive bounds.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InputBound {
    /// Inclusive lower bound.
    pub lower: i128,
    /// Inclusive upper bound.
    pub upper: i128,
    /// Whether the input is a Boolean.
    #[serde(default)]
    pub boolean: bool,
}

/// The only value a [`TractabilityDecider`] receives.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ClauseFeatures {
    /// The ordered operations of the clause.
    pub operations: Vec<OperationWidth>,
    /// The input bounds.
    pub inputs: Vec<InputBound>,
    /// The collection bound, absent when the clause has none.
    #[serde(default)]
    pub collection_bound: Option<u64>,
    /// The route of the negotiation. The key is required; there is no default route.
    pub route: IntegerRoute,
    /// CG's generator version.
    #[serde(default = "generator_version")]
    pub generator_version: String,
    /// CG's kernel version.
    #[serde(default = "kernel_version")]
    pub kernel_version: u32,
}

impl ClauseFeatures {
    /// Features on `route` at CG's own generator and kernel versions.
    #[must_use]
    pub fn new(
        route: IntegerRoute,
        operations: Vec<OperationWidth>,
        inputs: Vec<InputBound>,
        collection_bound: Option<u64>,
    ) -> Self {
        Self {
            operations,
            inputs,
            collection_bound,
            route,
            generator_version: generator_version(),
            kernel_version: kernel_version(),
        }
    }
}

/// A probe's measured verdict.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RowVerdict {
    /// The probe finished within the ceiling.
    Tractable,
    /// The probe did not finish within the ceiling.
    NotTractable,
    /// No Kani probe was run; the row records a deductive (Verus) proof held in the kernel's
    /// record, stated by the row's `verus_proof`. The decider never refuses on such a row.
    VerusProved,
}

/// What a Verus proof held in the kernel's (filament-exact's) record states for a row, and what
/// it leaves unproved. It names the record by requirement, test-case and merged-change ids, never
/// by a tool version. The decider never reads it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct VerusProof {
    /// The filament-exact requirement and test-case ids that hold the proof's statement and its
    /// run (for example `FR-405-AC-17` and `TC-953`).
    pub records: Vec<String>,
    /// The merged filament-exact changes that delivered the proof (for example
    /// `filament-exact#181`).
    pub changes: Vec<String>,
    /// The theorems of the record that state the proved part of the row.
    pub theorems: Vec<String>,
    /// Exactly what the proof states for the row.
    pub proved: String,
    /// What the proof does not state for the row.
    pub not_proved: String,
    /// What the proof assumes without proving.
    pub assumes: String,
    /// The recorded run of the proof and of its mutants, as the record states it.
    pub run: String,
}

fn required<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}

/// A measured wall-clock duration, kept as whole milliseconds so rows stay `Eq`. It reads and
/// writes seconds, integer or fractional.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WallSeconds(u64);

impl WallSeconds {
    /// Whole milliseconds.
    #[must_use]
    pub const fn millis(self) -> u64 {
        self.0
    }
}

impl<'de> Deserialize<'de> for WallSeconds {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let seconds = f64::deserialize(deserializer)?;
        if !seconds.is_finite() || seconds < 0.0 || seconds > 1.0e12 {
            return Err(serde::de::Error::custom(
                "wall_seconds must be a finite, non-negative number of seconds",
            ));
        }
        // Bounded and non-negative above, so the rounded value fits.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        Ok(Self((seconds * 1000.0).round() as u64))
    }
}

impl Serialize for WallSeconds {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // Milliseconds below 1e15 are exact in an f64.
        #[allow(clippy::cast_precision_loss)]
        serializer.serialize_f64(self.0 as f64 / 1000.0)
    }
}

/// One measured probe.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TractabilityRow {
    /// The operation ids the probe exercised: catalog ids, or, for a record row whose subject is not a
    /// catalog operation (a carrier's admission), the id that names the subject. A clause matches
    /// only a row that carries one of its own catalog operation ids.
    pub operation_ids: Vec<String>,
    /// The route the probe measured. The key is required; there is no default route.
    pub route: IntegerRoute,
    /// Optional division shape. When absent, the row matches either constant or variable divisors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub divisor_constant: Option<bool>,
    /// Optional division/remainder law. When present, the row matches only that law.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub division_profile: Option<IntegerDivisionProfile>,
    /// The operand bit width from which the probe did not finish: an operation at this width or
    /// wider is intractable.
    pub max_operand_bits: u32,
    /// The collection bound of the probe, `null` when it had none. The key is required.
    #[serde(deserialize_with = "required")]
    pub collection_bound: Option<u64>,
    /// The measured verdict.
    pub verdict: RowVerdict,
    /// Wall-clock seconds the probe took, fractional allowed; `null` exactly on a `verus_proved`
    /// row, where no Kani probe ran. The key is required.
    #[serde(deserialize_with = "required")]
    pub wall_seconds: Option<WallSeconds>,
    /// Peak memory of the probe in bytes, `null` when the runner reported none. The key is
    /// required.
    #[serde(deserialize_with = "required")]
    pub peak_bytes: Option<u64>,
    /// The Kani version the probe ran under, when the row records one. Optional: a row recorded
    /// without tool versions (QSL-406, EA-49) loads, and a version never selects a row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kani_version: Option<String>,
    /// The CBMC version the probe ran under, when the row records one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cbmc_version: Option<String>,
    /// The solver version the probe ran under, when the row records one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub solver_version: Option<String>,
    /// Where the measurement came from, when it was not taken by CG's own generated harness
    /// (a row copied from the kernel's record names that record). A provenance never selects a
    /// row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<String>,
    /// The Verus proof the kernel's record holds for this row, when it holds one. It never
    /// changes the row's Kani `verdict`, and the decider never reads it; it is required on a
    /// `verus_proved` row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verus_proof: Option<VerusProof>,
    /// The generator version the probe ran against.
    pub generator_version: String,
    /// The kernel version the probe ran against.
    pub kernel_version: u32,
}

impl TractabilityRow {
    /// Why the row contradicts its verdict: a Kani verdict needs the probe's wall time, and a
    /// `verus_proved` verdict needs its proof and records no Kani measurement.
    fn inconsistency(&self) -> Option<&'static str> {
        match self.verdict {
            RowVerdict::VerusProved if self.verus_proof.is_none() => {
                Some("a verus_proved row needs a verus_proof")
            }
            RowVerdict::VerusProved if self.wall_seconds.is_some() || self.peak_bytes.is_some() => {
                Some("a verus_proved row records no Kani wall_seconds or peak_bytes")
            }
            RowVerdict::Tractable | RowVerdict::NotTractable if self.wall_seconds.is_none() => {
                Some("a Kani verdict row needs wall_seconds")
            }
            _ => None,
        }
    }

    fn is_current(&self, features: &ClauseFeatures) -> bool {
        self.route == features.route
            && self.generator_version == features.generator_version
            && self.kernel_version == features.kernel_version
    }
}

/// Why a clause is not run.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NotTractable {
    /// The refused operation id.
    pub operation_id: String,
    /// Its width in bits.
    pub width_bits: u32,
}

/// A matching historical `not_tractable` row that must be refreshed before a decided run.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StaleNotTractable {
    /// The operation and width selected by the stale row.
    pub reason: NotTractable,
    /// The full historical row that matched.
    pub evidence_row: Box<TractabilityRow>,
}

/// A decider's answer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Decision {
    /// Generate and execute the clause.
    Run,
    /// Refuse the clause before generation.
    Refuse {
        /// The refused operation and its width.
        reason: NotTractable,
        /// The measured row that justifies the refusal.
        evidence_row: Box<TractabilityRow>,
    },
}

/// The tractability decider: the clause features in, `Run` or `Refuse` out.
///
/// The parameter is the feature value alone, so an implementation cannot reach the clause body,
/// the package or the filesystem (FR-056-AC-1).
pub trait TractabilityDecider {
    /// Decide one clause.
    fn decide(&self, features: &ClauseFeatures) -> Decision;

    /// Return matching stale `not_tractable` evidence for a decided scalar run, if available.
    ///
    /// Custom deciders need not supply measured-table history, so the default is no stale
    /// evidence. The shipped table overrides this using the same route, operation, width and
    /// ordering rule as [`Self::decide`].
    fn stale_not_tractable(&self, _features: &ClauseFeatures) -> Option<StaleNotTractable> {
        None
    }
}

/// A table that fails to load.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TractabilityLoadError {
    /// The file is missing or unreadable.
    Unreadable {
        /// The requested path.
        path: PathBuf,
        /// The operating system's message.
        message: String,
    },
    /// The file is not a JSON array.
    NotATable {
        /// The requested path.
        path: PathBuf,
        /// The parser's message.
        message: String,
    },
    /// One row is malformed.
    MalformedRow {
        /// The requested path.
        path: PathBuf,
        /// Zero-based row index.
        row: usize,
        /// The parser's message.
        message: String,
    },
}

impl fmt::Display for TractabilityLoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable { path, message } => {
                write!(
                    formatter,
                    "tractability table {}: {message}",
                    path.display()
                )
            }
            Self::NotATable { path, message } => write!(
                formatter,
                "tractability table {} is not a JSON array of rows: {message}",
                path.display()
            ),
            Self::MalformedRow { path, row, message } => write!(
                formatter,
                "tractability table {} row {row}: {message}",
                path.display()
            ),
        }
    }
}

impl std::error::Error for TractabilityLoadError {}

/// The measured table: one row per measured probe, in file order.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TractabilityTable {
    rows: Vec<TractabilityRow>,
}

impl TractabilityTable {
    /// The empty table: every clause runs.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// A table of `rows`.
    #[must_use]
    pub fn from_rows(rows: Vec<TractabilityRow>) -> Self {
        Self { rows }
    }

    /// The rows, in file order.
    #[must_use]
    pub fn rows(&self) -> &[TractabilityRow] {
        &self.rows
    }

    /// Load the table at `path`: a JSON array of rows. A missing file, an unreadable file or any
    /// malformed row is an error naming the path (and the row); nothing is skipped.
    ///
    /// # Errors
    ///
    /// [`TractabilityLoadError`] as described above.
    pub fn load(path: &Path) -> Result<Self, TractabilityLoadError> {
        let bytes = std::fs::read(path).map_err(|error| TractabilityLoadError::Unreadable {
            path: path.to_owned(),
            message: error.to_string(),
        })?;
        Self::parse(path, &bytes)
    }

    /// The measured row of the general `rt::Integer` scalar route (IR-1530), embedded from
    /// `docs/qualification/ir1530-general-route-scalar-table.json`, the single source. A caller
    /// passes it to the decided run wrappers to opt in to the refusal (FR-056-AC-15).
    ///
    /// # Errors
    ///
    /// [`TractabilityLoadError`] if the embedded file is malformed (a build defect a test pins).
    pub fn shipped_general_route_scalar() -> Result<Self, TractabilityLoadError> {
        Self::parse(
            Path::new("docs/qualification/ir1530-general-route-scalar-table.json"),
            include_bytes!("../../../../docs/qualification/ir1530-general-route-scalar-table.json"),
        )
    }

    fn parse(path: &Path, bytes: &[u8]) -> Result<Self, TractabilityLoadError> {
        let values: Vec<serde_json::Value> =
            serde_json::from_slice(bytes).map_err(|error| TractabilityLoadError::NotATable {
                path: path.to_owned(),
                message: error.to_string(),
            })?;
        let rows = values
            .into_iter()
            .enumerate()
            .map(|(row, value)| {
                serde_json::from_value(value).map_err(|error| TractabilityLoadError::MalformedRow {
                    path: path.to_owned(),
                    row,
                    message: error.to_string(),
                })
            })
            .collect::<Result<Vec<TractabilityRow>, _>>()?;
        for (row, value) in rows.iter().enumerate() {
            if let Some(message) = value.inconsistency() {
                return Err(TractabilityLoadError::MalformedRow {
                    path: path.to_owned(),
                    row,
                    message: message.to_owned(),
                });
            }
        }
        Ok(Self { rows })
    }
}

impl TractabilityDecider for TractabilityTable {
    /// Refuse when some operation of the clause appears in a current `not_tractable` row whose
    /// `max_operand_bits` is at most that operation's width: a row at `B` bits says the
    /// operation is intractable at `B` bits and wider. An operation with no known width never
    /// matches. Of several qualifying rows the smallest `max_operand_bits` wins, then file
    /// order, then the clause's operation order.
    fn decide(&self, features: &ClauseFeatures) -> Decision {
        self.matching_not_tractable(features, false).map_or(
            Decision::Run,
            |(row, operation, bits)| Decision::Refuse {
                reason: NotTractable {
                    operation_id: operation.to_owned(),
                    width_bits: bits,
                },
                evidence_row: Box::new(row.clone()),
            },
        )
    }

    #[implements("FR-056-AC-18")]
    fn stale_not_tractable(&self, features: &ClauseFeatures) -> Option<StaleNotTractable> {
        self.matching_not_tractable(features, true)
            .map(|(row, operation, bits)| StaleNotTractable {
                reason: NotTractable {
                    operation_id: operation.to_owned(),
                    width_bits: bits,
                },
                evidence_row: Box::new(row.clone()),
            })
    }
}

impl TractabilityTable {
    fn matching_not_tractable<'a, 'f>(
        &'a self,
        features: &'f ClauseFeatures,
        stale: bool,
    ) -> Option<(&'a TractabilityRow, &'f str, u32)> {
        let mut best: Option<(&TractabilityRow, &str, u32)> = None;
        for row in &self.rows {
            if row.route != features.route
                || row.verdict != RowVerdict::NotTractable
                || row.is_current(features) == stale
            {
                continue;
            }
            let Some((operation, bits)) = features.operations.iter().find_map(|operation| {
                let bits = operation.bits?;
                (bits >= row.max_operand_bits
                    && row.operation_ids.contains(&operation.operation_id)
                    && row
                        .divisor_constant
                        .is_none_or(|constant| operation.divisor_constant == Some(constant))
                    && row
                        .division_profile
                        .is_none_or(|profile| operation.division_profile == Some(profile)))
                .then_some((operation.operation_id.as_str(), bits))
            }) else {
                continue;
            };
            // A later row replaces the best only with strictly fewer bits, so file order breaks
            // ties.
            if best.is_none_or(|(held, ..)| row.max_operand_bits < held.max_operand_bits) {
                best = Some((row, operation, bits));
            }
        }
        best
    }
}

/// The options of a generation request that FR-056 reads.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GenerationOptions {
    /// Path of the measured table. Absent: no table is loaded and every clause runs.
    pub tractability_table: Option<PathBuf>,
}

impl GenerationOptions {
    /// Load the table the options name, or the empty table when none is named. A named path that
    /// fails to load is an error, never an empty table.
    ///
    /// # Errors
    ///
    /// [`TractabilityLoadError`] from [`TractabilityTable::load`].
    pub fn load_table(&self) -> Result<TractabilityTable, TractabilityLoadError> {
        self.tractability_table
            .as_deref()
            .map_or_else(|| Ok(TractabilityTable::empty()), TractabilityTable::load)
    }
}

#[cfg(test)]
mod tests {
    use crate::oracle::clause::interval_bits;

    #[test]
    fn interval_bits_follow_the_spec_definition() {
        assert_eq!(interval_bits(0, (1_i128 << 32) - 1), 32);
        assert_eq!(interval_bits(0, 1_i128 << 32), 33);
        assert_eq!(interval_bits(0, (1_i128 << 64) - 1), 64);
        assert_eq!(interval_bits(0, 1_i128 << 64), 65);
        assert_eq!(interval_bits(0, (1_i128 << 63) - 1), 63);
        assert_eq!(interval_bits(-128, 127), 8);
        assert_eq!(interval_bits(-129, 0), 9);
        assert_eq!(interval_bits(-1, 0), 1);
        assert_eq!(interval_bits(i128::MIN, i128::MAX), 128);
    }
}
