//! Compare packed byte sequences from the admitted Kani material.

use filament_codegen_core::core::physical_layout::{Activity, Domain, Lane};
use filament_exact::Bounds;
use fsl_proof_ir::term::{Diagnostic, ProofRefusal, Slot};

use super::{sum::Packed, ExprText, Init, LetBinding, LetType, Statement, Statements};

pub(super) fn compare<'a>(
    output: Slot,
    [left, right]: [Packed<'_>; 2],
    statements: &mut Statements<'_>,
    bounds: &Bounds,
    missing: impl Fn() -> Diagnostic<'a>,
    expression: impl Fn(String) -> Result<ExprText, Diagnostic<'a>>,
) -> Result<String, ProofRefusal<'a>> {
    let name = format!("cg_proof_{}_equal", output.ordinal());
    let (Some(left_words), Some(right_words)) = (left.subtree_words(), right.subtree_words())
    else {
        return Err(missing().into());
    };
    let left_lanes = left
        .layout
        .slots()
        .lanes()
        .get(left_words.clone())
        .ok_or_else(&missing)?;
    let right_lanes = right
        .layout
        .slots()
        .lanes()
        .get(right_words.clone())
        .ok_or_else(&missing)?;
    if left_lanes.is_empty() || left_lanes.len() != right_lanes.len() {
        return Err(missing().into());
    }

    // Both packed carriers were admitted from original material. Their byte lanes
    // use absolute length/controller indices, so validate the selected subtrees
    // relative to their own starts before emitting those absolute names.
    for (offset, (left_lane, right_lane)) in left_lanes.iter().zip(right_lanes).enumerate() {
        bounds.poll()?;
        let left_position = left_words.start + offset;
        let right_position = right_words.start + offset;
        let Some(left_guard) =
            selected_guard(*left_lane, left_words.clone(), left_position, offset == 0)
        else {
            return Err(missing().into());
        };
        let Some(right_guard) = selected_guard(
            *right_lane,
            right_words.clone(),
            right_position,
            offset == 0,
        ) else {
            return Err(missing().into());
        };
        if !same_domain(
            left_lane.domain,
            right_lane.domain,
            left_words.clone(),
            right_words.clone(),
            left_position,
            right_position,
        ) || left_guard != right_guard
        {
            return Err(missing().into());
        }
        statements.reserve_item_with_names(5)?;
        let left_word = left.name(left_position);
        let right_word = right.name(right_position);
        let conjunction = if offset == 0 {
            String::new()
        } else {
            format!("{name} && ")
        };
        let equals = format!("{conjunction}{left_word} == {right_word}");
        statements.body.push(Statement::Let(LetBinding {
            name: name.clone(),
            ty: Some(LetType::Boolean),
            mutable: false,
            init: Init::Expression(expression(equals)?),
        }));
    }
    Ok(name)
}

/// The relative guard identity and range, with an optional external guard lane.
fn selected_guard(
    lane: Lane,
    words: std::ops::Range<usize>,
    position: usize,
    is_length: bool,
) -> Option<Option<(usize, u64, u64)>> {
    match lane.activity {
        Activity::Always => is_length.then_some(None),
        Activity::When { controller, .. } if is_length && controller < words.start => Some(None),
        Activity::When {
            controller,
            minimum,
            maximum,
        } if controller >= words.start && controller < position && controller < words.end => {
            Some(Some((controller - words.start, minimum, maximum)))
        }
        Activity::When { .. } => None,
    }
}

fn same_domain(
    left: Domain,
    right: Domain,
    left_words: std::ops::Range<usize>,
    right_words: std::ops::Range<usize>,
    left_position: usize,
    right_position: usize,
) -> bool {
    match (left, right) {
        (
            Domain::PackedBytes {
                length: left_length,
                offset: left_offset,
            },
            Domain::PackedBytes {
                length: right_length,
                offset: right_offset,
            },
        ) => {
            left_length
                .checked_sub(left_words.start)
                .zip(right_length.checked_sub(right_words.start))
                .is_some_and(|(left_relative, right_relative)| {
                    left_relative == right_relative
                        && left_relative < left_position - left_words.start
                        && right_relative < right_position - right_words.start
                })
                && left_offset == right_offset
        }
        _ => left == right,
    }
}
