//! Compare packed byte sequences from the admitted Kani material.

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
    let left_lanes = left.layout.slots().lanes();
    let right_lanes = right.layout.slots().lanes();
    if left_lanes.is_empty() || left_lanes.len() != right_lanes.len() {
        return Err(missing().into());
    }

    // Material draws admit length and canonical tail padding, and validate UTF-8 for String.
    for (index, (left_lane, right_lane)) in left_lanes.iter().zip(right_lanes).enumerate() {
        bounds.poll()?;
        if left_lane != right_lane {
            return Err(missing().into());
        }
        statements.reserve_item_with_names(5)?;
        let left_word = left.name(index);
        let right_word = right.name(index);
        let equals = if index == 0 {
            format!("{left_word} == {right_word}")
        } else {
            format!("{name} && {left_word} == {right_word}")
        };
        statements.body.push(Statement::Let(LetBinding {
            name: name.clone(),
            ty: Some(LetType::Boolean),
            mutable: false,
            init: Init::Expression(expression(equals)?),
        }));
    }
    Ok(name)
}
