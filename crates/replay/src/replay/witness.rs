//! Reads a real Kani concrete-playback transcript against the generator's own persisted
//! obligation schema (Linear IR-211, IR-92).
//!
//! A `cargo kani --concrete-playback print` block retains only the untyped bytes Kani handed to
//! each `kani::any()` call, in call order. The Kani output reader selects and parses that block;
//! this module types its entries with
//! [`crate::kani::identity::KaniObligationIdentity::arguments`]: the bindings
//! `src/kani/generate/clause.rs`'s `abi()` partitions into `role: KaniBindingRole::Argument`, in the
//! exact order `symbolic_arguments` walks to emit one `kani::any()` call per binding. `render()`
//! builds `identity.arguments` from that same `abi.arguments` slice and `symbolic_arguments` is
//! called with that identical slice, so position *i* of `identity.arguments` is position *i* of
//! the emitted `kani::any()` calls, which is position *i* of the concrete bytes Kani's playback
//! records.
//!
//! The block selection, the refusal codes and the rendered-value cross-check preserve the
//! witness reader's behavior while keeping Kani wording in the output reader.
//!
//! The values come out as [`fsl_replay::WitnessValue`], the type FSL's replay envelope carries,
//! so [`crate::replay::function`] hands them to FSL without a conversion. The output reader
//! handles Kani's transcript grammar; FSL's `Witness::decode` reads a different grammar.
//!
//! [`decode_falsification`] also checks the transcript's own claimed identity: a transcript from
//! a sibling obligation over the same operation (same union ABI, hence the same arity and byte
//! widths) would otherwise decode cleanly under the wrong identity. It refuses
//! (`cg_witness_harness_identity_mismatch`) when the harness the transcript names is not the
//! caller's declared `{module_symbol}::{harness_symbol}`: every harness this crate renders lives
//! in `mod {module_symbol} { fn {harness_symbol}() }` and Kani's `Test generated for harness`
//! line names a harness by its qualified path.
//!
//! It does not validate a decoded value against its IR domain ([`first_out_of_domain`] does) or
//! replay it ([`crate::replay::function`] does).

mod clause_arguments;
mod collection_operation;

use std::collections::BTreeSet;

use fsl_replay_base::witness::WitnessValue;
use ix_trace_rs::implements;

use crate::core::typed_value::{TypedValueIdentity, TypedValueKindIdentity, TypedValueSlot};
use crate::kani::{
    abi::{KaniBindingRole, KaniPrimitiveType},
    identity::{
        COLLECTION_PRECONDITION_TOTALITY_MESSAGE, KaniV2ClauseObligationHarness, ObligationBinding,
    },
    output::playback::{Playback, PlaybackRefusal, WitnessDecodeLimits},
    terminal::ReplaySettlement,
};

/// Why a persisted argument schema could not type a Kani playback.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DecodeFailure {
    /// Stable machine-readable cause code.
    pub code: String,
    /// The source or input identity that first caused the refusal.
    pub source_id: String,
    /// Refusal context, including the limit when a bound was exceeded.
    pub context: String,
}

#[implements("FR-054-AC-19", "FR-054-AC-20", "FR-025-AC-19")]
fn decimal_witness(
    coefficient: i128,
    minimum: i64,
    maximum: i64,
    scale: u32,
) -> Option<WitnessValue> {
    if !(i128::from(minimum)..=i128::from(maximum)).contains(&coefficient) {
        return None;
    }
    Some(WitnessValue::Decimal {
        coefficient: filament_exact::Integer::from(coefficient),
        scale: filament_exact::Integer::from(u64::from(scale)),
    })
}

impl DecodeFailure {
    pub fn new(code: &str, source_id: &str, context: &str) -> Self {
        Self {
            code: code.to_owned(),
            source_id: source_id.to_owned(),
            context: context.to_owned(),
        }
    }
}

impl From<PlaybackRefusal> for DecodeFailure {
    fn from(refusal: PlaybackRefusal) -> Self {
        Self {
            code: refusal.code.as_str().to_owned(),
            source_id: refusal.source_id,
            context: refusal.context,
        }
    }
}

impl<'a> From<&'a DecodeFailure> for ReplaySettlement<'a> {
    fn from(_: &'a DecodeFailure) -> Self {
        Self::CgDefect
    }
}

#[cfg(test)]
pub const fn unbounded_decode_limits() -> WitnessDecodeLimits {
    WitnessDecodeLimits {
        bytes: usize::MAX,
        values: usize::MAX,
    }
}

/// Why the generator's persisted argument schema could not be used to type a transcript.
#[derive(Clone, Debug, Eq, PartialEq)]
enum WitnessSchemaError {
    /// A binding in [`crate::kani::identity::KaniObligationIdentity::arguments`] is not
    /// [`KaniBindingRole::Argument`].
    ///
    /// `identity.arguments` is built by `src/kani/generate/clause.rs`'s `abi()` partitioning on
    /// exactly this role, so every generator-emitted identity satisfies this already; this is a
    /// named refusal rather than an unwrap, panic, or silent skip, because a schema built from a
    /// non-argument binding would silently mistype a `kani::any()` position instead of refusing
    /// to build one at all.
    NonArgumentBinding {
        /// The offending binding's generated identifier.
        identifier: String,
    },
}

/// The argument identifiers and primitive types of `arguments`, in order, refusing with
/// [`WitnessSchemaError::NonArgumentBinding`] rather than including a binding that does not
/// correspond to a `kani::any()` call.
fn argument_types(
    arguments: &[ObligationBinding],
) -> Result<Vec<(&str, KaniPrimitiveType)>, WitnessSchemaError> {
    arguments
        .iter()
        .map(|binding| {
            if binding.role == KaniBindingRole::Argument {
                Ok((binding.identifier.as_str(), binding.primitive_type))
            } else {
                Err(WitnessSchemaError::NonArgumentBinding {
                    identifier: binding.identifier.clone(),
                })
            }
        })
        .collect()
}

/// The exact byte width Kani's concrete playback encodes for `primitive`.
///
/// The match has no wildcard arm: a third [`KaniPrimitiveType`] variant fails this function to
/// compile instead of guessing a width.
const fn byte_width(primitive: KaniPrimitiveType) -> usize {
    match primitive {
        KaniPrimitiveType::Boolean => 1,
        KaniPrimitiveType::I64 => 8,
    }
}

/// Decodes a parsed Kani assertion playback into typed values, using this
/// obligation's own persisted argument schema.
///
/// `harness_symbol`, `module_symbol` and `arguments` are the three fields of one
/// [`crate::kani::identity::KaniObligationIdentity`] this join needs; the function takes them
/// directly so a caller holding only the persisted `identity.{harnessSymbol,moduleSymbol,
/// arguments}` JSON fields can call it.
///
/// `playback` comes from [`crate::kani::output::playback::parse_assertion_playback`]. `limits` is required; it must
/// match or tighten the reader's limits. Every failure is a named [`DecodeFailure`]:
/// `cg_witness_decode_bytes_limit`, `cg_witness_decode_values_limit`,
/// `cg_witness_schema_non_argument_binding`,
/// `cg_witness_schema_duplicate_binding` (a name bound twice),
/// `cg_witness_harness_identity_mismatch` (a different harness), or bytes that do not fit the schema
/// (`kani_witness_arity_mismatch`, `kani_witness_width_mismatch`,
/// `kani_witness_boolean_byte_invalid`, `kani_witness_comment_mismatch`).
///
/// # Errors
///
/// The [`DecodeFailure`] named above.
pub fn decode_falsification(
    harness_symbol: &str,
    module_symbol: &str,
    arguments: &[ObligationBinding],
    playback: &Playback<'_>,
    limits: WitnessDecodeLimits,
) -> Result<Vec<(String, WitnessValue)>, DecodeFailure> {
    decode_playback(harness_symbol, module_symbol, arguments, playback, limits)
        .map(|decoded| decoded.values)
}

/// Decode a sealed V2 clause harness's typed playback and enforce its original bounds.
/// A collection operation decodes every field and parameter in the retained whole-object
/// draw order, preserving collection ordering and rejecting duplicate unique elements.
///
/// # Errors
///
/// Returns [`DecodeFailure`] for changed harness provenance, invalid typed playback, or a value
/// outside the checked clause's inclusive parameter domain.
#[implements("FR-054-AC-19", "FR-054-AC-20", "FR-025-AC-19")]
pub fn decode_v2_clause_falsification(
    harness: &KaniV2ClauseObligationHarness,
    playback: &Playback<'_>,
    limits: WitnessDecodeLimits,
) -> Result<Vec<(String, WitnessValue)>, DecodeFailure> {
    decode_clause_falsification(harness, playback, limits, None)
}

/// Decode a clause using the independently selected typed views and their checked package.
///
/// # Errors
///
/// Returns [`DecodeFailure`] if the views or package differ from the sealed identity, or the
/// playback is invalid for the clause's draw order and admitted domains.
#[implements("FR-015-AC-181")]
pub fn decode_v2_clause_falsification_with_typed_values(
    harness: &KaniV2ClauseObligationHarness,
    playback: &Playback<'_>,
    limits: WitnessDecodeLimits,
    package: &filament_contract_model::CheckedPackageV2,
    selected: &[TypedValueIdentity],
) -> Result<Vec<(String, WitnessValue)>, DecodeFailure> {
    let identity = &harness.identity;
    if package.name() != identity.package.name.as_ref()
        || package.lock() != &identity.package.lock
        || selected != identity.typed_values
    {
        return Err(typed_identity_mismatch(harness));
    }
    decode_clause_falsification(harness, playback, limits, Some(package))
}

fn typed_identity_mismatch(harness: &KaniV2ClauseObligationHarness) -> DecodeFailure {
    DecodeFailure::new(
        "cg_witness_typed_value_identity_mismatch",
        harness.identity.harness_symbol.as_str(),
        harness.identity.module_symbol.as_str(),
    )
}

fn decode_clause_falsification(
    harness: &KaniV2ClauseObligationHarness,
    playback: &Playback<'_>,
    limits: WitnessDecodeLimits,
    package: Option<&filament_contract_model::CheckedPackageV2>,
) -> Result<Vec<(String, WitnessValue)>, DecodeFailure> {
    let identity = &harness.identity;
    if !harness.has_valid_provenance() {
        return Err(DecodeFailure::new(
            "cg_witness_harness_provenance_mismatch",
            identity.harness_symbol.as_str(),
            identity.module_symbol.as_str(),
        ));
    }
    if package.is_none()
        && identity
            .typed_values
            .iter()
            .any(|value| matches!(value.kind, TypedValueKindIdentity::Enum(_)))
    {
        return Err(typed_identity_mismatch(harness));
    }
    if identity.collection_precondition.is_some() {
        // A falsification of a different assertion is not evidence about totality.
        // The source digest and line are checked before launch; the playback must also name
        // the generated assertion's message before its values can be settled.
        if !playback.matches_generated_assertion_message(COLLECTION_PRECONDITION_TOTALITY_MESSAGE) {
            return Err(DecodeFailure::new(
                "cg_witness_assertion_mismatch",
                identity.harness_symbol.as_str(),
                playback.check_clause,
            ));
        }
        return collection_operation::decode(identity, playback, limits, package);
    }
    if identity.collection_operation.is_some() {
        return collection_operation::decode(identity, playback, limits, package);
    }
    // A harness draws its state fields, then its parameters.
    let drawn = identity
        .state_fields
        .iter()
        .map(|field| (&field.identifier, field.minimum, field.maximum))
        .chain(
            identity
                .arguments
                .iter()
                .map(|argument| (&argument.identifier, argument.minimum, argument.maximum)),
        )
        .collect::<Vec<_>>();
    let bindings = drawn
        .iter()
        .map(|(identifier, _, _)| ObligationBinding {
            identifier: (*identifier).clone(),
            role: KaniBindingRole::Argument,
            primitive_type: if identity.boolean_draws.contains(*identifier) {
                KaniPrimitiveType::Boolean
            } else {
                KaniPrimitiveType::I64
            },
            integer_bounds: None,
            dependencies: Vec::new(),
        })
        .collect::<Vec<_>>();
    let mut decoded = decode_falsification(
        identity.harness_symbol.as_str(),
        identity.module_symbol.as_str(),
        &bindings,
        playback,
        limits,
    )?;
    for (position, ((name, value), (_, minimum, maximum))) in
        decoded.iter_mut().zip(&drawn).enumerate()
    {
        if matches!(value, WitnessValue::Boolean(_)) && identity.boolean_draws.contains(name) {
            continue;
        }
        let WitnessValue::Integer(coefficient) = value else {
            return Err(DecodeFailure::new(
                "cg_witness_type_mismatch",
                name,
                identity.module_symbol.as_str(),
            ));
        };
        if !(i128::from(*minimum)..=i128::from(*maximum)).contains(coefficient) {
            return Err(DecodeFailure::new(
                "cg_witness_out_of_domain",
                name,
                identity.module_symbol.as_str(),
            ));
        }
        let Some(value_clause) = identity.value_clause.as_ref() else {
            continue;
        };
        let Some(parameter) = value_clause.parameters.get(position) else {
            return Err(DecodeFailure::new(
                "cg_witness_typed_value_mismatch",
                name,
                identity.module_symbol.as_str(),
            ));
        };
        let mut typed_at_position = identity.typed_values.iter().filter_map(|typed| {
            let TypedValueSlot::Parameter {
                position: typed_position,
                ..
            } = &typed.selection.slot
            else {
                return None;
            };
            (*typed_position as usize == position).then_some(typed)
        });
        let typed = typed_at_position.next();
        if typed_at_position.next().is_some() {
            return Err(DecodeFailure::new(
                "cg_witness_typed_value_mismatch",
                name,
                identity.module_symbol.as_str(),
            ));
        }
        let typed = typed
            .map(|typed| {
                let TypedValueSlot::Parameter {
                    operation,
                    position: typed_position,
                    name: typed_name,
                } = &typed.selection.slot
                else {
                    return Err(DecodeFailure::new(
                        "cg_witness_typed_value_mismatch",
                        name,
                        identity.module_symbol.as_str(),
                    ));
                };
                if operation != &value_clause.declaration
                    || *typed_position as usize != position
                    || typed_name != &parameter.identifier
                {
                    return Err(DecodeFailure::new(
                        "cg_witness_typed_value_mismatch",
                        name,
                        identity.module_symbol.as_str(),
                    ));
                }
                Ok(&typed.kind)
            })
            .transpose()?;
        if let Some(TypedValueKindIdentity::Decimal {
            minimum: decimal_minimum,
            maximum: decimal_maximum,
            scale,
            ..
        }) = typed
        {
            *value = decimal_witness(*coefficient, *decimal_minimum, *decimal_maximum, *scale)
                .ok_or_else(|| {
                    DecodeFailure::new(
                        "cg_witness_out_of_domain",
                        name,
                        identity.module_symbol.as_str(),
                    )
                })?;
        }
    }
    clause_arguments::group(identity, decoded, package)
}

/// Type a collection precondition's totality counterexample and settle the CG-owned
/// falsification. Until an independent native clause evaluation exists, a totality failure
/// cannot be called a contract refutation: it is a CG defect and maps to `Failed`.
///
/// # Errors
///
/// Returns [`DecodeFailure`] if this is not a collection precondition or its playback does not
/// match the bound totality assertion and the admitted collection domain. A caller with a
/// falsified run settles that error through [`ReplaySettlement::from`] before calling
/// [`crate::kani::terminal::run_terminal_value`], rather than omitting the settlement.
pub fn settle_v2_collection_precondition_falsification(
    harness: &KaniV2ClauseObligationHarness,
    playback: &Playback<'_>,
    limits: WitnessDecodeLimits,
) -> Result<(Vec<(String, WitnessValue)>, ReplaySettlement<'static>), DecodeFailure> {
    if harness.identity.collection_precondition.is_none() {
        return Err(DecodeFailure::new(
            "cg_witness_not_collection_precondition",
            harness.identity.harness_symbol.as_str(),
            harness.identity.module_symbol.as_str(),
        ));
    }
    let witness = decode_v2_clause_falsification(harness, playback, limits)?;
    Ok((witness, ReplaySettlement::CgDefect))
}

/// A decoded playback: the values, and the check text the playback's own assertion block names.
pub struct DecodedPlayback {
    /// The text of the assertion Kani reports as failed.
    pub check_text: String,
    /// The decoded values, named by their bindings, in binding order.
    pub values: Vec<(String, WitnessValue)>,
}

/// [`decode_falsification`], keeping the check text the decode read: the one decoder, for the
/// callers that put that text in a replay transcript.
///
/// # Errors
///
/// The [`DecodeFailure`] [`decode_falsification`] names.
pub fn decode_playback(
    harness_symbol: &str,
    module_symbol: &str,
    arguments: &[ObligationBinding],
    playback: &Playback<'_>,
    limits: WitnessDecodeLimits,
) -> Result<DecodedPlayback, DecodeFailure> {
    check_bytes(harness_symbol, module_symbol, playback, limits)?;
    let schema = argument_types(arguments).map_err(|error| match error {
        WitnessSchemaError::NonArgumentBinding { identifier } => DecodeFailure::new(
            "cg_witness_schema_non_argument_binding",
            harness_symbol,
            &identifier,
        ),
    })?;
    // A name bound twice would type two playback positions as one value: refuse the schema.
    let mut seen = BTreeSet::new();
    if let Some((identifier, _)) = schema
        .iter()
        .find(|(identifier, _)| !seen.insert(*identifier))
    {
        return Err(DecodeFailure::new(
            "cg_witness_schema_duplicate_binding",
            harness_symbol,
            identifier,
        ));
    }
    check_values_and_harness(harness_symbol, module_symbol, playback, limits)?;
    Ok(DecodedPlayback {
        check_text: playback.check_text.to_owned(),
        values: decode_values(playback, &schema)?,
    })
}

/// Refuses a playback larger than the decode limit before anything is read from it.
pub fn check_bytes(
    harness_symbol: &str,
    module_symbol: &str,
    playback: &Playback<'_>,
    limits: WitnessDecodeLimits,
) -> Result<(), DecodeFailure> {
    if playback.source_len > limits.bytes {
        return Err(DecodeFailure::new(
            "cg_witness_decode_bytes_limit",
            harness_symbol,
            &format!("{module_symbol};bytes={}", limits.bytes),
        ));
    }
    Ok(())
}

/// Refuses a playback with more values than the decode limit, or one headed for another harness.
pub fn check_values_and_harness(
    harness_symbol: &str,
    module_symbol: &str,
    playback: &Playback<'_>,
    limits: WitnessDecodeLimits,
) -> Result<(), DecodeFailure> {
    if playback.entries.len() > limits.values {
        return Err(DecodeFailure::new(
            "cg_witness_decode_values_limit",
            harness_symbol,
            &format!("{module_symbol};values={}", limits.values),
        ));
    }
    let declared = if module_symbol.is_empty() {
        harness_symbol.to_owned()
    } else {
        format!("{module_symbol}::{harness_symbol}")
    };
    if playback.harness != declared {
        return Err(DecodeFailure::new(
            "cg_witness_harness_identity_mismatch",
            &declared,
            playback.harness,
        ));
    }
    Ok(())
}

/// One entry read as its primitive type, cross-checked against Kani's own decoded-value comment.
pub fn read_entry(
    source: &str,
    identifier: &str,
    primitive: KaniPrimitiveType,
    comment: &crate::kani::output::playback::RenderedValue,
    bytes: &[u8],
) -> Result<WitnessValue, DecodeFailure> {
    let failure = |code| DecodeFailure::new(code, source, identifier);
    if bytes.len() != byte_width(primitive) {
        return Err(failure("kani_witness_width_mismatch"));
    }
    let (value, comment_agrees) = match (primitive, bytes) {
        (KaniPrimitiveType::Boolean, [byte @ (0 | 1)]) => {
            let value = *byte == 1;
            (WitnessValue::Boolean(value), comment.boolean == Some(value))
        }
        (KaniPrimitiveType::Boolean, _) => {
            return Err(failure("kani_witness_boolean_byte_invalid"));
        }
        (KaniPrimitiveType::I64, _) => {
            let mut buffer = [0u8; 8];
            buffer.copy_from_slice(bytes);
            let value = i64::from_le_bytes(buffer);
            (
                WitnessValue::Integer(i128::from(value)),
                comment.integer == Some(value),
            )
        }
    };
    if comment_agrees {
        Ok(value)
    } else {
        Err(failure("kani_witness_comment_mismatch"))
    }
}

/// Joins the untyped entries with the schema, cross-checking every value against Kani's own
/// decoded-value comment. A Boolean is never inferred from "any nonzero byte": Kani encodes
/// `bool` as exactly `0` or `1`.
fn decode_values(
    playback: &Playback<'_>,
    schema: &[(&str, KaniPrimitiveType)],
) -> Result<Vec<(String, WitnessValue)>, DecodeFailure> {
    let source = playback.harness;
    if playback.entries.len() != schema.len() {
        return Err(DecodeFailure::new(
            "kani_witness_arity_mismatch",
            source,
            playback.check_text,
        ));
    }
    schema
        .iter()
        .zip(&playback.entries)
        .map(|(&(identifier, primitive), (comment, bytes))| {
            read_entry(source, identifier, primitive, comment, bytes)
                .map(|value| (identifier.to_owned(), value))
        })
        .collect()
}

/// The first decoded value outside its argument's declared integer domain, as the argument's
/// name. A Boolean has no domain narrower than its type, and a value no binding names is left to
/// the replay adapter to refuse.
pub fn first_out_of_domain<'a>(
    arguments: &[ObligationBinding],
    values: &'a [(String, WitnessValue)],
) -> Option<&'a str> {
    values.iter().find_map(|(name, value)| {
        let bounds = arguments
            .iter()
            .find(|binding| binding.identifier == *name)?
            .integer_bounds
            .as_ref()?;
        let WitnessValue::Integer(integer) = value else {
            return None;
        };
        (!(i128::from(bounds.minimum)..=i128::from(bounds.maximum)).contains(integer))
            .then_some(name.as_str())
    })
}

#[cfg(test)]
mod tests {
    use filament_contract_model::{IntegerDomain, OverflowPolicy};
    use ix_trace_rs::trace;

    use super::*;
    use crate::kani::abi::KaniIntegerBounds;
    use crate::kani::output::playback::{parse_assertion_playback, read_block};

    fn decode_falsification(
        harness_symbol: &str,
        module_symbol: &str,
        arguments: &[ObligationBinding],
        transcript: &str,
        limits: WitnessDecodeLimits,
    ) -> Result<Vec<(String, WitnessValue)>, DecodeFailure> {
        let parsed = parse_assertion_playback(
            transcript,
            harness_symbol,
            module_symbol,
            limits.bytes,
            limits.values,
        )?;
        super::decode_falsification(harness_symbol, module_symbol, arguments, &parsed, limits)
    }

    #[trace("TC-026", "FR-016-AC-6")]
    #[test]
    fn witness_decode_bounds_have_no_default() {
        for (source, declaration, name) in [
            (
                include_str!("../../../kani-run/src/kani/output/playback.rs"),
                "pub struct WitnessDecodeLimits {",
                "WitnessDecodeLimits",
            ),
            (
                include_str!("function.rs"),
                "pub struct ReplayInputs {",
                "ReplayInputs",
            ),
        ] {
            let (before, _) = source
                .split_once(declaration)
                .expect("public input type exists");
            let derive = before
                .rsplit_once("#[derive(")
                .and_then(|(_, attributes)| attributes.split_once(")]"))
                .map(|(traits, _)| traits)
                .expect("input type has a derive attribute");
            assert!(
                !derive
                    .split(',')
                    .any(|trait_name| trait_name.trim() == "Default"),
                "{name} must not derive Default"
            );
            assert!(
                !source.contains(&format!("impl Default for {name}"))
                    && !source.contains(&format!("impl std::default::Default for {name}")),
                "{name} must not implement Default"
            );
        }
    }

    fn argument(identifier: &str, primitive_type: KaniPrimitiveType) -> ObligationBinding {
        ObligationBinding {
            identifier: identifier.to_owned(),
            role: KaniBindingRole::Argument,
            primitive_type,
            integer_bounds: match primitive_type {
                KaniPrimitiveType::Boolean => None,
                KaniPrimitiveType::I64 => Some(KaniIntegerBounds {
                    domain: IntegerDomain::Signed,
                    minimum: 0,
                    maximum: 1000,
                    overflow: OverflowPolicy::Reject,
                }),
            },
            dependencies: Vec::new(),
        }
    }

    /// The schema is order-preserving: every argument keeps its identifier and primitive type, in
    /// the generator's own `arguments` order.
    #[trace("FR-016-AC-8", "TC-026")]
    #[test]
    fn argument_types_preserve_order_and_type() {
        let arguments = vec![
            argument("amount_current", KaniPrimitiveType::I64),
            argument("flag_current", KaniPrimitiveType::Boolean),
            argument("balance_pre", KaniPrimitiveType::I64),
        ];
        assert_eq!(
            argument_types(&arguments).expect("every argument binding maps"),
            vec![
                ("amount_current", KaniPrimitiveType::I64),
                ("flag_current", KaniPrimitiveType::Boolean),
                ("balance_pre", KaniPrimitiveType::I64),
            ]
        );
    }

    /// A Decimal clause's physical coefficient draw replays as the source Decimal value.
    #[trace("FR-054-AC-19", "FR-054-AC-20", "FR-025-AC-19")]
    #[test]
    fn decimal_clause_draw_replays_its_scale() {
        let value = decimal_witness(203, -999, 999, 2).expect("coefficient is within bounds");
        assert!(matches!(
            &value,
            WitnessValue::Decimal { coefficient, scale }
                if coefficient.to_string() == "203" && scale.to_string() == "2"
        ));
        assert!(decimal_witness(1000, -999, 999, 2).is_none());
    }

    /// A binding name used twice refuses the schema rather than typing two playback positions as
    /// one value.
    #[trace("FR-024-AC-23", "TC-035")]
    #[test]
    fn decode_falsification_refuses_a_repeated_binding_name() {
        let transcript = two_value_transcript("mod::h", 1, false);
        let twice = [
            argument("a", KaniPrimitiveType::I64),
            argument("a", KaniPrimitiveType::Boolean),
        ];
        let error =
            decode_falsification("h", "mod", &twice, &transcript, unbounded_decode_limits())
                .expect_err("a repeated name is refused");
        assert_eq!(error.code, "cg_witness_schema_duplicate_binding");
        assert_eq!(error.context, "a");
    }

    /// A `Result`-role binding refuses rather than being silently included: it does not
    /// correspond to any `kani::any()` call, so typing it would mistype a position that does not
    /// exist in the concrete bytes.
    #[trace("FR-016-AC-8", "TC-026")]
    #[test]
    fn argument_types_refuse_a_non_argument_binding() {
        let mut result_binding = argument("post_state", KaniPrimitiveType::I64);
        result_binding.role = KaniBindingRole::Result;
        assert_eq!(
            argument_types(&[result_binding]).unwrap_err(),
            WitnessSchemaError::NonArgumentBinding {
                identifier: "post_state".to_owned(),
            }
        );
    }

    /// A minimal, hand-built `cargo kani --concrete-playback print` transcript naming
    /// `qualified_harness_symbol` (the `{module}::{harness}` path Kani actually records — see the
    /// module doc) and encoding one `i64` concrete value, for exercising `decode_falsification`
    /// without a real Kani run.
    fn synthetic_transcript(qualified_harness_symbol: &str, value: i64) -> String {
        let bytes = value
            .to_le_bytes()
            .iter()
            .map(u8::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "/// Test generated for harness `{qualified_harness_symbol}`\n\
/// Check for `assertion`: \"synthetic assertion\"\n\
#[test]\n\
fn kani_concrete_playback_synthetic() {{\n\
    let concrete_vals: Vec<Vec<u8>> = vec![\n\
        // {value}\n\
        vec![{bytes}],\n\
    ];\n\
    kani::concrete_playback_run(concrete_vals, synthetic);\n\
}}\n"
        )
    }

    /// Like [`synthetic_transcript`], with a second concrete value: an `i64` followed by a
    /// `Boolean`, each preceded by Kani's own decoded-value comment.
    fn two_value_transcript(qualified_harness_symbol: &str, first: i64, second: bool) -> String {
        let bytes = first
            .to_le_bytes()
            .iter()
            .map(u8::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "/// Test generated for harness `{qualified_harness_symbol}`\n\
/// Check for `assertion`: \"synthetic assertion\"\n\
#[test]\n\
fn kani_concrete_playback_synthetic() {{\n\
    let concrete_vals: Vec<Vec<u8>> = vec![\n\
        // {first}\n\
        vec![{bytes}],\n\
        // {second}\n\
        vec![{flag}],\n\
    ];\n\
    kani::concrete_playback_run(concrete_vals, synthetic);\n\
}}\n",
            flag = u8::from(second),
        )
    }

    #[trace("TC-026", "FR-016-AC-6")]
    #[test]
    fn decode_refuses_a_poisoned_suffix_past_each_bound() {
        let transcript = synthetic_transcript("mod::h", 42);
        let argument = [argument("value", KaniPrimitiveType::I64)];
        let exact = WitnessDecodeLimits {
            bytes: transcript.len(),
            values: 1,
        };
        assert_eq!(
            decode_falsification("h", "mod", &argument, &transcript, exact)
                .expect("at both bounds")[0]
                .1,
            WitnessValue::Integer(42)
        );
        let poisoned_bytes = format!("{transcript}{transcript}");
        let error = decode_falsification("h", "mod", &argument, &poisoned_bytes, exact)
            .expect_err("suffix beyond byte bound");
        assert_eq!(error.code, "cg_witness_decode_bytes_limit");
        assert_eq!(error.context, format!("mod;bytes={}", exact.bytes));
        let unbounded_error = decode_falsification(
            "h",
            "mod",
            &argument,
            &poisoned_bytes,
            WitnessDecodeLimits {
                bytes: poisoned_bytes.len(),
                values: 1,
            },
        )
        .expect_err("reading the suffix reaches the duplicate assertion");
        assert_eq!(
            unbounded_error.code,
            "kani_witness_multiple_assertions_refused"
        );

        let poisoned_value =
            two_value_transcript("mod::h", 42, false).replace("vec![0],", "vec![not_a_byte],");
        let error = decode_falsification(
            "h",
            "mod",
            &argument,
            &poisoned_value,
            WitnessDecodeLimits {
                bytes: poisoned_value.len(),
                values: 1,
            },
        )
        .expect_err("poisoned second value beyond count bound");
        assert_eq!(error.code, "cg_witness_decode_values_limit");
        assert_eq!(error.context, "mod;values=1");
        let unbounded_error = decode_falsification(
            "h",
            "mod",
            &argument,
            &poisoned_value,
            WitnessDecodeLimits {
                bytes: poisoned_value.len(),
                values: 2,
            },
        )
        .expect_err("reading the extra value reaches the invalid byte");
        assert_eq!(unbounded_error.code, "kani_witness_byte_invalid");
    }

    /// A transcript whose value count or byte width disagrees with the
    /// persisted schema refuses by name rather than decoding: one `i64`
    /// value against a two-argument schema is an arity mismatch, and against
    /// a one-`Boolean` schema is a width mismatch.
    #[trace("TC-026")]
    #[test]
    fn decode_falsification_refuses_arity_and_width_mismatches() {
        let transcript = synthetic_transcript("mod::harness_ok", 42);
        let arity = decode_falsification(
            "harness_ok",
            "mod",
            &[
                argument("first", KaniPrimitiveType::I64),
                argument("second", KaniPrimitiveType::I64),
            ],
            &transcript,
            unbounded_decode_limits(),
        )
        .expect_err("one value cannot decode against two arguments");
        assert_eq!(arity.code, "kani_witness_arity_mismatch", "{arity:?}");
        let width = decode_falsification(
            "harness_ok",
            "mod",
            &[argument("flag", KaniPrimitiveType::Boolean)],
            &transcript,
            unbounded_decode_limits(),
        )
        .expect_err("eight bytes cannot decode as a Boolean");
        assert_eq!(width.code, "kani_witness_width_mismatch", "{width:?}");
    }

    /// `decode_falsification` is a real join, not a signature that merely compiles: given a
    /// transcript whose qualified harness symbol matches the caller's declared identity, it
    /// decodes the value the transcript's bytes encode.
    #[trace("TC-026")]
    #[test]
    fn decode_falsification_decodes_a_matching_transcript() {
        let arguments = vec![argument("value", KaniPrimitiveType::I64)];
        let transcript = synthetic_transcript("mod::harness_ok", 42);
        let decoded = decode_falsification(
            "harness_ok",
            "mod",
            &arguments,
            &transcript,
            unbounded_decode_limits(),
        )
        .expect("a transcript whose qualified harness symbol matches the identity decodes");
        assert_eq!(
            decoded,
            vec![("value".to_owned(), WitnessValue::Integer(42))]
        );
    }

    /// MUTATE (both directions): a transcript recorded for one harness must not decode silently
    /// under a different harness's identity. The block reader and the byte decoder are
    /// purely positional and never compare the harness symbol a caller declares against the one
    /// the transcript actually names — `decode_falsification` adds that comparison, so this is
    /// the only place in the crate that can refuse it.
    #[trace("TC-026")]
    #[test]
    fn decode_falsification_refuses_a_transcript_whose_harness_symbol_disagrees() {
        let arguments = vec![argument("value", KaniPrimitiveType::I64)];
        let transcript = synthetic_transcript("mod::harness_ok", 42);

        // direction 1: the declared identity names the transcript's real harness -> decodes.
        decode_falsification(
            "harness_ok",
            "mod",
            &arguments,
            &transcript,
            unbounded_decode_limits(),
        )
        .expect("the matching direction must still decode");

        // direction 2: the declared identity names a sibling harness in the same module, over
        // the same union ABI (same arity and widths) -> must refuse by name, not decode under
        // the wrong label.
        let error = decode_falsification(
            "sibling_harness",
            "mod",
            &arguments,
            &transcript,
            unbounded_decode_limits(),
        )
        .expect_err("a wrong-harness transcript must refuse, not decode silently");
        assert_eq!(
            error.code, "cg_witness_harness_identity_mismatch",
            "{error:?}"
        );
        assert_eq!(error.source_id, "mod::sibling_harness");
        assert_eq!(error.context, "mod::harness_ok");
    }

    /// Naming is by position with two or more values: the first decoded value takes the first
    /// binding's identifier and the second takes the second's, so a swapped or shifted pairing
    /// changes the result. A `Boolean` is placed after an `i64` so the two positions also differ
    /// in width and cannot be confused by value alone.
    #[trace("FR-016-AC-8", "TC-026")]
    #[test]
    fn decode_falsification_names_each_value_by_its_binding_position() {
        let arguments = vec![
            argument("amount", KaniPrimitiveType::I64),
            argument("flag", KaniPrimitiveType::Boolean),
        ];
        let transcript = two_value_transcript("mod::harness_ok", 42, true);
        let decoded = decode_falsification(
            "harness_ok",
            "mod",
            &arguments,
            &transcript,
            unbounded_decode_limits(),
        )
        .expect("a two-value transcript decodes against a two-binding schema");
        assert_eq!(
            decoded,
            vec![
                ("amount".to_owned(), WitnessValue::Integer(42)),
                ("flag".to_owned(), WitnessValue::Boolean(true)),
            ]
        );
    }

    /// The integer domain is inclusive at both ends: the minimum and maximum are in domain, and
    /// the values one past either end and the extremes of `i64` are not. A value with no
    /// bounded binding, and a Boolean, are never out of domain.
    #[trace("FR-016-AC-2", "TC-026")]
    #[test]
    fn first_out_of_domain_is_inclusive_at_both_bounds() {
        let arguments = vec![argument("amount", KaniPrimitiveType::I64)];
        let check = |value: i64| {
            first_out_of_domain(
                &arguments,
                &[(
                    "amount".to_owned(),
                    WitnessValue::Integer(i128::from(value)),
                )],
            )
            .map(str::to_owned)
        };
        for inside in [0, 1, 999, 1000] {
            assert_eq!(check(inside), None, "{inside}");
        }
        for outside in [-1, 1001, i64::MIN, i64::MAX] {
            assert_eq!(check(outside).as_deref(), Some("amount"), "{outside}");
        }
        assert_eq!(
            first_out_of_domain(
                &arguments,
                &[
                    (
                        "unbound".to_owned(),
                        WitnessValue::Integer(i128::from(i64::MAX))
                    ),
                    ("amount".to_owned(), WitnessValue::Integer(5)),
                ]
            ),
            None
        );
        let flag = vec![argument("flag", KaniPrimitiveType::Boolean)];
        assert_eq!(
            first_out_of_domain(&flag, &[("flag".to_owned(), WitnessValue::Boolean(true))]),
            None
        );
    }

    /// Kani's own `//` comment is a cross-check on the bytes, and a Boolean is exactly `0` or `1`:
    /// a value whose comment disagrees, and a Boolean byte of `2`, each refuse by name.
    #[trace("TC-026")]
    #[test]
    fn decode_falsification_refuses_a_disagreeing_comment_and_an_invalid_boolean_byte() {
        let block = |comment: &str, byte: u8| {
            format!(
                "/// Test generated for harness `mod::h`\n\
/// Check for `assertion`: \"a\"\n\
#[test]\nfn t() {{\n    let concrete_vals: Vec<Vec<u8>> = vec![\n        // {comment}\n        vec![{byte}],\n    ];\n}}\n"
            )
        };
        let flag = [argument("flag", KaniPrimitiveType::Boolean)];
        let decode = |comment: &str, byte: u8| {
            decode_falsification(
                "h",
                "mod",
                &flag,
                &block(comment, byte),
                unbounded_decode_limits(),
            )
        };
        assert_eq!(
            decode("true", 1).expect("agreeing comment"),
            vec![("flag".to_owned(), WitnessValue::Boolean(true))]
        );
        assert_eq!(
            decode("false", 1).unwrap_err().code,
            "kani_witness_comment_mismatch"
        );
        assert_eq!(
            decode("true", 2).unwrap_err().code,
            "kani_witness_boolean_byte_invalid"
        );
    }

    /// Only a single assertion block is a witness: a run holding only a cover block, or two
    /// assertion blocks, refuses rather than picking one; a cover beside one assertion selects
    /// the assertion.
    #[trace("TC-026")]
    #[test]
    fn decode_falsification_selects_exactly_one_assertion_block() {
        let block = |kind: &str, value: i64| {
            synthetic_transcript("mod::h", value).replace("`assertion`", &format!("`{kind}`"))
        };
        let argument = [argument("value", KaniPrimitiveType::I64)];
        let decode = |transcript: String| {
            decode_falsification(
                "h",
                "mod",
                &argument,
                &transcript,
                unbounded_decode_limits(),
            )
        };
        assert_eq!(
            decode(block("cover", 1)).unwrap_err().code,
            "kani_witness_cover_refused"
        );
        assert_eq!(
            decode(block("assertion", 1) + &block("assertion", 2))
                .unwrap_err()
                .code,
            "kani_witness_multiple_assertions_refused"
        );
        assert_eq!(
            decode(block("cover", 1) + &block("assertion", 7)).expect("one assertion block"),
            vec![("value".to_owned(), WitnessValue::Integer(7))]
        );
    }

    /// A contract harness's check text spans several lines; the closing quote is not on the
    /// `Check for` line. It decodes, and its check text is the whole multi-line text.
    #[trace("FR-016-AC-1", "TC-026")]
    #[test]
    fn decode_falsification_reads_a_multi_line_check_text() {
        let transcript = synthetic_transcript("mod::h", 42).replace(
            "\"synthetic assertion\"",
            "\"first line\n///   second line\n///   third line\"",
        );
        let block =
            read_block(&transcript, "h", "mod", usize::MAX).expect("a multi-line check text reads");
        assert_eq!(
            block.check_text,
            "first line\n///   second line\n///   third line"
        );
        assert_eq!(
            decode_falsification(
                "h",
                "mod",
                &[argument("v", KaniPrimitiveType::I64)],
                &transcript,
                unbounded_decode_limits()
            )
            .expect("decodes"),
            vec![("v".to_owned(), WitnessValue::Integer(42))]
        );
    }

    /// Negative and extreme integers decode from their little-endian bytes.
    #[trace("TC-026")]
    #[test]
    fn decode_falsification_decodes_negative_and_extreme_integers() {
        for value in [-1, i64::MIN, i64::MAX] {
            let transcript = synthetic_transcript("mod::h", value);
            assert_eq!(
                decode_falsification(
                    "h",
                    "mod",
                    &[argument("v", KaniPrimitiveType::I64)],
                    &transcript,
                    unbounded_decode_limits()
                )
                .expect("decodes"),
                vec![("v".to_owned(), WitnessValue::Integer(i128::from(value)))]
            );
        }
    }

    /// Every remaining refusal names its own code: each malformed transcript below breaks
    /// exactly one rule, so a check that is relaxed, swallowed or re-coded turns one case red.
    #[trace("TC-026")]
    #[test]
    fn decode_falsification_refuses_each_malformed_transcript_by_code() {
        let good = synthetic_transcript("mod::h", 42);
        let one = [argument("v", KaniPrimitiveType::I64)];
        let code = |transcript: &str, arguments: &[ObligationBinding]| {
            decode_falsification("h", "mod", arguments, transcript, unbounded_decode_limits())
                .expect_err(&format!("must refuse: {transcript}"))
                .code
        };
        let cases: Vec<(String, &str)> = vec![
            ("no playback".to_owned(), "kani_witness_harness_missing"),
            (
                good.replace("/// Check for `assertion`", "/// no clause"),
                "kani_witness_check_missing",
            ),
            (
                good.replace("`assertion`", "`other`"),
                "kani_witness_check_kind_refused",
            ),
            (
                good.replace("\"synthetic assertion\"", "no quoted text"),
                "kani_witness_check_text_missing",
            ),
            (
                good.replace("\"synthetic assertion\"", "\"unterminated"),
                "kani_witness_check_text_missing",
            ),
            (
                good.replace("`assertion`: \"synthetic", "`assertion` \"synthetic")
                    .replace(
                        "concrete_vals, synthetic)",
                        "concrete_vals, \"later quote\")",
                    ),
                "kani_witness_check_text_missing",
            ),
            (
                good.replace("let concrete_vals", "let other_vals"),
                "kani_witness_concrete_vals_missing",
            ),
            (
                good.replace("vec![\n// 42", "vec![\n// 42\nvec![1, 2"),
                "kani_witness_concrete_vals_malformed",
            ),
            (good.replace("// 42\n", ""), "kani_witness_comment_missing"),
            (
                good.replace(", 0, 0, 0]", ", 999, 0]"),
                "kani_witness_byte_invalid",
            ),
            (
                good.replace("0, 0, 0, 0, 0, 0, 0]", "0, 0, 0, 0, 0, 0]"),
                "kani_witness_width_mismatch",
            ),
        ];
        for (transcript, expected) in &cases {
            assert_eq!(code(transcript, &one), *expected, "{transcript}");
        }
        let mut result_binding = argument("post_state", KaniPrimitiveType::I64);
        result_binding.role = KaniBindingRole::Result;
        assert_eq!(
            code(&good, &[result_binding]),
            "cg_witness_schema_non_argument_binding"
        );
    }
}
